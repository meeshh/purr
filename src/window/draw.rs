//! Turning the window's state into GPU instances. This file draws the panes, their frames and cursors; the tab bar and sidebar are in `chrome.rs` and the palette in `palette_view.rs`.

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton};

use crate::bindings::Panel;
use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::{FontStyle, Glyph};
use crate::gpu::{Frame, Gpu, Instance};
use crate::gpu_images::ImageQuad;
use crate::layout::Rect;
use crate::pane::{PaneId, Program};

use super::images::{ImageView, push_quads};
use super::prompts::{Margin, failed_rects};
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

/// How a pane's cells are drawn: where, whether its cursor is the focused block, and the text's opacity.
#[derive(Clone, Copy)]
struct PaneLook {
    area: Rect,
    focused: bool,
    alpha: f32,
}

/// Where one cell is drawn, how many columns wide, and its text colour.
struct CellSpot {
    at: [f32; 2],
    width: f32,
    fg: [f32; 4],
    /// Underlined as the link under the mouse.
    underline: bool,
}

impl OsWindow {
    pub fn render(&mut self, gpu: &Gpu) {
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
        self.canvas.render(gpu, frame);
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
    }

    fn draw_cells(&mut self, p: &mut Painter, id: PaneId, look: PaneLook) {
        let Some(pane) = self.panes.get(&id) else { return };
        let term = pane.term.clone();
        let shared_marks = pane.marks.clone();
        let images = pane.images.clone();
        let term = term.lock();
        let content = term.renderable_content();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let offset = content.display_offset as i32;
        let cursor = content.cursor;
        let cursor_at = (cursor.point.line.0 + offset, cursor.point.column.0);
        let block_cursor = look.focused && cursor.shape == CursorShape::Block;
        let tints = self.search_tints(id, &term);
        let hover = self.hovered_span(id);

        for cell in content.display_iter {
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let (line, col) = (cell.point.line.0 + offset, cell.point.column.0);
            let at = [(look.area.x + col as f32 * cw).round(), (look.area.y + line as f32 * ch).round()];
            let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2.0 * cw } else { cw };
            let marks = Marks {
                cursor: block_cursor && (line, col) == cursor_at,
                selected: content.selection.is_some_and(|s| s.contains(cell.point)),
                tint: tints.as_ref().and_then(|t| t.at(cell.point)),
            };
            let (fg, bg) = cell_colors(cell.cell, content.colors, marks);
            if let Some(bg) = bg {
                p.back.push(Instance::rect(Rect::new(at[0], at[1], width, ch), rgba(bg, 1.0)));
            }
            let underline = is_hovered(hover.as_ref(), cell.cell, cell.point);
            self.draw_cell_text(p, cell.cell, CellSpot { at, width, fg: rgba(fg, look.alpha), underline });
        }

        // A red mark in the padding beside each prompt whose command failed.
        let width = (2.0 * self.scale()).round().max(1.0);
        let margin = Margin { x: look.area.x - width - 1.0, y: look.area.y, cell_h: ch, width };
        let marks = shared_marks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for rect in failed_rects(&term, &marks, margin) {
            p.back.push(Instance::rect(rect, rgba(theme::FAILED_MARK, look.alpha)));
        }
        let view = ImageView::new(look.area, [cw, ch], &term, &marks);
        push_quads(&images, &view, &mut p.images);
        drop(marks);

