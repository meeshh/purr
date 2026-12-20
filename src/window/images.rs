//! Kitty graphics placements as quads on the screen: where each image is, clipped to its pane.

use std::sync::{Arc, PoisonError};

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Term, TermMode};

use crate::gpu_images::ImageQuad;
use crate::graphics::{ImageData, SharedImages, Shown};
use crate::layout::Rect;
use crate::marks::Marks;

/// What maps a placement's line to a screen row, and where the pane is drawn.
pub(super) struct ImageView {
    pub area: Rect,
    /// The cell size in pixels.
    pub cell: [f32; 2],
    pub history: i64,
    pub display_offset: i64,
    pub trimmed: i64,
    pub alt: bool,
}

impl ImageView {
    /// Reads the mapping from the locked terminal and marks.
    pub fn new<T>(area: Rect, cell: [f32; 2], term: &Term<T>, marks: &Marks) -> Self {
        Self {
            area,
            cell,
            history: term.grid().history_size() as i64,
            display_offset: term.grid().display_offset() as i64,
            trimmed: marks.trimmed() as i64,
            alt: term.mode().contains(TermMode::ALT_SCREEN),
        }
    }

    /// The screen row of a placement's line.
    fn row(&self, line: i64) -> i64 {
        if self.alt { line } else { line - self.trimmed - self.history + self.display_offset }
    }
}

/// Adds a quad to `out` for each placement of the current screen that is in view. Called with the
/// terminal and marks locked.
pub(super) fn push_quads(images: &SharedImages, view: &ImageView, out: &mut Vec<ImageQuad>) {
    let shown = images.lock().unwrap_or_else(PoisonError::into_inner).placements(view.alt);
    out.extend(shown.iter().filter_map(|s| quad(s, view)));
}

fn quad(shown: &Shown, view: &ImageView) -> Option<ImageQuad> {
    let row = view.row(shown.line);
    let x = view.area.x + shown.col as f32 * view.cell[0] + shown.offset[0] as f32;
    let y = view.area.y + row as f32 * view.cell[1] + shown.offset[1] as f32;
    let rect = Rect::new(x, y, shown.dest[0] as f32, shown.dest[1] as f32);
    clip_quad(&shown.image, rect, shown.src, view.area)
}

/// The part of `rect`, which shows `src` of `image`, that lies in `area`; None when nothing does.
fn clip_quad(image: &Arc<ImageData>, rect: Rect, src: [u32; 4], area: Rect) -> Option<ImageQuad> {
    if rect.w <= 0.0 || rect.h <= 0.0 || image.width == 0 || image.height == 0 {
        return None;
    }
    let (x0, x1) = (rect.x.max(area.x), (rect.x + rect.w).min(area.x + area.w));
    let (y0, y1) = (rect.y.max(area.y), (rect.y + rect.h).min(area.y + area.h));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let [sx, sy, sw, sh] = src.map(|v| v as f32);
    let (iw, ih) = (image.width as f32, image.height as f32);
    let uv = [
        (sx + (x0 - rect.x) / rect.w * sw) / iw,
        (sy + (y0 - rect.y) / rect.h * sh) / ih,
        (x1 - x0) / rect.w * sw / iw,
        (y1 - y0) / rect.h * sh / ih,
    ];
    Some(ImageQuad { image: image.clone(), rect: Rect::new(x0, y0, x1 - x0, y1 - y0), uv })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Arc<ImageData> {
        Arc::new(ImageData { serial: 1, width: 100, height: 50, rgba: Arc::from(vec![0u8; 100 * 50 * 4]) })
    }

    fn view(alt: bool) -> ImageView {
        ImageView { area: Rect::new(10.0, 20.0, 200.0, 100.0), cell: [10.0, 20.0], history: 30, display_offset: 2, trimmed: 5, alt }
    }

    #[test]
    fn a_visible_image_is_not_clipped() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let q = clip_quad(&image(), Rect::new(10.0, 10.0, 100.0, 50.0), [0, 0, 100, 50], area).unwrap();
        assert_eq!(q.rect, Rect::new(10.0, 10.0, 100.0, 50.0));
        assert_eq!(q.uv, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn clipping_shrinks_the_uv_in_proportion() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        // Half of the 100x50 image hangs off the top and the right.
        let q = clip_quad(&image(), Rect::new(150.0, -25.0, 100.0, 50.0), [0, 0, 100, 50], area).unwrap();
        assert_eq!(q.rect, Rect::new(150.0, 0.0, 50.0, 25.0));
        assert_eq!(q.uv, [0.0, 0.5, 0.5, 0.5]);
    }

    #[test]
    fn a_source_rect_maps_into_the_whole_image() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let q = clip_quad(&image(), Rect::new(0.0, 0.0, 50.0, 25.0), [50, 25, 50, 25], area).unwrap();
        assert_eq!(q.uv, [0.5, 0.5, 0.5, 0.5]);
    }

    #[test]
    fn an_image_out_of_the_area_is_skipped() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        assert!(clip_quad(&image(), Rect::new(0.0, 100.0, 100.0, 50.0), [0, 0, 100, 50], area).is_none());
        assert!(clip_quad(&image(), Rect::new(-100.0, 0.0, 100.0, 50.0), [0, 0, 100, 50], area).is_none());
        assert!(clip_quad(&image(), Rect::new(0.0, 0.0, 0.0, 50.0), [0, 0, 100, 50], area).is_none());
    }

    #[test]
    fn rows_follow_the_history_on_the_main_screen_only() {
        // Absolute line 40: grid line 40 - 5 - 30 = 5, shown at row 7 with the view scrolled up by 2.
        assert_eq!(view(false).row(40), 7);
        assert_eq!(view(true).row(3), 3);
    }
}
