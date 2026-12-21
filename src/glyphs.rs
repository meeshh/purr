//! Rasterizes glyphs with CoreText or fontconfig (via crossfont) into one texture atlas.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crossfont::{BitmapBuffer, FontDesc, FontKey, GlyphKey, Rasterize, Rasterizer, Size, Slant, Style, Weight};

use crate::config::{FALLBACK_FONT_FAMILY, FONT_FAMILY};
use crate::{blocks, cluster};

pub const ATLAS_SIZE: u32 = 2048;

/// Hands out atlas generations, unique across every cache, so a new cache never repeats an old one's.
static GENERATIONS: AtomicU64 = AtomicU64::new(0);

fn next_generation() -> u64 {
    GENERATIONS.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontStyle {
    Regular = 0,
    Bold = 1,
    Italic = 2,
    BoldItalic = 3,
}

/// The font a run of characters is shaped in: the family at a size in device pixels, and the style.
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "only the macOS shaper reads it; Linux has no ligatures yet"))]
pub struct RunFont<'a> {
    pub family: &'a str,
    pub px_size: f32,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy)]
pub struct Glyph {
    /// Position and size in the atlas, in pixels.
    pub uv: [f32; 4],
    pub left: f32,
    pub top: f32,
    pub colored: bool,
}

/// A rasterized glyph on its way into the atlas: RGBA pixels, `size` wide and high, and its bearings.
struct Bitmap {
    size: (u32, u32),
    rgba: Vec<u8>,
    left: f32,
    top: f32,
    colored: bool,
}

pub struct Metrics {
    pub cell_w: f32,
    pub cell_h: f32,
    /// Distance from the cell's top to the baseline.
    pub baseline: f32,
    pub underline_pos: f32,
    pub underline_thickness: f32,
    pub strikeout_pos: f32,
}

pub struct GlyphCache {
    rasterizer: Rasterizer,
    fonts: [FontKey; 4],
    size: Size,
    pub metrics: Metrics,
    map: HashMap<(char, FontStyle), Option<Glyph>>,
    /// Emoji sequences by their text, `None` where the platform drew nothing.
    clusters: HashMap<Box<str>, Option<Glyph>>,
    /// Runs of punctuation shaped as one ligature glyph, by text, for each style (indexed by `FontStyle as usize`).
    /// `None` where the font has no ligature for the run.
    runs: [HashMap<Box<str>, Option<Glyph>>; 4],
    /// The text of the cluster being looked up, kept to avoid allocating per lookup.
    scratch: String,
    /// The family `load_family` picked, and the size in device pixels, for shaping clusters.
    family: &'static str,
    px_size: f32,
    // Shelf packer state.
    x: u32,
    y: u32,
    row_h: u32,
    /// Set when the atlas filled up and was cleared, so the frame should be redrawn.
    pub overflowed: bool,
    /// Changes whenever glyphs already placed in the atlas may have moved, so instances kept from an earlier
    /// frame are stale.
    pub generation: u64,
}

/// Loads the regular face of `FONT_FAMILY`, or of `FALLBACK_FONT_FAMILY` when that isn't installed.
/// Returns the family that loaded, so the other styles come from the same one.
fn load_family(rasterizer: &mut Rasterizer, size: Size) -> Result<(FontKey, &'static str), crossfont::Error> {
    let mut regular = |family| {
        let style = Style::Description { slant: Slant::Normal, weight: Weight::Normal };
        rasterizer.load_font(&FontDesc::new(family, style), size)
    };
    match regular(FONT_FAMILY) {
        Ok(key) => Ok((key, FONT_FAMILY)),
        Err(e) => {
            eprintln!("[purr] font {FONT_FAMILY}: {e:?}; using {FALLBACK_FONT_FAMILY}");
            Ok((regular(FALLBACK_FONT_FAMILY)?, FALLBACK_FONT_FAMILY))
        }
    }
}

impl GlyphCache {
    /// `px_size` is the font size in device pixels.
    pub fn new(px_size: f32) -> Result<Self, crossfont::Error> {
        let mut rasterizer = Rasterizer::new()?;
        let size = Size::new(px_size);
        let (regular, family) = load_family(&mut rasterizer, size)?;
        let desc = |slant, weight| FontDesc::new(family, Style::Description { slant, weight });
        let mut load = |slant, weight| rasterizer.load_font(&desc(slant, weight), size).unwrap_or(regular);
        let bold = load(Slant::Normal, Weight::Bold);
        let italic = load(Slant::Italic, Weight::Normal);
        let bold_italic = load(Slant::Italic, Weight::Bold);

        // Size the cell from a real glyph so box drawing lines up.
        let m = rasterizer.metrics(regular, size)?;
        let cell_w = m.average_advance.round().max(1.0) as f32;
        let cell_h = m.line_height.round().max(1.0) as f32;
        let baseline = (cell_h + m.descent).round();
        let metrics = Metrics {
            cell_w,
            cell_h,
            baseline,
            underline_pos: (baseline - m.underline_position).round(),
            underline_thickness: m.underline_thickness.round().max(1.0),
            strikeout_pos: (baseline - m.strikeout_position).round(),
        };

        Ok(Self {
            rasterizer,
            fonts: [regular, bold, italic, bold_italic],
            size,
            metrics,
            map: HashMap::new(),
            clusters: HashMap::new(),
            runs: Default::default(),
            scratch: String::new(),
            family,
            px_size,
            x: 1,
            y: 1,
            row_h: 0,
            overflowed: false,
            generation: next_generation(),
        })
    }