        // The cursor, unless it's a focused block (drawn with its cell above).
        let (line, col) = cursor_at;
        if cursor.shape != CursorShape::Hidden && !block_cursor && line >= 0 && (line as usize) < term.screen_lines() {
            let at = [(look.area.x + col as f32 * cw).round(), (look.area.y + line as f32 * ch).round()];
            self.draw_cursor(p, at, cursor.shape);
        }
    }

    /// A cell's glyph, underline and strikeout.
    fn draw_cell_text(&mut self, p: &mut Painter, cell: &Cell, spot: CellSpot) {
        let flags = cell.flags;
        if cell.c != ' ' && cell.c != '\t' && !flags.contains(Flags::HIDDEN) {
            let style = match (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)) {
                (true, true) => FontStyle::BoldItalic,
                (true, false) => FontStyle::Bold,
                (false, true) => FontStyle::Italic,
                (false, false) => FontStyle::Regular,
            };
            if let Some(g) = self.glyph(p.gpu, (cell.c, style)) {
                p.front.push(Instance::glyph(self.place(&g, spot.at), g.uv, spot.fg, g.colored));
            }
        }
        let m = &self.glyphs.metrics;
        let [x, y] = spot.at;
        if flags.intersects(Flags::ALL_UNDERLINES) || spot.underline {
            p.front.push(Instance::rect(Rect::new(x, y + m.underline_pos, spot.width, m.underline_thickness), spot.fg));
        }
        if flags.contains(Flags::STRIKEOUT) {
            p.front.push(Instance::rect(Rect::new(x, y + m.strikeout_pos, spot.width, m.underline_thickness), spot.fg));
        }
    }

    /// A beam, underline or hollow-block cursor in the cell at `at`.
    fn draw_cursor(&self, p: &mut Painter, at: [f32; 2], shape: CursorShape) {
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let [x, y] = at;
        let color = rgba(theme::CURSOR, 1.0);
        let thick = (self.scale() * 1.5).round().max(1.0);
        match shape {
            CursorShape::Beam => p.front.push(Instance::rect(Rect::new(x, y, thick, ch), color)),
            CursorShape::Underline => p.front.push(Instance::rect(Rect::new(x, y + ch - thick, cw, thick), color)),
            _ => push_frame(&mut p.front, Rect::new(x, y, cw, ch), thick, color),
        }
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

    fn glyph(&mut self, gpu: &Gpu, key: (char, FontStyle)) -> Option<Glyph> {
        self.glyphs.get(&gpu.queue, &self.canvas.atlas, key)
    }

    /// Where a glyph's top-left corner goes for a cell whose top-left corner is `cell`.
    fn place(&self, g: &Glyph, cell: [f32; 2]) -> [f32; 2] {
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

/// Why a cell is highlighted, if it is: it has the block cursor, it is selected, or it is in a search match
/// (a text colour, `None` for the cell's own, and a background).
struct Marks {
    cursor: bool,
    selected: bool,
    tint: Option<(Option<Rgb>, Rgb)>,
}

/// Whether `cell` is part of the link under the mouse.
fn is_hovered(hover: Option<&crate::links::Span>, cell: &Cell, point: Point) -> bool {
    hover.is_some_and(|s| s.contains(cell, point))
}

/// A cell's text colour and, unless it is the terminal's own background, its background colour, after dim and
/// inverse. The block cursor, then the selection, then a search match replace them.
fn cell_colors(cell: &Cell, colors: &Colors, marks: Marks) -> (Rgb, Option<Rgb>) {
    if marks.cursor {
        return (theme::CURSOR_TEXT, Some(theme::CURSOR));
    }
    if marks.selected {
        return (theme::SELECTION_FG, Some(theme::SELECTION_BG));
    }
    let (fg, bg) = plain_colors(cell, colors);
    match marks.tint {
        Some((tint_fg, tint_bg)) => (tint_fg.unwrap_or(fg), Some(tint_bg)),
        None => (fg, bg),
    }
}

fn plain_colors(cell: &Cell, colors: &Colors) -> (Rgb, Option<Rgb>) {
    let mut fg = resolve(cell.fg, colors);
    let mut bg = resolve(cell.bg, colors);
    let mut own_bg = cell.bg != Color::Named(NamedColor::Background);
    if cell.flags.contains(Flags::DIM) {
        fg = theme::dim(fg);
    }
    if cell.flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
        own_bg = true;
    }
    (fg, own_bg.then_some(bg))
}

pub(super) fn push_frame(out: &mut Vec<Instance>, r: Rect, t: f32, color: [f32; 4]) {
    out.push(Instance::rect(Rect::new(r.x, r.y, r.w, t), color));
    out.push(Instance::rect(Rect::new(r.x, r.y + r.h - t, r.w, t), color));
    out.push(Instance::rect(Rect::new(r.x, r.y + t, t, r.h - 2.0 * t), color));
    out.push(Instance::rect(Rect::new(r.x + r.w - t, r.y + t, t, r.h - 2.0 * t), color));
}

fn resolve(color: Color, colors: &Colors) -> Rgb {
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
