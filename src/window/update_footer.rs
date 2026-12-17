//! The update line under the Sessions box: "purr 0.1.9", "Update to X", "Restart to update", ...

use crate::agents::AgentState;
use crate::config::{self, theme};
use crate::glyphs::FontStyle;
use crate::layout::Rect;

use super::OsWindow;
use super::draw::{Painter, Text};

/// What the footer says, and where it was drawn last frame (only when it can be clicked).
pub(super) struct FooterUi {
    footer: crate::update::Footer,
    hit: Option<Rect>,
}

impl OsWindow {
    pub fn set_update_footer(&mut self, f: crate::update::Footer) {
        self.update = Some(FooterUi { footer: f, hit: None });
        self.window.request_redraw();
    }

    /// The room the line takes from the bottom of the sidebar: one row and some air, in agent mode.
    pub(super) fn footer_height(&self) -> f32 {
        if !self.agent_mode || self.update.is_none() {
            return 0.0;
        }
        let ch = self.glyphs.metrics.cell_h;
        ch + (ch * 0.5).round()
    }

    /// Draws the line under the Sessions box, at the sidebar's left inset.
    pub(super) fn draw_update_footer(&mut self, p: &mut Painter) {
        if let Some(ui) = self.update.as_mut() {
            ui.hit = None;
        }
        let height = self.footer_height();
        let Some(ui) = self.update.as_ref().filter(|_| height > 0.0) else { return };
        let (text, clickable) = (ui.footer.text.clone(), ui.footer.clickable);
        let cw = self.glyphs.metrics.cell_w;
        let r = self.sidebar_boxes()[1];
        let inset = config::BORDER_WIDTH_PX + ((config::WINDOW_PADDING * self.scale()).round()).max((cw * 0.75).round());
        let at = [r.x + inset, (r.y + r.h + (height - self.glyphs.metrics.cell_h) * 0.5).round()];
        let max_cols = (((r.w - 2.0 * inset) / cw).floor().max(1.0)) as usize;
        let color = if clickable { theme::ACTIVE_BORDER } else { theme::dim(theme::FOREGROUND) };
        self.draw_text(p, &Text { at, text: &text, color, style: FontStyle::Regular, max_cols });
        if clickable && let Some(ui) = self.update.as_mut() {
            ui.hit = Some(Rect::new(r.x, r.y + r.h, r.w, height));
        }
    }

    pub(super) fn update_footer_hit(&self, x: f32, y: f32) -> bool {
        self.update.as_ref().and_then(|u| u.hit).is_some_and(|r| r.contains(x, y))
    }

    /// (programs, agents) running in this window: agents are the panes with an agent in them, programs the
    /// other panes with something besides their shell in front.
    pub fn busy_counts(&self) -> (usize, usize) {
        let mut counts = (0, 0);
        for pane in self.panes.values() {
            if pane.agent.kind.is_some() && pane.agent.state != AgentState::Shell {
                counts.1 += 1;
            } else if matches!(pane.foreground(), Some((_, false))) {
                counts.0 += 1;
            }
        }
        counts
    }
}
