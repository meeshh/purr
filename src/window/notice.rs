//! The "updated to vX" notice: a one-row bar in the bottom-right corner that opens the release notes.

use std::time::Instant;

use crate::config::{self, theme};
use crate::glyphs::FontStyle;
use crate::gpu::Instance;
use crate::layout::Rect;
use crate::whats_new;

use super::draw::{Painter, Text};
use super::{OsWindow, clip, rgba};

pub(super) struct Notice {
    text: String,
    url: String,
    until: Instant,
    rect: Option<Rect>,
}

impl Notice {
    fn new(version: &str, now: Instant) -> Notice {
        Notice {
            text: format!("Updated to v{version} — what's new"),
            url: whats_new::release_url(version),
            until: now + whats_new::SHOW_FOR,
            rect: None,
        }
    }

    fn expired(&self, now: Instant) -> bool {
        now >= self.until
    }
}

impl OsWindow {
    pub fn show_notice(&mut self, version: &str, now: Instant) {
        self.notice = Some(Notice::new(version, now));
        self.window.request_redraw();
    }

    pub fn notice_deadline(&self) -> Option<Instant> {
        self.notice.as_ref().map(|n| n.until)
    }

    pub fn expire_notice(&mut self, now: Instant) {
        if self.notice.as_ref().is_some_and(|n| n.expired(now)) {
            self.notice = None;
            self.window.request_redraw();
        }
    }

    pub(super) fn notice_click(&mut self, x: f32, y: f32) -> bool {
        let hit = self.notice.as_ref().is_some_and(|n| n.rect.is_some_and(|r| r.contains(x, y)));
        if hit && let Some(n) = self.notice.take() {
            crate::platform::open_url(&n.url);
            self.window.request_redraw();
        }
        hit
    }

    pub(super) fn dismiss_notice(&mut self) -> bool {
        let shown = self.notice.take().is_some();
        if shown {
            self.window.request_redraw();
        }
        shown
    }

    pub(super) fn draw_notice(&mut self, p: &mut Painter) {
        let size = self.window.inner_size();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let Some(n) = self.notice.as_mut() else { return };
        let max_cols = ((size.width as f32 / cw) as usize).saturating_sub(2);
        let text = clip(&n.text, max_cols);
        let w = (text.chars().count() + 2) as f32 * cw;
        let rect = Rect::new((size.width as f32 - cw - w).max(0.0), size.height as f32 - ch * 2.0, w, ch);
        n.rect = Some(rect);
        p.back.push(Instance::rect(rect, rgba(config::PALETTE_BG, 1.0)));
        p.back.push(Instance::rect(Rect::new(rect.x, rect.y, rect.w, 1.0), rgba(config::PALETTE_BORDER, 1.0)));
        let text = Text { at: [rect.x + cw, rect.y], text: &text, color: theme::FOREGROUND, style: FontStyle::Regular, max_cols };
        self.draw_text(p, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn expires_after_the_show_time() {
        let t = Instant::now();
        let n = Notice::new("0.1.5", t);
        assert!(!n.expired(t + Duration::from_secs(11)));
        assert!(n.expired(t + whats_new::SHOW_FOR));
        assert_eq!(n.text, "Updated to v0.1.5 — what's new");
    }
}
