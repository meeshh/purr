//! The git view's tab: opening it on cmd+g (and going back), feeding it keys, and drawing its frame of cells
//! with purr's own text, bars and hairlines.

use std::path::{Path, PathBuf};

use winit::event::KeyEvent;
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

use crate::bindings::{KeyId, Panel};
use crate::config::{self, theme};
use crate::gitview::frame::{Layer, Rule};
use crate::gitview::{self, GitView, Outcome};
use crate::glyphs::FontStyle;
use crate::gpu::Instance;
use crate::layout::{Layout, Rect};
use crate::pane::{PaneId, Program, UserEvent};

use super::draw::{Painter, Text};
use super::{OsWindow, Spawner, Tab, rgba};

/// What a git view's worker calls to wake the window's event loop.
fn git_wake(spawner: &Spawner) -> gitview::Wake {
    let proxy = spawner.proxy.clone();
    Box::new(move || {
        let _ = proxy.send_event(UserEvent::GitWake);
    })
}

impl OsWindow {
    /// cmd+g. In the git tab it goes back to the pane you came from; anywhere else it goes to the workspace's
    /// git tab, opening one for this folder's repository if there is none, and gives it the keyboard.
    pub(super) fn toggle_git(&mut self, spawner: &Spawner) {
        let leaving = self.in_git_tab();
        self.switch_git(spawner);
        if !leaving {
            self.focus_panel(Panel::Terminal);
        }
    }

