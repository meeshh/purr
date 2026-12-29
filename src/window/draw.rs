//! Turning the window's state into GPU instances. This file draws the panes' frames and puts the layers in
//! order; the cells are in `cells.rs`, the tab bar and sidebar in `chrome.rs` and the palette in `palette_view.rs`.

use std::time::Instant;

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton};

use crate::bindings::Panel;
use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::{FontStyle, Glyph};
use crate::gpu::{Frame, Gpu, Instance};
use crate::gpu_images::ImageQuad;
use crate::layout::Rect;
use crate::pane::{PaneId, Program};
use crate::stats::FrameTimes;

use super::cells::PaneLook;
use super::{OsWindow, clip, rgba};

/// The frame being built. Shapes go in `back` and text in `front`, so a highlight never covers a glyph.
pub(super) struct Painter<'a> {
    pub gpu: &'a Gpu,
    pub back: Vec<Instance>,
    pub front: Vec<Instance>,
    /// Inline images, drawn after `back[..split]` and before the rest.
    pub images: Vec<ImageQuad>,
    pub split: usize,
}

impl<'a> Painter<'a> {
    fn new(gpu: &'a Gpu) -> Self {
        Self { gpu, back: Vec::with_capacity(4096), front: Vec::with_capacity(4096), images: Vec::new(), split: 0 }
    }

    /// Puts everything drawn so far under whatever is drawn next.
    pub fn raise(&mut self) {
        self.back.append(&mut self.front);
    }
}

/// One line of text, drawn a cell per character and clipped to `max_cols`.
pub(super) struct Text<'t> {
    pub at: [f32; 2],
    pub text: &'t str,
    pub color: Rgb,
    pub style: FontStyle,
    pub max_cols: usize,
}

/// Where a list row goes: its top-left corner, its width in columns, and whether the keyboard cursor is on it.
pub(super) struct RowSpot {
    pub at: [f32; 2],
    pub cols: usize,
    pub selected: bool,
}

impl OsWindow {
    pub fn render(&mut self, gpu: &Gpu) {
        let start = Instant::now();
        let mut p = Painter::new(gpu);
        // The window is cleared at the sidebar's opacity, and everything right of the sidebar is
        // brought back up to the terminal's: a over b gives a + b(1 - a).
        let left = self.sidebar_width();
        let clear_alpha = if left > 0.0 { config::SIDEBAR_OPACITY } else { config::BACKGROUND_OPACITY };
        if left > 0.0 {
            let size = self.window.inner_size();
            let lift = (config::BACKGROUND_OPACITY - clear_alpha) / (1.0 - clear_alpha);
            let area = Rect::new(left, 0.0, size.width as f32 - left, size.height as f32);
            p.back.push(Instance::rect(area, rgba(theme::BACKGROUND, lift)));
        }
        self.draw_watermark_back(&mut p);
        let ids: Vec<PaneId> = self.geometry.keys().copied().collect();
        for id in ids {
            self.draw_pane(&mut p, id);
        }
        let geometry = &self.geometry;
        self.caches.keep(|id| geometry.contains_key(id));
        self.draw_git(&mut p);
        self.draw_tab_bar(&mut p);
        self.draw_sidebar(&mut p);
        // Images go over the cell backgrounds and under the text.
        p.split = p.back.len();
        p.raise();
        self.draw_search_bar(&mut p);
        p.raise();
        self.draw_notice(&mut p);
        p.raise();
        self.draw_watermark_overlay(&mut p);
        p.raise();
        self.draw_palette(&mut p);
        p.raise();
        self.draw_paste_confirm(&mut p);
        p.raise();
        let frame = Frame { clear: rgba(theme::BACKGROUND, clear_alpha), instances: &p.back, split: p.split, images: &p.images };
        let (built, instances) = (Instant::now(), p.back.len() + p.images.len());
        self.canvas.render(gpu, frame);
        if let Some(stats) = self.stats.as_mut() {
            stats.frame(FrameTimes { start, built, done: Instant::now(), instances });
        }
        if std::mem::take(&mut self.glyphs.overflowed) {
            self.window.request_redraw();
        }
        self.replay_demo_clicks();
    }

    /// Debugging aid (`PURR_DEMO`): clicks queued by the demo script, run once a frame is on screen.
    fn replay_demo_clicks(&mut self) {
        for (x, y) in std::mem::take(&mut self.demo_clicks) {
            self.mouse.pos = PhysicalPosition::new(x, y);
            self.mouse_input(ElementState::Pressed, MouseButton::Left);
            self.mouse_input(ElementState::Released, MouseButton::Left);
            self.window.request_redraw();
        }
    }

