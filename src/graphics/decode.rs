//! Turn transmitted bytes into premultiplied RGBA8, within the size caps.

use super::command::Command;
use super::{Fail, MAX_IMAGE_BYTES, MAX_SIDE, MAX_TRANSFER};

/// Decoded pixels: width, height and premultiplied RGBA8.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn decode(cmd: &Command, data: Vec<u8>) -> Result<Pixels, Fail> {
    match cmd.format {
        100 => decode_png(cmd, data),
        24 | 32 => decode_raw(cmd, data),
        _ => Err(Fail::new("EINVAL", "unsupported format")),
    }
}

fn check_size(w: u32, h: u32) -> Result<(), Fail> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(Fail::new("EINVAL", "bad image size"));
    }
    if u64::from(w) * u64::from(h) * 4 > MAX_IMAGE_BYTES as u64 {
        return Err(Fail::new("EFBIG", "image too large"));
    }
    Ok(())
}

fn inflate(cmd: &Command, data: Vec<u8>, limit: usize) -> Result<Vec<u8>, Fail> {
    if !cmd.compressed {
        return Ok(data);
    }
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, limit).map_err(|_| Fail::new("EINVAL", "bad compressed data"))
}

fn decode_raw(cmd: &Command, data: Vec<u8>) -> Result<Pixels, Fail> {
    let (w, h) = (cmd.width, cmd.height);
    check_size(w, h)?;
    let bpp = if cmd.format == 24 { 3 } else { 4 };
    let need = w as usize * h as usize * bpp;
    let data = inflate(cmd, data, need)?;
    if data.len() < need {
        return Err(Fail::new("EINVAL", "not enough image data"));
    }
    let rgba = if bpp == 4 {
        let mut px = data;
        px.truncate(need);
        px
    } else {
        data[..need].as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
    };
    Ok(premultiplied(Pixels { width: w, height: h, rgba }))
}

fn decode_png(cmd: &Command, data: Vec<u8>) -> Result<Pixels, Fail> {
    let data = inflate(cmd, data, MAX_TRANSFER)?;
    let bad = |_| Fail::new("EINVAL", "bad PNG");
    let limits = png::Limits { bytes: MAX_IMAGE_BYTES };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(data), limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(bad)?;
    let (w, h) = (reader.info().width, reader.info().height);
    check_size(w, h)?;
    let size = reader.output_buffer_size().filter(|&n| n <= MAX_IMAGE_BYTES);
    let mut buf = vec![0; size.ok_or(Fail::new("EFBIG", "image too large"))?];
    let frame = reader.next_frame(&mut buf).map_err(bad)?;
    buf.truncate(frame.buffer_size());
    let rgba = to_rgba(frame.color_type, &buf, w as usize * h as usize)?;
    Ok(premultiplied(Pixels { width: w, height: h, rgba }))
}

/// Expand 8-bit gray, gray-alpha, RGB and RGBA samples to RGBA.
fn to_rgba(color: png::ColorType, buf: &[u8], pixels: usize) -> Result<Vec<u8>, Fail> {
    use png::ColorType::{Grayscale, GrayscaleAlpha, Rgb, Rgba};
    let per = match color {
        Grayscale => 1,
        GrayscaleAlpha => 2,
        Rgb => 3,
        Rgba => 4,
        png::ColorType::Indexed => return Err(Fail::new("EINVAL", "bad PNG")),
    };
    if buf.len() < pixels * per {
        return Err(Fail::new("EINVAL", "bad PNG"));
    }
    let px = buf.chunks_exact(per).take(pixels);
    Ok(match color {
        Grayscale => px.flat_map(|p| [p[0], p[0], p[0], 255]).collect(),
        GrayscaleAlpha => px.flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        Rgb => px.flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => buf[..pixels * 4].to_vec(),
    })
}

fn premultiplied(mut px: Pixels) -> Pixels {
    for p in px.rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(format: u32, w: u32, h: u32) -> Command {
        Command { format, width: w, height: h, ..Command::default() }
    }

    fn png_bytes(color: png::ColorType, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn rgb_gets_opaque_alpha() {
        let px = decode(&cmd(24, 2, 1), vec![1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(px.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn rgba_is_premultiplied() {
        let px = decode(&cmd(32, 1, 1), vec![200, 100, 50, 128]).unwrap();
        assert_eq!(px.rgba, [100, 50, 25, 128]);
    }

    #[test]
    fn raw_needs_enough_data_and_a_size() {
        assert!(decode(&cmd(32, 2, 2), vec![0; 15]).is_err());
        assert!(decode(&cmd(32, 0, 2), vec![0; 16]).is_err());
        assert!(decode(&cmd(32, MAX_SIDE + 1, 1), vec![0; 16]).is_err());
        assert_eq!(decode(&cmd(32, 8192, 8192), vec![]).err().unwrap().code, "EFBIG");
        assert!(decode(&cmd(7, 1, 1), vec![0; 4]).is_err());
    }

    #[test]
    fn compressed_raw_and_its_cap() {
        let raw = [9u8, 8, 7, 255];
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
        let mut c = cmd(32, 1, 1);
        c.compressed = true;
        assert_eq!(decode(&c, z).unwrap().rgba, raw);
        let big = miniz_oxide::deflate::compress_to_vec_zlib(&[0; 64], 6);
        assert!(decode(&c, big).is_err());
    }

    #[test]
    fn png_color_types() {
        let c = cmd(100, 0, 0);
        let rgba = png_bytes(png::ColorType::Rgba, 1, 1, &[200, 100, 50, 128]);
        assert_eq!(decode(&c, rgba).unwrap().rgba, [100, 50, 25, 128]);
        let rgb = png_bytes(png::ColorType::Rgb, 1, 1, &[1, 2, 3]);
        assert_eq!(decode(&c, rgb).unwrap().rgba, [1, 2, 3, 255]);
        let gray = png_bytes(png::ColorType::Grayscale, 2, 1, &[7, 9]);
        assert_eq!(decode(&c, gray).unwrap().rgba, [7, 7, 7, 255, 9, 9, 9, 255]);
        let ga = png_bytes(png::ColorType::GrayscaleAlpha, 1, 1, &[100, 255]);
        assert_eq!(decode(&c, ga).unwrap().rgba, [100, 100, 100, 255]);
    }

    #[test]
    fn png_size_cap_is_checked_before_decoding() {
        let big = png_bytes(png::ColorType::Grayscale, MAX_SIDE + 1, 1, &vec![0; MAX_SIDE as usize + 1]);
        assert!(decode(&cmd(100, 0, 0), big).is_err());
        assert!(decode(&cmd(100, 0, 0), b"not a png".to_vec()).is_err());
    }
}
