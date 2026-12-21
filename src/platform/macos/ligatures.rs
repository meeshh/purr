//! Ligatures (`FiraCode`'s `->`, `!=`, `|>`) as one coverage bitmap, shaped and drawn by `CoreText`.

use core_graphics::base::kCGImageAlphaPremultipliedLast;
use core_graphics::color_space::CGColorSpace;
use core_graphics::context::CGContext;
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use core_text::font::{CTFont, new_from_name};
use core_text::font_descriptor::{kCTFontBoldTrait, kCTFontItalicTrait};
use core_text::line::CTLine;

use super::emoji::{flip, make_line};
use crate::glyphs::RunFont;

/// The font of `font`'s family and size, in its bold and italic faces where the family has them (the regular
/// face where it doesn't).
fn load(font: &RunFont) -> Option<CTFont> {
    let regular = new_from_name(font.family, f64::from(font.px_size)).ok()?;
    let traits = (if font.bold { kCTFontBoldTrait } else { 0 }) | (if font.italic { kCTFontItalicTrait } else { 0 });
    if traits == 0 {
        return Some(regular);
    }
    Some(regular.clone_with_symbolic_traits(traits, traits).unwrap_or(regular))
}

/// Whether `line` has other glyphs than the font gives each character of `text` on its own, that is, whether
/// it shaped a ligature or a contextual alternate. Compares glyph IDs: `FiraCode`'s ligatures keep the count.
fn is_ligature(line: &CTLine, font: &CTFont, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut single = vec![0; units.len()];
    // SAFETY: `units` and `single` both hold `units.len()` elements, which is the count passed.
    let mapped = unsafe { font.get_glyphs_for_characters(units.as_ptr(), single.as_mut_ptr(), units.len() as isize) };
    let shaped: Vec<u16> = line.glyph_runs().iter().flat_map(|run| run.glyphs().into_owned()).collect();
    !mapped || shaped != single
}

/// Draws `line` white on black into a `size` RGBA bitmap (rows bottom-up), baseline `up` pixels from the bottom,
/// with the smoothing and antialiasing crossfont draws single glyphs with.
fn draw(line: &CTLine, (width, height): (u32, u32), up: f64) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let space = CGColorSpace::create_device_rgb();
    let mut ctx = CGContext::create_bitmap_context(None, w, h, 8, w * 4, &space, kCGImageAlphaPremultipliedLast);
    ctx.set_rgb_fill_color(0.0, 0.0, 0.0, 1.0);
    ctx.fill_rect(CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(f64::from(width), f64::from(height))));
    ctx.set_allows_font_smoothing(true);
    ctx.set_should_smooth_fonts(true);
    ctx.set_allows_font_subpixel_quantization(true);
    ctx.set_should_subpixel_quantize_fonts(true);
    ctx.set_allows_font_subpixel_positioning(true);
    ctx.set_should_subpixel_position_fonts(true);
    ctx.set_allows_antialiasing(true);
    ctx.set_should_antialias(true);
    ctx.set_rgb_fill_color(1.0, 1.0, 1.0, 1.0);
    ctx.set_text_position(0.0, up);
    line.draw(&ctx);
    ctx.data().to_vec()
}

/// `text` as one RGBA bitmap of `cell.0` per character by `cell.1` pixels, top row first, with coverage in the
/// alpha channel and white colour. `None` if `CoreText` shaped no ligature (the characters draw one by one, as
/// usual) or drew nothing.
pub fn rasterize_run(text: &str, font: &RunFont, cell: (u32, u32), baseline: u32) -> Option<(Vec<u8>, u32, u32)> {
    let ct_font = load(font)?;
    let line = make_line(text, &ct_font);
    if !is_ligature(&line, &ct_font, text) {
        return None;
    }
    let size = (cell.0 * text.chars().count() as u32, cell.1);
    let pixels = draw(&line, size, f64::from(cell.1.saturating_sub(baseline)));
    let coverage: Vec<u8> = pixels.as_chunks::<4>().0.iter().flat_map(|px| [255, 255, 255, px[0].max(px[1]).max(px[2])]).collect();
    if coverage.as_chunks::<4>().0.iter().all(|px| px[3] == 0) {
        return None;
    }
    Some((flip(&coverage, size.0 as usize * 4), size.0, size.1))
}
