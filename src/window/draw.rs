//! Turning the window's state into GPU instances: panes, frames, tab bar, sidebar and palette.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton};
use winit::window::UserAttentionType;

use crate::agents::{self, AgentState, Foreground, Signal};
use crate::bindings::Panel;
use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::FontStyle;
use crate::gpu::{Gpu, Instance, LOGO, TRIANGLE_LOWER_RIGHT, TRIANGLE_UPPER_LEFT, WORDMARK};
use crate::layout::Rect;
use crate::palette::{Mode, Pick};
use crate::pane::{self, Pane, PaneId};

use super::{Alert, OsWindow, SidebarHit, Tab, clip, rgba};

impl OsWindow {
    pub fn render(&mut self, gpu: &Gpu) {
        let mut back = Vec::with_capacity(4096);
        let mut front = Vec::with_capacity(4096);
        let active = self.active_pane_id();
        let multiple = self.geometry.len() > 1;
        // With the keyboard in a sidebar panel, no pane shows as the one you type into.
        let typing = self.panel == Panel::Terminal;
        // The window is cleared at the sidebar's opacity, and everything right of the sidebar is
        // brought back up to the terminal's: a over b gives a + b(1 - a).
        let left = self.sidebar_width();
        let clear_alpha = if left > 0.0 { config::SIDEBAR_OPACITY } else { config::BACKGROUND_OPACITY };
        if left > 0.0 {
            let size = self.window.inner_size();
            let lift = (config::BACKGROUND_OPACITY - clear_alpha) / (1.0 - clear_alpha);
            back.push(Instance::rect(left, 0.0, size.width as f32 - left, size.height as f32, rgba(theme::BACKGROUND, lift)));
        }
        self.draw_logo(&mut back);
        let ids: Vec<PaneId> = self.geometry.keys().copied().collect();
        for id in ids {
            let g = self.geometry[&id];
            let is_active = Some(id) == active;
            if multiple || self.agent_mode {
                let bell = self.panes.get(&id).is_some_and(|p| p.bell);
                let color = if is_active && typing {
                    theme::ACTIVE_BORDER
                } else if bell {
                    theme::BELL_BORDER
                } else {
                    theme::INACTIVE_BORDER
                };
                let b = g.border;
                back.push(Instance::frame(
                    b.x,
                    b.y,
                    b.w,
                    b.h,
                    config::FRAME_RADIUS * self.scale(),
                    config::BORDER_WIDTH_PX,
                    rgba(color, 1.0),
                ));
            }
            let text_alpha = if multiple && !is_active { config::INACTIVE_TEXT_ALPHA } else { 1.0 };
            self.draw_pane(gpu, id, g.text, is_active && self.focused && typing, text_alpha, &mut back, &mut front);
        }
        self.draw_tab_bar(gpu, &mut back, &mut front);
        self.draw_sidebar(gpu, &mut back, &mut front);

        back.append(&mut front);
        self.draw_palette(gpu, &mut back);
        let snapshot = std::env::var_os("PURR_SNAPSHOT").map(PathBuf::from);
        self.canvas.render(gpu, rgba(theme::BACKGROUND, clear_alpha), &back, snapshot.as_deref());
        if std::mem::take(&mut self.glyphs.overflowed) {
            self.window.request_redraw();
        }
        for (x, y) in std::mem::take(&mut self.demo_clicks) {
            self.mouse.pos = PhysicalPosition::new(x, y);
            self.mouse_input(ElementState::Pressed, MouseButton::Left);
            self.mouse_input(ElementState::Released, MouseButton::Left);
            self.window.request_redraw();
        }
    }

