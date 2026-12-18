//! The watermark in the top-right corner: the faint logo with the version under it. When an update is pending it
//! lights up over the text with a label, and a click on it (if the label is clickable) asks the app to act.

use crate::config::{self, theme};
use crate::glyphs::FontStyle;
use crate::gpu::{Instance, LOGO, WORDMARK};
use crate::layout::Rect;
use crate::update::Badge;

use super::draw::{Painter, Text};
use super::{OsWindow, rgba};

/// What the label says, and where the clickable watermark was drawn last frame.
#[derive(Default)]
pub(super) struct WatermarkUi {
    badge: Option<Badge>,
    hit: Option<Rect>,
}

/// The logo's right edge and bottom edge within its 272×110-unit box, in units.
const DRAWN_RIGHT: f32 = 268.0;
const DRAWN_BOTTOM: f32 = 106.0;

/// Where a label of `cols` columns goes so it ends at the logo's drawn right edge, `gap` under its drawn bottom.
fn label_origin(logo: Rect, unit: f32, cols: usize, cell: [f32; 2]) -> [f32; 2] {
    let x = logo.x + DRAWN_RIGHT * unit - cols as f32 * cell[0];
    let y = logo.y + DRAWN_BOTTOM * unit + (cell[1] * 0.5).round();
    [x.round(), y.round()]
}

/// The smallest rectangle holding both.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
}

impl OsWindow {
    pub fn set_update_badge(&mut self, b: Badge) {
        self.watermark = WatermarkUi { badge: Some(b), hit: None };
        self.window.request_redraw();
    }

    /// The logo's box in the top-right corner. Its drawing is within x 14..268 and y 10.6..106 of the
    /// 272×110 units, so that is what gets aligned to the inset.
    fn logo_area(&self) -> (Rect, f32) {
        let s = self.scale();
        let unit = config::LOGO_HEIGHT * s / 110.0;
        let inset = config::LOGO_INSET * s;
        let x = (self.window.inner_size().width as f32 - inset - 268.0 * unit).round();
        let y = (inset - 10.6 * unit).round();
        (Rect::new(x, y, 272.0 * unit, 110.0 * unit), unit)
    }

    /// Where the label's text starts, and its width in columns.
    fn label_spot(&self, text: &str) -> ([f32; 2], usize) {
        let (area, unit) = self.logo_area();
        let cols = text.chars().count();
        let m = &self.glyphs.metrics;
        (label_origin(area, unit, cols, [m.cell_w, m.cell_h]), cols)
    }

    /// The logo, faint, under the text and any cell backgrounds, with the version label under it.
    /// While an update is pending, `draw_watermark_overlay` draws both instead.
    pub(super) fn draw_watermark_back(&mut self, p: &mut Painter) {
        self.watermark.hit = None;
        let pending = self.watermark.badge.as_ref().is_some_and(|b| b.pending);
        if pending {
            return;
        }
        let (area, _) = self.logo_area();
        p.back.push(Instance::shape(LOGO, area, rgba(theme::LOGO, config::LOGO_ALPHA)));
        p.back.push(Instance::shape(WORDMARK, area, rgba(theme::FOREGROUND, config::WORDMARK_ALPHA)));
        let Some(text) = self.watermark.badge.as_ref().map(|b| b.text.clone()) else { return };
        let (at, max_cols) = self.label_spot(&text);
        let color = theme::faint(theme::FOREGROUND, config::VERSION_LABEL_PERCENT);
        self.draw_text(p, &Text { at, text: &text, color, style: FontStyle::Regular, max_cols });
        p.raise();
    }

    /// A pending update: the logo at full strength with its label on a chip, over the panes' text.
    pub(super) fn draw_watermark_overlay(&mut self, p: &mut Painter) {
        let Some(badge) = self.watermark.badge.clone().filter(|b| b.pending) else { return };
        let (area, _) = self.logo_area();
        p.back.push(Instance::shape(LOGO, area, rgba(theme::LOGO, 1.0)));
        p.back.push(Instance::shape(WORDMARK, area, rgba(theme::FOREGROUND, 1.0)));
        let (at, max_cols) = self.label_spot(&badge.text);
        let chip = self.draw_chip(p, at, max_cols);
        let color = if badge.clickable { theme::ACTIVE_BORDER } else { theme::FOREGROUND };
        self.draw_text(p, &Text { at, text: &badge.text, color, style: FontStyle::Regular, max_cols });
        self.watermark.hit = badge.clickable.then(|| union(area, chip));
        p.raise();
    }

    /// The chip behind a label starting at `at`, `cols` columns wide, padded half a cell. Returns its rectangle.
    fn draw_chip(&self, p: &mut Painter, at: [f32; 2], cols: usize) -> Rect {
        let m = &self.glyphs.metrics;
        let pad = (m.cell_w * 0.5).round();
        let chip = Rect::new(at[0] - pad, at[1] - pad, cols as f32 * m.cell_w + 2.0 * pad, m.cell_h + 2.0 * pad);
        p.back.push(Instance::rect(chip, rgba(config::PALETTE_BG, 1.0)));
        chip
    }

    pub(super) fn watermark_hit(&self, x: f32, y: f32) -> bool {
        self.watermark.hit.is_some_and(|r| r.contains(x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_ends_at_the_logos_drawn_edge() {
        let logo = Rect::new(100.0, 0.0, 272.0, 110.0);
        let at = label_origin(logo, 1.0, 5, [10.0, 20.0]);
        assert_eq!(at, [318.0, 116.0]);
    }

    #[test]
    fn union_covers_both() {
        let u = union(Rect::new(10.0, 10.0, 20.0, 20.0), Rect::new(0.0, 25.0, 15.0, 30.0));
        assert_eq!((u.x, u.y, u.w, u.h), (0.0, 10.0, 30.0, 45.0));
    }
}