    /// One pane: its frame when there is more than one (or in agent mode), then its cells and cursor.
    fn draw_pane(&mut self, p: &mut Painter, id: PaneId) {
        let Some(g) = self.geometry.get(&id).copied() else { return };
        let is_active = self.active_pane_id() == Some(id);
        let multiple = self.geometry.len() > 1;
        // With the keyboard in a sidebar panel, no pane shows as the one you type into.
        let typing = self.panel == Panel::Terminal;
        if multiple || self.agent_mode {
            let bell = self.panes.get(&id).is_some_and(|p| p.bell);
            let receiving =
                self.tab().is_some_and(super::Tab::is_broadcasting) && self.panes.get(&id).is_some_and(|p| p.program == Program::Shell);
            let color = if is_active && typing {
                theme::active_border(self.active_ws)
            } else if receiving {
                theme::BROADCAST_BORDER
            } else if bell {
                theme::BELL_BORDER
            } else {
                theme::INACTIVE_BORDER
            };
            p.back.push(Instance::frame(g.border, config::FRAME_RADIUS * self.scale(), config::BORDER_WIDTH_PX, rgba(color, 1.0)));
        }
        let alpha = if multiple && !is_active { config::INACTIVE_TEXT_ALPHA } else { 1.0 };
        self.draw_cells(p, id, PaneLook { area: g.text, focused: is_active && self.focused && typing, alpha });
        if self.agent_mode && self.panes.get(&id).is_some_and(|p| p.mic.shown) {
            self.draw_mic_badge(p, g.border);
        }
    }

    /// A ☎ on the pane's top border, one cell in from the right, for a process using the microphone.
    fn draw_mic_badge(&mut self, p: &mut Painter, border: Rect) {
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let at = [border.x + border.w - 3.0 * cw, border.y - ch / 2.0];
        p.back.push(Instance::rect(Rect::new(at[0], at[1], 2.0 * cw, ch), rgba(theme::BACKGROUND, 1.0)));
        self.draw_text(p, &Text { at, text: "☎", color: config::AGENT_WAITING, style: FontStyle::Regular, max_cols: 2 });
    }

    /// Draws `text` into the front layer. Returns the columns used.
    pub(super) fn draw_text(&mut self, p: &mut Painter, text: &Text) -> usize {
        let cw = self.glyphs.metrics.cell_w;
        let shown = clip(text.text, text.max_cols);
        let [mut x, y] = text.at;
        let mut used = 0;
        for c in shown.chars() {
            if c != ' '
                && let Some(g) = self.glyph(p.gpu, (c, text.style))
            {
                p.front.push(Instance::glyph(self.place(&g, [x, y]), g.uv, rgba(text.color, 1.0), g.colored));
            }
            x += cw;
            used += 1;
        }
        used
    }

    pub(super) fn glyph(&mut self, gpu: &Gpu, key: (char, FontStyle)) -> Option<Glyph> {
        self.glyphs.get(&gpu.queue, &self.canvas.atlas, key)
    }

    /// Where a glyph's top-left corner goes for a cell whose top-left corner is `cell`.
    pub(super) fn place(&self, g: &Glyph, cell: [f32; 2]) -> [f32; 2] {
        [(cell[0] + g.left).round(), (cell[1] + self.glyphs.metrics.baseline - g.top).round()]
    }

    /// A colour from the palette, for programs that ask (OSC 4/10/11).
    pub fn color_for(&self, id: PaneId, index: usize) -> Rgb {
        let override_ = self.panes.get(&id).and_then(|p| p.term.lock().colors()[index]);
        override_.map_or_else(|| default_color(index), |c| [c.r, c.g, c.b])
    }

    pub fn text_area_size(&self, id: PaneId) -> Option<WindowSize> {
        let pane = self.panes.get(&id)?;
        let m = &self.glyphs.metrics;
        Some(WindowSize {
            num_lines: pane.lines() as u16,
            num_cols: pane.cols() as u16,
            cell_width: m.cell_w as u16,
            cell_height: m.cell_h as u16,
        })
    }
}

pub(super) fn push_frame(out: &mut Vec<Instance>, r: Rect, t: f32, color: [f32; 4]) {
    out.push(Instance::rect(Rect::new(r.x, r.y, r.w, t), color));
    out.push(Instance::rect(Rect::new(r.x, r.y + r.h - t, r.w, t), color));
    out.push(Instance::rect(Rect::new(r.x, r.y + t, t, r.h - 2.0 * t), color));
    out.push(Instance::rect(Rect::new(r.x + r.w - t, r.y + t, t, r.h - 2.0 * t), color));
}

pub(super) fn resolve(color: Color, colors: &Colors) -> Rgb {
    match color {
        Color::Spec(c) => [c.r, c.g, c.b],
        Color::Indexed(i) => colors[i as usize].map_or_else(|| theme::indexed(i), |c| [c.r, c.g, c.b]),
        Color::Named(n) => colors[n].map_or_else(|| default_color(n as usize), |c| [c.r, c.g, c.b]),
    }
}

fn default_color(index: usize) -> Rgb {
    const FG: usize = NamedColor::Foreground as usize;
    const BG: usize = NamedColor::Background as usize;
    const CURSOR: usize = NamedColor::Cursor as usize;
    const DIM_BLACK: usize = NamedColor::DimBlack as usize;
    const DIM_WHITE: usize = NamedColor::DimWhite as usize;
    const BRIGHT_FG: usize = NamedColor::BrightForeground as usize;
    const DIM_FG: usize = NamedColor::DimForeground as usize;
    match index {
        0..=255 => theme::indexed(index as u8),
        FG | BRIGHT_FG => theme::FOREGROUND,
        BG => theme::BACKGROUND,
        CURSOR => theme::CURSOR,
        DIM_BLACK..=DIM_WHITE => theme::dim(theme::ANSI[index - DIM_BLACK]),
        DIM_FG => theme::dim(theme::FOREGROUND),
        _ => theme::FOREGROUND,
    }
}