    /// The purr logo, faint, in the top-right corner, under the text and any cell backgrounds.
    /// Its 272×110-unit box has the drawing within x 14..268 and y 10.6..106, so that is what gets aligned.
    fn draw_logo(&self, back: &mut Vec<Instance>) {
        let s = self.scale();
        let unit = config::LOGO_HEIGHT * s / 110.0;
        let (w, h) = (272.0 * unit, 110.0 * unit);
        let inset = config::LOGO_INSET * s;
        let x = (self.window.inner_size().width as f32 - inset - 268.0 * unit).round();
        let y = (inset - 10.6 * unit).round();
        back.push(Instance::shape(LOGO, x, y, w, h, rgba(theme::LOGO, config::LOGO_ALPHA)));
        back.push(Instance::shape(WORDMARK, x, y, w, h, rgba(theme::FOREGROUND, config::WORDMARK_ALPHA)));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pane(
        &mut self,
        gpu: &Gpu,
        id: PaneId,
        area: Rect,
        focused: bool,
        text_alpha: f32,
        back: &mut Vec<Instance>,
        front: &mut Vec<Instance>,
    ) {
        let Some(pane) = self.panes.get(&id) else { return };
        let term = pane.term.clone();
        let term = term.lock();
        let content = term.renderable_content();
        let m = &self.glyphs.metrics;
        let (cw, ch, baseline) = (m.cell_w, m.cell_h, m.baseline);
        let (ul_pos, ul_h, strike_pos) = (m.underline_pos, m.underline_thickness, m.strikeout_pos);
        let offset = content.display_offset as i32;
        let colors = content.colors;
        let selection = content.selection;
        let cursor = content.cursor;
        let cursor_line = cursor.point.line.0 + offset;
        let cursor_col = cursor.point.column.0;
        let block_cursor = focused && cursor.shape == CursorShape::Block;

        for cell in content.display_iter {
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let line = cell.point.line.0 + offset;
            let col = cell.point.column.0;
            let x = (area.x + col as f32 * cw).round();
            let y = (area.y + line as f32 * ch).round();
            let width = if flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };

            let mut fg = resolve(cell.fg, colors);
            let mut bg = resolve(cell.bg, colors);
            let mut bg_default = cell.bg == Color::Named(NamedColor::Background);
            if flags.contains(Flags::DIM) {
                fg = theme::dim(fg);
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                bg_default = false;
            }
            if selection.is_some_and(|s| s.contains(cell.point)) {
                fg = theme::SELECTION_FG;
                bg = theme::SELECTION_BG;
                bg_default = false;
            }
            let is_cursor = line == cursor_line && col == cursor_col;
            if is_cursor && block_cursor {
                fg = theme::CURSOR_TEXT;
                bg = theme::CURSOR;
                bg_default = false;
            }
            if !bg_default {
                back.push(Instance::rect(x, y, cw * width, ch, rgba(bg, 1.0)));
            }

            let c = cell.c;
            if c != ' ' && c != '\t' && !flags.contains(Flags::HIDDEN) {
                let style = match (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)) {
                    (true, true) => FontStyle::BoldItalic,
                    (true, false) => FontStyle::Bold,
                    (false, true) => FontStyle::Italic,
                    _ => FontStyle::Regular,
                };
                if let Some(glyph) = self.glyphs.get(&gpu.queue, &self.canvas.atlas, c, style) {
                    let gx = (x + glyph.left).round();
                    let gy = (y + baseline - glyph.top).round();
                    front.push(Instance::glyph(gx, gy, glyph.uv, rgba(fg, text_alpha), glyph.colored));
                }
            }
            if flags.intersects(Flags::ALL_UNDERLINES) {
                front.push(Instance::rect(x, y + ul_pos, cw * width, ul_h, rgba(fg, text_alpha)));
            }
            if flags.contains(Flags::STRIKEOUT) {
                front.push(Instance::rect(x, y + strike_pos, cw * width, ul_h, rgba(fg, text_alpha)));
            }
        }

