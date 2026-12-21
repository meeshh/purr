//! A pane's cells. They are read from the terminal into a list while its lock is held, turned into instances
//! once the lock is released (so the thread parsing the shell's output waits less), and kept between frames in
//! the pane's cache (`pane_cache.rs`) until something they depend on changes.

use std::sync::PoisonError;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};

use crate::config::theme::{self, Rgb};
use crate::glyphs::FontStyle;
use crate::gpu::{Gpu, Instance};
use crate::gpu_images::ImageQuad;
use crate::layout::Rect;
use crate::links::Span;
use crate::pane::{EventProxy, PaneId};

use super::draw::{Painter, push_frame, resolve};
use super::images::{ImageView, push_quads};
use super::pane_cache::Layers;
use super::prompts::{Margin, failed_rects};
use super::search_view::Tints;
use super::{OsWindow, rgba};

/// How a pane's cells are drawn: where, whether its cursor is the focused block, and the text's opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaneLook {
    pub area: Rect,
    pub focused: bool,
    pub alpha: f32,
}

/// One cell to draw, as read from the terminal: where, how wide, what, and in which colours.
struct CellPaint {
    at: [f32; 2],
    width: f32,
    c: char,
    flags: Flags,
    /// The text colour, with the pane's opacity.
    fg: [f32; 4],
    bg: Option<Rgb>,
    /// Underlined as the link under the mouse.
    underline: bool,
}

/// What drawing a pane needs from its terminal, copied out so the lock is held only while reading it.
#[derive(Default)]
struct Snapshot {
    cells: Vec<CellPaint>,
    /// The red marks beside prompts whose command failed.
    failed: Vec<Rect>,
    /// The cursor, unless it's hidden or a focused block (drawn with its cell).
    cursor: Option<([f32; 2], CursorShape)>,
    alpha: f32,
}

/// Where a pane's cells go: the text area, the cell size, whether its cursor is the focused block, and the
/// text's opacity.
struct CellGrid {
    area: Rect,
    cell: [f32; 2],
    focused: bool,
    /// The text's opacity.
    alpha: f32,
}

impl CellGrid {
    fn at(&self, line: i32, col: usize) -> [f32; 2] {
        [(self.area.x + col as f32 * self.cell[0]).round(), (self.area.y + line as f32 * self.cell[1]).round()]
    }
}

/// What a cell is under, besides the terminal's own state: the search's matches and the link under the mouse.
struct Overlays {
    tints: Option<Tints>,
    hover: Option<Span>,
}

impl OsWindow {
    /// A pane's cells, from its cache when nothing they depend on has changed since the last frame.
    pub(super) fn draw_cells(&mut self, p: &mut Painter, id: PaneId, look: PaneLook) {
        let mut cache = self.caches.take(id);
        let kept = cache.is_fresh(look, self.glyphs.generation);
        if !kept {
            // The atlas generation is taken before drawing, so a reset during it leaves the cache stale.
            cache.start(look, self.glyphs.generation);
            let snapshot = self.read_cells_of(id, look, &mut cache.layers.images);
            self.paint(p.gpu, &snapshot, &mut cache.layers);
        }
        if let Some(stats) = self.stats.as_mut() {
            stats.pane(kept);
        }
        cache.layers.copy_into(p);
        self.caches.put(id, cache);
    }

    /// Something in pane `id`'s terminal changed, so its cells are drawn again next frame.
    pub fn pane_changed(&mut self, id: PaneId) {
        self.caches.invalidate(id);
    }

    /// The window got an event, which can change how any of its panes look (selection, search, the link under
    /// the mouse, scrolling, focus): every pane is drawn again next frame.
    pub fn view_changed(&mut self) {
        self.caches.invalidate_all();
    }

    /// Reads the pane's cells, failed-prompt marks, images and cursor while its terminal is locked.
    fn read_cells_of(&mut self, id: PaneId, look: PaneLook, images: &mut Vec<ImageQuad>) -> Snapshot {
        let Some(pane) = self.panes.get(&id) else { return Snapshot::default() };
        let (term, marks, shared_images) = (pane.term.clone(), pane.marks.clone(), pane.images.clone());
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let term = term.lock();
        let overlays = Overlays { tints: self.search_tints(id, &term), hover: self.hovered_span(id) };
        let grid = CellGrid { area: look.area, cell: [cw, ch], focused: look.focused, alpha: look.alpha };
        let mut snapshot = read_cells(&term, &grid, &overlays);
        snapshot.alpha = look.alpha;

        let width = (2.0 * self.scale()).round().max(1.0);
        let margin = Margin { x: look.area.x - width - 1.0, y: look.area.y, cell_h: ch, width };
        let marks = marks.lock().unwrap_or_else(PoisonError::into_inner);
        snapshot.failed = failed_rects(&term, &marks, margin);
        let view = ImageView::new(look.area, [cw, ch], &term, &marks);
        push_quads(&shared_images, &view, images);
        snapshot
    }

