//! Emoji sequences (a ZWJ family, a skin tone, a keycap) as one colour bitmap, shaped and drawn by `CoreText`.

use core_foundation::attributed_string::CFMutableAttributedString;
use core_foundation::base::{CFRange, TCFType};
use core_foundation::string::CFString;
use core_graphics::base::kCGImageAlphaPremultipliedLast;
use core_graphics::color_space::{CGColorSpace, kCGColorSpaceSRGB};
use core_graphics::context::CGContext;
use core_text::font::{CTFont, new_from_name};
use core_text::line::CTLine;
use core_text::string_attributes::kCTFontAttributeName;

/// A line of `text` in `font`; `CoreText` falls back to other fonts for what it lacks, such as Apple Color Emoji.
pub(super) fn make_line(text: &str, font: &CTFont) -> CTLine {
    let string = CFString::new(text);
    let mut attributed = CFMutableAttributedString::new();
    attributed.replace_str(&string, CFRange::init(0, 0));
    let range = CFRange::init(0, attributed.char_len());
    // SAFETY: `kCTFontAttributeName` is a constant CFString that CoreText exports and never changes.
    let name = unsafe { kCTFontAttributeName };
    attributed.set_attribute(range, name, font);
    CTLine::new_with_attributed_string(attributed.as_concrete_TypeRef())
}

/// Draws `line` into a `width` by `height` RGBA bitmap (premultiplied, rows bottom-up), baseline `descent` up.
fn render(line: &CTLine, (width, height): (u32, u32), descent: f64) -> Vec<u8> {
    // SAFETY: `kCGColorSpaceSRGB` is a constant CFString that CoreGraphics exports and never changes.
    let name = unsafe { kCGColorSpaceSRGB };
    let space = CGColorSpace::create_with_name(name).unwrap_or_else(CGColorSpace::create_device_rgb);
    let (w, h) = (width as usize, height as usize);
    let mut ctx = CGContext::create_bitmap_context(None, w, h, 8, w * 4, &space, kCGImageAlphaPremultipliedLast);
    ctx.set_text_position(0.0, descent);
    line.draw(&ctx);
    ctx.data().to_vec()
}

/// Reverses the order of the `row_bytes`-long rows, so a bottom-up bitmap reads top-down.
pub(super) fn flip(rows: &[u8], row_bytes: usize) -> Vec<u8> {
    rows.chunks_exact(row_bytes).rev().flatten().copied().collect()
}

/// `text` as one RGBA bitmap of `2 * cell.0` by `cell.1` pixels, top row first, or `None` if nothing was drawn.
pub fn rasterize_cluster(text: &str, family: &str, px_size: f32, cell: (u32, u32)) -> Option<(Vec<u8>, u32, u32)> {
    let font = new_from_name(family, f64::from(px_size)).ok()?;
    let line = make_line(text, &font);
    let size = (cell.0 * 2, cell.1);
    let pixels = render(&line, size, line.get_typographic_bounds().descent);
    if pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 0) {
        return None;
    }
    Some((flip(&pixels, size.0 as usize * 4), size.0, size.1))
}

#[cfg(test)]
mod tests {
    use super::flip;

    #[test]
    fn flips_rows_not_pixels() {
        assert_eq!(flip(&[1, 2, 3, 4, 5, 6], 2), [5, 6, 3, 4, 1, 2]);
    }
}