    /// The glyph for a character in a style, rasterized into the atlas on first use.
    pub fn get(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, key: (char, FontStyle)) -> Option<Glyph> {
        if let Some(g) = self.map.get(&key) {
            return *g;
        }
        let g = self.rasterize(queue, atlas, key);
        self.map.insert(key, g);
        g
    }

    /// The glyph for an emoji sequence (a base and the characters joined to it), shaped whole by the platform and
    /// rasterized into the atlas on first use. `None` where the platform can't shape it. Styles don't apply:
    /// emoji have no bold.
    pub fn get_cluster(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, (base, marks): (char, &[char])) -> Option<Glyph> {
        let mut text = std::mem::take(&mut self.scratch);
        cluster::write_text(base, marks, &mut text);
        let glyph = if let Some(g) = self.clusters.get(text.as_str()) {
            *g
        } else {
            let g = self.rasterize_cluster(queue, atlas, &text);
            self.clusters.insert(text.as_str().into(), g);
            g
        };
        self.scratch = text;
        glyph
    }

    /// The glyph for a run of punctuation in a style, shaped whole by the platform and rasterized into the atlas
    /// on first use. `None` where the font draws the characters no differently one by one.
    pub fn get_run(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, (text, style): (&str, FontStyle)) -> Option<Glyph> {
        if let Some(g) = self.runs[style as usize].get(text) {
            return *g;
        }
        let g = self.rasterize_run(queue, atlas, (text, style));
        self.runs[style as usize].insert(text.into(), g);
        g
    }

    fn rasterize_run(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, (text, style): (&str, FontStyle)) -> Option<Glyph> {
        let cell = (self.metrics.cell_w as u32, self.metrics.cell_h as u32);
        let bold = matches!(style, FontStyle::Bold | FontStyle::BoldItalic);
        let italic = matches!(style, FontStyle::Italic | FontStyle::BoldItalic);
        let font = RunFont { family: self.family, px_size: self.px_size, bold, italic };
        let (rgba, w, h) = crate::platform::rasterize_run(text, &font, cell, self.metrics.baseline as u32)?;
        // `top` is the baseline, as for blocks, so the bitmap's top edge sits on the cell's.
        let bitmap = Bitmap { size: (w, h), rgba, left: 0.0, top: self.metrics.baseline, colored: false };
        self.upload(queue, atlas, &bitmap)
    }

    fn rasterize_cluster(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, text: &str) -> Option<Glyph> {
        let cell = (self.metrics.cell_w as u32, self.metrics.cell_h as u32);
        let (rgba, w, h) = crate::platform::rasterize_cluster(text, self.family, self.px_size, cell)?;
        // `top` is the baseline, so the bitmap's top edge sits on the cell's, as with blocks.
        let bitmap = Bitmap { size: (w, h), rgba, left: 0.0, top: self.metrics.baseline, colored: true };
        self.upload(queue, atlas, &bitmap)
    }

    fn rasterize(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, (c, style): (char, FontStyle)) -> Option<Glyph> {
        let (cw, ch) = (self.metrics.cell_w as u32, self.metrics.cell_h as u32);
        if let Some(alpha) = blocks::coverage(c, cw, ch) {
            let rgba: Vec<u8> = alpha.iter().flat_map(|&a| [255, 255, 255, a]).collect();
            // `top` is the baseline, so the block's top edge sits on the cell's.
            let bitmap = Bitmap { size: (cw, ch), rgba, left: 0.0, top: self.metrics.baseline, colored: false };
            return self.upload(queue, atlas, &bitmap);
        }
        let key = GlyphKey { character: c, font_key: self.fonts[style as usize], size: self.size };
        let raster = self.rasterizer.get_glyph(key).ok()?;
        let (w, h) = (raster.width as u32, raster.height as u32);
        if w == 0 || h == 0 {
            return None;
        }
        let (rgba, colored) = match &raster.buffer {
            // Grayscale coverage arrives as RGB triplets; keep one channel as alpha.
            BitmapBuffer::Rgb(rgb) => {
                let mut out = Vec::with_capacity((w * h * 4) as usize);
                for px in rgb.as_chunks::<3>().0 {
                    let a = px[0].max(px[1]).max(px[2]);
                    out.extend_from_slice(&[255, 255, 255, a]);
                }
                (out, false)
            }
            BitmapBuffer::Rgba(rgba) => (rgba.clone(), true),
        };
        let bitmap = Bitmap { size: (w, h), rgba, left: raster.left as f32, top: raster.top as f32, colored };
        self.upload(queue, atlas, &bitmap)
    }

    fn upload(&mut self, queue: &wgpu::Queue, atlas: &wgpu::Texture, bitmap: &Bitmap) -> Option<Glyph> {
        let (w, h) = bitmap.size;
        let (x, y) = self.allocate(w, h)?;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: atlas,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &bitmap.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let uv = [x as f32, y as f32, w as f32, h as f32];
        Some(Glyph { uv, left: bitmap.left, top: bitmap.top, colored: bitmap.colored })
    }

    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w + 2 > ATLAS_SIZE || h + 2 > ATLAS_SIZE {
            return None;
        }
        if self.x + w + 1 > ATLAS_SIZE {
            self.x = 1;
            self.y += self.row_h + 1;
            self.row_h = 0;
        }
        if self.y + h + 1 > ATLAS_SIZE {
            // Full: start over. Glyphs already queued this frame may show garbage
            // for one frame, so ask for a redraw.
            self.map.clear();
            self.clusters.clear();
            self.runs.iter_mut().for_each(HashMap::clear);
            self.x = 1;
            self.y = 1;
            self.row_h = 0;
            self.overflowed = true;
            self.generation = next_generation();
        }
        let pos = (self.x, self.y);
        self.x += w + 1;
        self.row_h = self.row_h.max(h);
        Some(pos)
    }
}