    /// Turns a snapshot into instances: backgrounds and marks under the text, glyphs and the cursor over it.
    fn paint(&mut self, gpu: &Gpu, snapshot: &Snapshot, out: &mut Layers) {
        let ch = self.glyphs.metrics.cell_h;
        for cell in &snapshot.cells {
            if let Some(bg) = cell.bg {
                out.back.push(Instance::rect(Rect::new(cell.at[0], cell.at[1], cell.width, ch), rgba(bg, 1.0)));
            }
            self.paint_text(gpu, cell, &mut out.front);
        }
        for &rect in &snapshot.failed {
            out.back.push(Instance::rect(rect, rgba(theme::FAILED_MARK, snapshot.alpha)));
        }
        if let Some((at, shape)) = snapshot.cursor {
            self.draw_cursor(&mut out.front, at, shape);
        }
    }

    /// A cell's glyph, underline and strikeout.
    fn paint_text(&mut self, gpu: &Gpu, cell: &CellPaint, out: &mut Vec<Instance>) {
        let (flags, fg) = (cell.flags, cell.fg);
        if cell.c != ' ' && cell.c != '\t' && !flags.contains(Flags::HIDDEN) {
            let style = match (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)) {
                (true, true) => FontStyle::BoldItalic,
                (true, false) => FontStyle::Bold,
                (false, true) => FontStyle::Italic,
                (false, false) => FontStyle::Regular,
            };
            if let Some(g) = self.glyph(gpu, (cell.c, style)) {
                out.push(Instance::glyph(self.place(&g, cell.at), g.uv, fg, g.colored));
            }
        }
        let m = &self.glyphs.metrics;
        let [x, y] = cell.at;
        if flags.intersects(Flags::ALL_UNDERLINES) || cell.underline {
            out.push(Instance::rect(Rect::new(x, y + m.underline_pos, cell.width, m.underline_thickness), fg));
        }
        if flags.contains(Flags::STRIKEOUT) {
            out.push(Instance::rect(Rect::new(x, y + m.strikeout_pos, cell.width, m.underline_thickness), fg));
        }
    }

    /// A beam, underline or hollow-block cursor in the cell at `at`.
    fn draw_cursor(&self, out: &mut Vec<Instance>, at: [f32; 2], shape: CursorShape) {
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let [x, y] = at;
        let color = rgba(theme::CURSOR, 1.0);
        let thick = (self.scale() * 1.5).round().max(1.0);
        match shape {
            CursorShape::Beam => out.push(Instance::rect(Rect::new(x, y, thick, ch), color)),
            CursorShape::Underline => out.push(Instance::rect(Rect::new(x, y + ch - thick, cw, thick), color)),
            _ => push_frame(out, Rect::new(x, y, cw, ch), thick, color),
        }
    }
}

/// The visible cells with their final colours, and where the cursor goes.
fn read_cells(term: &Term<EventProxy>, grid: &CellGrid, overlays: &Overlays) -> Snapshot {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let cursor_at = (cursor.point.line.0 + offset, cursor.point.column.0);
    let block_cursor = grid.focused && cursor.shape == CursorShape::Block;
    let mut cells = Vec::with_capacity(term.screen_lines() * term.columns());
    for cell in content.display_iter {
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let (line, col) = (cell.point.line.0 + offset, cell.point.column.0);
        let marks = Marks {
            cursor: block_cursor && (line, col) == cursor_at,
            selected: content.selection.is_some_and(|s| s.contains(cell.point)),
            tint: overlays.tints.as_ref().and_then(|t| t.at(cell.point)),
        };
        let (fg, bg) = cell_colors(cell.cell, content.colors, marks);
        let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2.0 * grid.cell[0] } else { grid.cell[0] };
        let underline = is_hovered(overlays.hover.as_ref(), cell.cell, cell.point);
        let fg = rgba(fg, grid.alpha);
        cells.push(CellPaint { at: grid.at(line, col), width, c: cell.c, flags: cell.flags, fg, bg, underline });
    }
    let (line, col) = cursor_at;
    let shown = cursor.shape != CursorShape::Hidden && !block_cursor && line >= 0 && (line as usize) < term.screen_lines();
    let cursor = shown.then(|| (grid.at(line, col), cursor.shape));
    Snapshot { cells, cursor, ..Snapshot::default() }
}

/// Why a cell is highlighted, if it is: it has the block cursor, it is selected, or it is in a search match
/// (a text colour, `None` for the cell's own, and a background).
struct Marks {
    cursor: bool,
    selected: bool,
    tint: Option<(Option<Rgb>, Rgb)>,
}

/// Whether `cell` is part of the link under the mouse.
fn is_hovered(hover: Option<&Span>, cell: &Cell, point: Point) -> bool {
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