        // The cursor, unless it's a focused block (drawn with the cell above).
        if cursor.shape != CursorShape::Hidden && cursor_line >= 0 && (cursor_line as usize) < term.screen_lines() && !block_cursor {
            let x = (area.x + cursor_col as f32 * cw).round();
            let y = (area.y + cursor_line as f32 * ch).round();
            let color = rgba(theme::CURSOR, 1.0);
            let thick = (self.scale() * 1.5).round().max(1.0);
            match cursor.shape {
                CursorShape::Beam => front.push(Instance::rect(x, y, thick, ch, color)),
                CursorShape::Underline => front.push(Instance::rect(x, y + ch - thick, cw, thick, color)),
                _ => push_frame(front, Rect::new(x, y, cw, ch), thick, color),
            }
        }
    }

    /// kitty's `tab_bar_style powerline` with `tab_powerline_style slanted`, at the bottom.
    fn draw_tab_bar(&mut self, gpu: &Gpu, back: &mut Vec<Instance>, front: &mut Vec<Instance>) {
        self.tab_hits.clear();
        let h = self.tab_bar_height();
        if h == 0.0 {
            return;
        }
        let size = self.window.inner_size();
        let (cw, baseline) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.baseline);
        let y = size.height as f32 - h;
        let left = self.sidebar_width();
        back.push(Instance::rect(left, y, size.width as f32 - left, h, rgba(theme::TAB_BAR_BG, config::BACKGROUND_OPACITY)));
        let Some(ws) = self.workspaces.get(self.active_ws) else { return };

        let mut x = left;
        for i in 0..ws.tabs.len() {
            let is_active = i == ws.active_tab;
            let (fg, bg) =
                if is_active { (theme::ACTIVE_TAB_FG, theme::ACTIVE_TAB_BG) } else { (theme::INACTIVE_TAB_FG, theme::INACTIVE_TAB_BG) };
            let tab = &ws.tabs[i];
            let pane = tab.active_pane().and_then(|id| self.panes.get(&id));
            let bell = !is_active && tab.panes.iter().any(|id| self.panes.get(id).is_some_and(|p| p.bell));
            let title = pane.map_or("purr", |p| p.title.as_str());
            let mut label: String = format!("{}{}: {}", if bell { "🔔 " } else { "" }, i + 1, title);
            if label.chars().count() > config::TAB_TITLE_MAX_CHARS {
                label = label.chars().take(config::TAB_TITLE_MAX_CHARS - 1).collect::<String>() + "…";
            }
            let text_w = (label.chars().count() as f32 + 2.0) * cw;
            let start = x;
            // Slanted left edge, body, slanted right edge.
            back.push(Instance::shape(TRIANGLE_LOWER_RIGHT, x, y, cw, h, rgba(bg, 1.0)));
            x += cw;
            back.push(Instance::rect(x, y, text_w, h, rgba(bg, 1.0)));
            let mut tx = x + cw;
            for c in label.chars() {
                let style = if is_active { FontStyle::Bold } else { FontStyle::Regular };
                if let Some(glyph) = self.glyphs.get(&gpu.queue, &self.canvas.atlas, c, style) {
                    front.push(Instance::glyph(
                        (tx + glyph.left).round(),
                        (y + baseline - glyph.top).round(),
                        glyph.uv,
                        rgba(fg, 1.0),
                        glyph.colored,
                    ));
                }
                tx += cw;
            }
            x += text_w;
            back.push(Instance::shape(TRIANGLE_UPPER_LEFT, x, y, cw, h, rgba(bg, 1.0)));
            x += cw;
            self.tab_hits.push((Rect::new(start, y, x - start, h), i));
            // Tabs overlap at their slants, like kitty's.
            x -= cw * 0.5;
        }
    }

    /// Draws one line of text a cell per character, clipped to `max_cols`. Returns the columns used.
    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        gpu: &Gpu,
        out: &mut Vec<Instance>,
        x: f32,
        y: f32,
        text: &str,
        color: Rgb,
        style: FontStyle,
        max_cols: usize,
    ) -> usize {
        let (cw, baseline) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.baseline);
        let text = clip(text, max_cols);
        let mut tx = x;
        let mut used = 0;
        for c in text.chars() {
            if c != ' '
                && let Some(g) = self.glyphs.get(&gpu.queue, &self.canvas.atlas, c, style)
            {
                out.push(Instance::glyph((tx + g.left).round(), (y + baseline - g.top).round(), g.uv, rgba(color, 1.0), g.colored));
            }
            tx += cw;
            used += 1;
        }
        used
    }

    /// Agent mode's two sidebar panels, framed like panes (accent-coloured only when focused): workspaces on top, sessions below.
    pub(super) fn sidebar_boxes(&self) -> [Rect; 2] {
        let s = self.scale();
        let m = config::WINDOW_MARGIN * s;
        // Same height as the panes' area, so the tops and bottoms line up with their frames,
        // and the same gap between the two panels as between two panes.
        let w = self.sidebar_width();
        let h = self.window.inner_size().height as f32 - self.tab_bar_height();
        let split = (h / 2.0).round();
        let top = Rect::new(m, m, w - 2.0 * m, split - 2.0 * m);
        let bottom = Rect::new(m, split + m, w - 2.0 * m, h - split - 2.0 * m);
        [top, bottom]
    }

    /// Draws one framed panel, its title as a header line inside the frame, and its rows.
    /// `rows` are (hit, text, dimmed right-hand text, its colour, is current). Returns nothing;
    /// hits go to `sidebar_hits`.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn draw_panel(
        &mut self,
        gpu: &Gpu,
        back: &mut Vec<Instance>,
        front: &mut Vec<Instance>,
        r: Rect,
        title: &str,
        panel: Panel,
        cursor: usize,
        rows: Vec<(SidebarHit, String, String, Rgb, bool)>,
    ) {
        let s = self.scale();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let bw = config::BORDER_WIDTH_PX;
        let pad = (config::WINDOW_PADDING * s).round();
        // Magenta only for the one place the keyboard is, like the panes' frames.
        let focused = self.panel == panel;
        let frame = rgba(if focused { theme::ACTIVE_BORDER } else { theme::INACTIVE_BORDER }, 1.0);

        back.push(Instance::frame(r.x, r.y, r.w, r.h, config::FRAME_RADIUS * s, bw, frame));

        let inset = bw + pad.max((cw * 0.75).round());
        let x = r.x + inset;
        let title_y = (r.y + bw + pad * 0.5).round();
        let (tc, ts) = if focused { (theme::ACTIVE_BORDER, FontStyle::Bold) } else { (theme::dim(theme::FOREGROUND), FontStyle::Bold) };
        self.draw_text(gpu, front, x, title_y, title, tc, ts, title.chars().count());
        // A hairline under the title, then the rows.
        back.push(Instance::rect(x, title_y + ch + (ch * 0.2).round(), r.w - 2.0 * inset, 1.0, rgba(theme::INACTIVE_BORDER, 0.6)));
        let y0 = title_y + ch + (ch * 0.45).round();
        let cols = ((r.w - 2.0 * inset) / cw).floor().max(4.0) as usize;
        let fit = (((r.y + r.h - bw - pad * 0.5 - y0) / ch).floor().max(1.0)) as usize;
        let first = if focused { cursor.saturating_sub(fit - 1) } else { 0 };
        for (n, (hit, text, right, right_color, current)) in rows.into_iter().enumerate().skip(first).take(fit) {
            let y = (y0 + (n - first) as f32 * ch).round();
            let selected = focused && n == cursor;
            let (fg, style) = if selected {
                back.push(Instance::rect(r.x + bw + 2.0, y, r.w - 2.0 * bw - 4.0, ch, rgba(theme::ACTIVE_TAB_BG, 1.0)));
                (theme::ACTIVE_TAB_FG, FontStyle::Bold)
            } else if current {
                (theme::ACTIVE_TAB_BG, FontStyle::Bold)
            } else {
                (theme::FOREGROUND, FontStyle::Regular)
            };
            let right_cols = right.chars().count();
            let room = if right_cols > 0 { cols.saturating_sub(right_cols + 1) } else { cols };
            self.draw_text(gpu, front, x, y, &text, fg, style, room);
            if right_cols > 0 {
                let rc = if selected { theme::ACTIVE_TAB_FG } else { right_color };
                self.draw_text(gpu, front, x + (cols - right_cols) as f32 * cw, y, &right, rc, FontStyle::Regular, right_cols);
            }
            self.sidebar_hits.push((Rect::new(r.x, y, r.w, ch), hit));
        }
    }

    /// Agent mode's left column, two lazygit-style panels: [1] the window's workspaces with the
    /// active one's tabs under it, and [2] the active workspace's sessions with their state.
    fn draw_sidebar(&mut self, gpu: &Gpu, back: &mut Vec<Instance>, front: &mut Vec<Instance>) {
        self.sidebar_hits.clear();
        if !self.agent_mode {
            return;
        }
        let [top, bottom] = self.sidebar_boxes();
        let dim = theme::dim(theme::FOREGROUND);
        let waiting_in = |panes: &[PaneId]| panes.iter().any(|id| self.panes.get(id).is_some_and(|p| p.agent.state == AgentState::Waiting));

        let mut rows = Vec::new();
        for hit in self.workspace_rows() {
            match hit {
                SidebarHit::Workspace(i) => {
                    let ws = &self.workspaces[i];
                    let waiting = ws.tabs.iter().any(|t| waiting_in(&t.panes));
                    let text = format!("{} {}{}", i + 1, ws.name, ws.branch.as_ref().map_or(String::new(), |b| format!(" ({b})")));
                    let (right, color) = if waiting { ("●".to_string(), config::AGENT_WAITING) } else { (String::new(), dim) };
                    rows.push((hit, text, right, color, i == self.active_ws));
                }
                SidebarHit::Tab(t) => {
                    let Some(ws) = self.ws() else { continue };
                    let tab = &ws.tabs[t];
                    let title = tab.active_pane().and_then(|id| self.panes.get(&id)).map_or("purr", |p| p.title.as_str());
                    let branch = if t + 1 == ws.tabs.len() { "└" } else { "├" };
                    let (right, color) =
                        if waiting_in(&tab.panes) { ("●".to_string(), config::AGENT_WAITING) } else { (String::new(), dim) };
                    rows.push((hit, format!(" {branch} {}: {title}", t + 1), right, color, t == ws.active_tab));
                }
                SidebarHit::Pane(_) => {}
            }
        }
        self.draw_panel(gpu, back, front, top, "[1] Workspaces", Panel::Workspaces, self.cursor[0], rows);

        let active_pane = self.active_pane_id();
        let mut rows = Vec::new();
        if let Some(ws) = self.ws() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for id in &tab.panes {
                    let Some(p) = self.panes.get(id) else { continue };
                    let label = p.agent.kind.map_or_else(|| p.title.clone(), |k| k.label.to_string());
                    let (word, color) = match p.agent.state {
                        AgentState::Shell => ("shell", dim),
                        AgentState::Working => ("working", config::AGENT_WORKING),
                        AgentState::Waiting => ("waiting", config::AGENT_WAITING),
                        AgentState::Done => ("done", config::AGENT_DONE),
                    };
                    rows.push((SidebarHit::Pane(*id), format!("{} {label}", t + 1), word.to_string(), color, Some(*id) == active_pane));
                }
            }
        }
        self.draw_panel(gpu, back, front, bottom, "[2] Sessions", Panel::Sessions, self.cursor[1], rows);
    }

    /// The command palette, on top of everything: a query line and the best matches under it.
    /// Panes show a waiting dot and their folder; commands show their shortcut on the right.
    fn draw_palette(&mut self, gpu: &Gpu, out: &mut Vec<Instance>) {
        let picks = self.palette_picks();
        let Some(st) = &self.palette else { return };
        let (query, selected, mode) = (st.p.query.clone(), st.p.selected, st.p.mode());
        // (marker, label, detail, keys)
        let rows: Vec<(&str, String, String, String)> = picks
            .into_iter()
            .map(|pick| match pick {
                Pick::Pane(i) => {
                    let e = &st.entries[i];
                    (if e.waiting { "●" } else { " " }, e.label.clone(), e.detail.clone(), String::new())
                }
                Pick::Command(i) => {
                    let c = if mode == Mode::Shortcuts { &st.shortcuts[i] } else { &st.commands[i] };
                    ("›", c.label.clone(), String::new(), c.keys.clone())
                }
            })
            .collect();
        let size = self.window.inner_size();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let cols = config::PALETTE_WIDTH_COLS.min(((size.width as f32 / cw) as usize).saturating_sub(2)).max(8);
        let inner = cols - 2;
        let (w, h) = (cols as f32 * cw, (config::PALETTE_ROWS as f32 + 2.5) * ch);
        let x = ((size.width as f32 - w) / 2.0).round();
        let y = (size.height as f32 * 0.15).round();
        out.push(Instance::rect(x, y, w, h, rgba(config::PALETTE_BG, 1.0)));
        push_frame(out, Rect::new(x, y, w, h), 1.0, rgba(config::PALETTE_BORDER, 1.0));

        let ty = y + ch * 0.5;
        let shown = clip(&query, inner.saturating_sub(1));
        let used = shown.chars().count();
        out.push(Instance::rect(x + cw + used as f32 * cw, ty, 2.0, ch, rgba(theme::CURSOR, 1.0)));
        out.push(Instance::rect(x + cw * 0.5, ty + ch * 1.25, w - cw, 1.0, rgba(config::PALETTE_BORDER, 0.8)));
        let first = selected.saturating_sub(config::PALETTE_ROWS - 1);
        let visible: Vec<_> = rows.into_iter().enumerate().skip(first).take(config::PALETTE_ROWS).collect();
        // Rectangles first, then text, so highlights never cover glyphs.
        for (n, (i, _)) in visible.iter().enumerate() {
            if *i == selected {
                out.push(Instance::rect(x + 1.0, y + ch * (2.0 + n as f32), w - 2.0, ch, rgba(config::PALETTE_SELECTED_BG, 1.0)));
            }
        }
        let dim = theme::dim(theme::FOREGROUND);
        if query.is_empty() {
            let hint = "Search sessions and commands    > commands    ? shortcuts";
            self.draw_text(gpu, out, x + cw * 1.5, ty, hint, dim, FontStyle::Regular, inner.saturating_sub(1));
        } else {
            self.draw_text(gpu, out, x + cw, ty, &shown, theme::FOREGROUND, FontStyle::Regular, inner);
        }
        for (n, (i, (marker, label, detail, keys))) in visible.into_iter().enumerate() {
            let ry = y + ch * (2.0 + n as f32);
            let sel = i == selected;
            let (fg, faint) = if sel { (config::PALETTE_SELECTED_FG, config::PALETTE_SELECTED_FG) } else { (theme::FOREGROUND, dim) };
            let marker_color = if marker == "●" { config::AGENT_WAITING } else { faint };
            self.draw_text(gpu, out, x + cw, ry, marker, marker_color, FontStyle::Bold, 1);
            let key_cols = keys.chars().count();
            let room = inner.saturating_sub(2 + if key_cols > 0 { key_cols + 2 } else { 0 });
            let used = self.draw_text(gpu, out, x + cw * 3.0, ry, &label, fg, if sel { FontStyle::Bold } else { FontStyle::Regular }, room);
            if key_cols > 0 {
                self.draw_text(gpu, out, x + cw * (1.0 + (inner - key_cols) as f32), ry, &keys, faint, FontStyle::Regular, key_cols);
            }
            let room = room.saturating_sub(used + 2);
            if !detail.is_empty() && room > 3 {
                self.draw_text(gpu, out, x + cw * (3.0 + (used + 2) as f32), ry, &detail, faint, FontStyle::Regular, room);
            }
        }
    }

    /// Detection and alerts, once per timer wake-up. Only called in agent mode.
    pub fn tick(&mut self, now: Instant, alerts: &mut Vec<Alert>) {
        if !self.agent_mode {
            return;
        }
        let mut changed = false;
        let active = self.active_pane_id();
        let seen_window = self.focused && crate::macos::app_is_active();
        let ids: Vec<PaneId> = self.panes.keys().copied().collect();
        if self.proc_cache.len() > 64 {
            self.proc_cache.clear();
        }
        for id in ids {
            let Some(pane) = self.panes.get_mut(&id) else { continue };
            if let Some((pid, is_shell)) = pane.foreground() {
                let fg = if is_shell {
                    Foreground::Shell
                } else {
                    let info = self.proc_cache.entry(pid).or_insert_with(|| pane::process_info(pid));
                    match info.as_ref().and_then(|(name, argv)| agents::identify(name, argv)) {
                        Some(kind) => Foreground::Agent(kind),
                        None => Foreground::Program,
                    }
                };
                changed |= pane.agent.on(Signal::Foreground(fg), now);
            }
            changed |= pane.agent.on(Signal::Tick, now);
            if pane.prefill.is_some()
                && pane.saw_output
                && now.duration_since(pane.agent.last_output) >= Duration::from_millis(300)
                && let Some(text) = pane.prefill.take()
            {
                pane.write(text.into_bytes());
            }
            if let Some(state) = pane.agent.take_alert(now)
                && !(Some(id) == active && seen_window)
            {
                let agent = pane.agent.kind.map_or("purr", |k| k.label);
                let workspace = self.workspaces.iter().find(|ws| ws.tabs.iter().any(|t| t.panes.contains(&id)));
                let source = match workspace {
                    Some(ws) if self.workspaces.len() > 1 => format!("{agent} · {}", ws.name),
                    _ => agent.to_string(),
                };
                alerts.push(Alert { pane: id, state, source, title: pane.title.clone() });
            }
        }
        if now.duration_since(self.last_branch) >= Duration::from_secs(5) {
            self.last_branch = now;
            for wi in 0..self.workspaces.len() {
                let ws = &self.workspaces[wi];
                let dir = ws
                    .tabs
                    .get(ws.active_tab)
                    .and_then(Tab::active_pane)
                    .and_then(|id| self.panes.get(&id))
                    .and_then(Pane::cwd)
                    .unwrap_or_else(|| ws.root.clone());
                let branch = agents::git_branch(&dir);
                if branch != ws.branch {
                    self.workspaces[wi].branch = branch;
                    changed = true;
                }
            }
        }
        if changed {
            self.window.request_redraw();
        }
    }

    pub fn bell(&mut self, id: PaneId) {
        let unseen = Some(id) != self.active_pane_id() || !self.focused;
        if let Some(pane) = self.panes.get_mut(&id) {
            if unseen {
                pane.bell = true;
            }
            pane.agent.on(Signal::Bell, Instant::now());
        }
        if !self.focused {
            self.window.request_user_attention(Some(UserAttentionType::Informational));
        }
        self.window.request_redraw();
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

fn push_frame(out: &mut Vec<Instance>, r: Rect, t: f32, color: [f32; 4]) {
    out.push(Instance::rect(r.x, r.y, r.w, t, color));
    out.push(Instance::rect(r.x, r.y + r.h - t, r.w, t, color));
    out.push(Instance::rect(r.x, r.y + t, t, r.h - 2.0 * t, color));
    out.push(Instance::rect(r.x + r.w - t, r.y + t, t, r.h - 2.0 * t, color));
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