    fn switch_git(&mut self, spawner: &Spawner) {
        let git_tab = self.ws().and_then(|ws| ws.tabs.iter().position(|t| t.git.is_some()));
        let here = self.active_pane_id();
        let cwd = self.active_cwd().or_else(|| self.ws().map(|w| w.root.clone()));
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return };
        if git_tab.is_some() && git_tab == Some(ws.active_tab) {
            let from = ws.return_to.take().and_then(|id| ws.tabs.iter().position(|t| t.panes.contains(&id)));
            let back = from.unwrap_or_else(|| ws.active_tab.saturating_sub(1));
            self.focus_tab(back);
            return;
        }
        ws.return_to = here;
        let i = self.ensure_git_tab(cwd.unwrap_or_else(|| PathBuf::from("/")), spawner);
        self.focus_tab(i);
    }

    /// The index of the workspace's git tab, inserting one after the active tab, for `dir`'s repository, when
    /// there is none.
    pub(super) fn ensure_git_tab(&mut self, dir: PathBuf, spawner: &Spawner) -> usize {
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return 0 };
        if let Some(i) = ws.tabs.iter().position(|t| t.git.is_some()) {
            return i;
        }
        let at = (ws.active_tab + 1).min(ws.tabs.len());
        let view = GitView::open(&dir, git_wake(spawner));
        ws.tabs.insert(
            at,
            Tab { panes: Vec::new(), active: 0, layout: Layout::Stack, git: Some(Box::new(view)), zoomed_from: None, broadcast: None },
        );
        at
    }

    /// "Review changes" on a session: the git view, filtered to what changed since the session started, with
    /// the keyboard back on the terminal and cmd+g leading back to the session's pane. Without a recorded
    /// start it is the plain git view.
    pub fn review_changes(&mut self, pane: PaneId, spawner: &Spawner) {
        let Some(p) = self.panes.get(&pane) else { return };
        let (base, cwd) = (p.agent.base.clone(), p.cwd());
        self.jump_to(pane);
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return };
        ws.return_to = Some(pane);
        let dir = cwd.unwrap_or_else(|| ws.root.clone());
        let i = self.ensure_git_tab(dir.clone(), spawner);
        self.reopen_for(i, &dir, spawner);
        self.focus_tab(i);
        if let Some(view) = self.git_view() {
            view.set_base(base);
        }
        self.focus_panel(Panel::Terminal);
    }

    /// Points the git tab `i` at the repository `dir` is in, when it shows another one.
    fn reopen_for(&mut self, i: usize, dir: &Path, spawner: &Spawner) {
        let want = crate::git::Repo::discover(dir).map(|r| r.root);
        let Some(tab) = self.workspaces.get_mut(self.active_ws).and_then(|w| w.tabs.get_mut(i)) else { return };
        if tab.git.as_ref().is_some_and(|v| v.root() != want.as_deref()) {
            tab.git = Some(Box::new(GitView::open(dir, git_wake(spawner))));
        }
    }

    /// cmd+shift+d in the git tab: closes it and goes back to the pane you came from.
    pub(super) fn close_git_tab(&mut self) {
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return };
        let gone = ws.active_tab;
        let from = ws.return_to.take().and_then(|id| ws.tabs.iter().position(|t| t.panes.contains(&id)));
        self.close_tab();
        if let Some(i) = from {
            self.focus_tab(if i > gone { i - 1 } else { i });
        }
    }

    pub(super) fn git_view(&mut self) -> Option<&mut GitView> {
        self.tab_mut().and_then(|t| t.git.as_deref_mut())
    }

    pub(super) fn in_git_tab(&self) -> bool {
        self.tab().is_some_and(|t| t.git.is_some())
    }

    /// Takes in what every git view's worker sent; true if this window needs drawing.
    pub fn poll_git(&mut self) -> bool {
        let mut changed = false;
        for ws in &mut self.workspaces {
            for tab in &mut ws.tabs {
                if let Some(v) = tab.git.as_deref_mut() {
                    changed |= v.poll();
                }
            }
        }
        changed
    }

    /// Only the git view on screen, in a focused window, keeps polling git.
    pub(super) fn sync_git_visibility(&mut self) {
        let focused = self.focused;
        for (wi, ws) in self.workspaces.iter_mut().enumerate() {
            let active = ws.active_tab;
            for (ti, tab) in ws.tabs.iter_mut().enumerate() {
                if let Some(v) = tab.git.as_deref_mut() {
                    v.set_visible(focused && wi == self.active_ws && ti == active);
                }
            }
        }
    }

    /// A key for the git tab. Returns false when it isn't the git tab's to take.
    pub(super) fn git_key(&mut self, event: &KeyEvent, id: &KeyId, spawner: &mut Spawner) -> bool {
        let Some(key) = translate(event, id, self.modifiers) else { return self.in_git_tab() };
        let Some(view) = self.git_view() else { return false };
        let outcome = view.key(key);
        let root = view.root().map(std::path::Path::to_path_buf);
        match outcome {
            Outcome::Nothing => {}
            Outcome::Close => self.toggle_git(spawner),
            Outcome::CommitInEditor => self.new_program_tab(spawner, root, Program::GitCommit),
        }
        self.window.request_redraw();
        true
    }

    /// The git view's cell under the mouse, as (row, col) in its frame.
    pub(super) fn git_cell(&self) -> Option<(usize, usize)> {
        let text = self.git_text?;
        let (x, y) = (self.mouse.pos.x as f32, self.mouse.pos.y as f32);
        if x < text.x || y < text.y {
            return None;
        }
        let m = &self.glyphs.metrics;
        Some((((y - text.y) / m.cell_h) as usize, ((x - text.x) / m.cell_w) as usize))
    }

    /// A left press in the git tab. It takes the keyboard back from a sidebar panel, like a click in a pane.
    pub(super) fn git_click(&mut self) {
        self.focus_panel(Panel::Terminal);
        if let Some((row, col)) = self.git_cell()
            && let Some(view) = self.git_view()
        {
            view.click(row, col);
            self.window.request_redraw();
        }
    }

    /// The wheel over the git tab; positive `lines` scroll up.
    pub(super) fn git_wheel(&mut self, lines: i32) {
        if lines == 0 {
            return;
        }
        if let Some((row, col)) = self.git_cell()
            && let Some(view) = self.git_view()
        {
            view.wheel(row, col, lines as isize);
            self.window.request_redraw();
        }
    }

    /// The git tab's frame, drawn where the panes would be.
    pub(super) fn draw_git(&mut self, p: &mut Painter) {
        if !self.in_git_tab() {
            return;
        }
        let size = self.window.inner_size();
        let s = self.scale();
        let left = self.sidebar_width();
        let area = Rect::new(left, 0.0, size.width as f32 - left, size.height as f32 - self.tab_bar_height());
        let border = area.inset(config::WINDOW_MARGIN * s);
        let bw = if self.agent_mode { config::BORDER_WIDTH_PX } else { 0.0 };
        if self.agent_mode {
            let color = if self.panel == Panel::Terminal { theme::active_border(self.active_ws) } else { theme::INACTIVE_BORDER };
            p.back.push(Instance::frame(border, config::FRAME_RADIUS * s, bw, rgba(color, 1.0)));
        }
        let text = border.inset(bw + config::WINDOW_PADDING * s);
        self.git_text = Some(text);
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let (cols, rows) = ((text.w / cw).floor().max(0.0) as usize, (text.h / ch).floor().max(0.0) as usize);
        let Some(frame) = self.git_view().map(|v| v.frame(cols, rows)) else { return };
        for layer in &frame.layers {
            self.draw_layer(p, layer, [text.x, text.y]);
            p.raise();
        }
    }

    fn draw_layer(&mut self, p: &mut Painter, layer: &Layer, origin: [f32; 2]) {
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let s = self.scale();
        let cell = |row: usize, col: usize| [origin[0] + col as f32 * cw, origin[1] + row as f32 * ch];
        for b in &layer.boxes {
            let [x, y] = cell(b.row, b.col);
            let r = Rect::new(x, y, b.cols as f32 * cw, b.rows as f32 * ch);
            p.back.push(Instance::rect(r, rgba(config::PALETTE_BG, 1.0)));
            p.back.push(Instance::frame(r, config::FRAME_RADIUS * s, config::BORDER_WIDTH_PX * 0.5, rgba(b.border, 1.0)));
        }
        for f in &layer.fills {
            let [x, y] = cell(f.row, f.col);
            p.back.push(Instance::rect(Rect::new(x, y, f.cols as f32 * cw, f.rows as f32 * ch), rgba(f.color, 1.0)));
        }
        let hair = s.round().max(1.0);
        for rule in &layer.rules {
            let r = match *rule {
                Rule::Across { row, col, len } => {
                    let [x, y] = cell(row, col);
                    Rect::new(x, (y + ch * 0.5).round(), len as f32 * cw, hair)
                }
                Rule::Down { col, row, len } => {
                    let [x, y] = cell(row, col);
                    Rect::new((x + cw * 0.5).round(), y, hair, len as f32 * ch)
                }
            };
            p.back.push(Instance::rect(r, rgba(theme::INACTIVE_BORDER, 0.6)));
        }
        for span in &layer.spans {
            let style = if span.bold { FontStyle::Bold } else { FontStyle::Regular };
            let max_cols = span.text.chars().count();
            self.draw_text(p, &Text { at: cell(span.row, span.col), text: &span.text, color: span.fg, style, max_cols });
        }
    }
}

/// A winit key press as the git view's key: ctrl+letter, a named key, or the typed character.
fn translate(event: &KeyEvent, id: &KeyId, mods: ModifiersState) -> Option<gitview::Key> {
    use gitview::Key;
    if mods.super_key() || crate::bindings::primary_held(mods) {
        return None;
    }
    if mods.control_key() {
        return id.ch.map(Key::Ctrl);
    }
    if let WinitKey::Named(named) = &event.logical_key {
        let key = match named {
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Esc,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Tab if mods.shift_key() => Key::BackTab,
            NamedKey::Tab => Key::Tab,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::Space => Key::Char(' '),
            _ => return None,
        };
        return Some(key);
    }
    event.text.as_ref().and_then(|t| t.chars().next()).filter(|c| !c.is_control()).map(Key::Char)
}
