//! The command palette as the window shows and draws it: its rows, keys and choices.

use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use crate::agents::AgentState;
use crate::bindings::{Action, Panel};
use crate::config::{self, theme};
use crate::glyphs::FontStyle;
use crate::gpu::Instance;
use crate::layout::{Layout, Rect};
use crate::palette::{self, Ask, Command, Entry, Mode, Palette, PaletteAction, Pick};
use crate::pane::{Pane, PaneId};

use super::draw::{Painter, RowSpot, Text, push_frame};
use super::{AppRequest, Clipboard, OsWindow, PaletteState, Spawner, Workspace, clip, rgba};

impl OsWindow {
    /// One entry per pane in every workspace of this window, hidden ones included.
    pub fn palette_entries(&self) -> Vec<Entry> {
        let panes =
            self.workspaces.iter().flat_map(|ws| ws.tabs.iter().flat_map(move |tab| tab.panes.iter().map(move |id| (ws, *id, false))));
        let hidden = self.workspaces.iter().flat_map(|ws| ws.hidden.iter().map(move |h| (ws, h.pane, true)));
        panes.chain(hidden).filter_map(|(ws, id, hidden)| Some(palette_entry(ws, id, self.panes.get(&id)?, hidden))).collect()
    }

    /// Opens the palette with the app's `commands`; the window adds its own.
    pub fn open_palette(&mut self, entries: Vec<Entry>, app: Vec<Command>) {
        let mut commands = self.window_commands();
        // Going somewhere first, then the app's commands, then the rest of the window's.
        let split = commands.iter().position(|c| !c.label.starts_with("Go to")).unwrap_or(commands.len());
        let rest = commands.split_off(split);
        commands.extend(app);
        commands.extend(rest);
        let shortcuts = palette::shortcuts();
        self.palette = Some(PaletteState { p: Palette::default(), entries, commands, shortcuts });
        self.window.request_redraw();
    }

    /// "Remove worktree", when the active workspace owns one.
    fn remove_worktree_command(&self) -> Option<Command> {
        let owns = self.agent_mode && self.active_worktree().is_some();
        owns.then(|| Command::new("Remove worktree", PaletteAction::RemoveWorktree))
    }

    /// Moving, detaching, hiding and showing sessions.
    fn session_commands(&self) -> Vec<Command> {
        let w = PaletteAction::Window;
        let mut out = Vec::new();
        let has_pane = self.active_pane().is_some();
        if self.agent_mode && has_pane {
            out.push(Command::new("Move session to workspace…", w(Action::MoveSession)));
            out.push(Command::new("Detach session to Stray", w(Action::DetachSession)));
        }
        if has_pane {
            out.push(Command::new("Hide session", w(Action::HideSession)));
        }
        if !self.hidden_panes().is_empty() {
            out.push(Command::new("Show hidden session…", w(Action::ShowHidden)));
        }
        out
    }

    /// What this window can do from the palette, each with its shortcut.
    fn window_commands(&self) -> Vec<Command> {
        use Action::*;
        let w = PaletteAction::Window;
        let mut out = Vec::new();
        if self.agent_mode {
            for (i, ws) in self.workspaces.iter().enumerate().filter(|(i, _)| *i != self.active_ws) {
                out.push(Command::new(format!("Go to workspace {}: {}", i + 1, ws.name), w(FocusWorkspace(i))));
            }
        }
        if let Some(ws) = self.ws() {
            for (i, tab) in ws.tabs.iter().enumerate().filter(|(i, _)| *i != ws.active_tab) {
                let title = self.tab_title(tab);
                out.push(Command::new(format!("Go to tab {}: {title}", i + 1), w(FocusTab(i))));
            }
        }
        out.extend(self.remove_worktree_command());
        out.extend(self.session_commands());
        if self.active_pane().is_some_and(|p| p.agent.session_id.is_some()) {
            out.push(Command::new("Copy the agent's session id", w(CopySessionId)));
        }
        if self.agent_mode {
            out.push(Command::new("Focus the workspaces panel", w(FocusPanel(Panel::Workspaces))));
            out.push(Command::new("Focus the sessions panel", w(FocusPanel(Panel::Sessions))));
        }
        if self.active_pane().is_some_and(|p| p.agent.base.is_some()) {
            out.push(Command::new("Review the session's changes", w(ReviewChanges)));
        }
        for (label, action) in [
            ("Git", GitView),
            ("Search the scrollback", Search),
            ("Previous prompt", PrevPrompt),
            ("Next prompt", NextPrompt),
            ("Select the last command's output", SelectOutput),
            ("New tab", NewTab),
            ("Close tab", CloseTab),
            ("New split", NewWindow),
            ("Close split", CloseWindow),
            ("Zoom split / restore layout", ToggleZoom),
            ("Broadcast input to tab / stop", ToggleBroadcast),
            ("Next layout", NextLayout),
            ("Layout: horizontal", GotoLayout(Layout::Horizontal)),
            ("Layout: fat", GotoLayout(Layout::Fat)),
            ("Layout: grid", GotoLayout(Layout::Grid)),
            ("Layout: stack", GotoLayout(Layout::Stack)),
            ("New OS window", NewOsWindow),
            ("Toggle fullscreen", ToggleFullscreen),
            ("Clear the screen and scrollback", ClearToCursor),
            ("Reset the terminal (stuck mouse or keys)", ResetTerminal),
            ("Copy the scrollback", CopyScrollback),
            ("Bigger font", FontBigger),
            ("Smaller font", FontSmaller),
            ("Reset font size", FontReset),
        ] {
            out.push(Command::new(label, w(action)));
        }
        out
    }

    /// The rows the palette shows, best first.
    pub(super) fn palette_picks(&self) -> Vec<Pick> {
        let Some(st) = &self.palette else { return Vec::new() };
        let q = st.p.needle();
        match st.p.mode() {
            Mode::All => palette::rank_all(&st.entries, &st.commands, q),
            Mode::Commands => palette::rank_commands(&st.commands, q).into_iter().map(Pick::Command).collect(),
            Mode::Shortcuts => palette::rank_commands(&st.shortcuts, q).into_iter().map(Pick::Command).collect(),
            Mode::Input => Vec::new(),
            Mode::Confirm => (0..st.commands.len()).map(Pick::Command).collect(),
        }
    }

    pub(super) fn palette_key(&mut self, event: &KeyEvent) -> Option<AppRequest> {
        let mods = self.modifiers;
        let len = self.palette_picks().len();
        let st = self.palette.as_mut()?;
        // A question's choices are picked, not searched for.
        let typing = st.p.mode() != Mode::Confirm;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.palette = None,
            Key::Named(NamedKey::Enter) => return self.palette_choose(),
            Key::Named(NamedKey::ArrowUp) => st.p.move_selection(-1, len),
            Key::Named(NamedKey::ArrowDown) => st.p.move_selection(1, len),
            Key::Named(NamedKey::Backspace) if typing => st.p.backspace(),
            _ => {
                if mods.super_key() || mods.control_key() {
                    return None;
                }
                if let Some(text) = event.text.as_ref().filter(|t| typing && !t.chars().any(char::is_control)) {
                    st.p.insert(text);
                }
            }
        }
        self.window.request_redraw();
        None
    }

    fn palette_choose(&mut self) -> Option<AppRequest> {
        let picks = self.palette_picks();
        let st = self.palette.as_mut()?;
        self.window.request_redraw();
        if st.p.mode() == Mode::Input {
            let branch = st.p.query.trim().to_string();
            if branch.is_empty() {
                return None;
            }
            self.palette = None;
            return Some(AppRequest::Palette(PaletteAction::AgentWorkspace(branch)));
        }
        let pick = *picks.get(st.p.selected)?;
        let action = match (st.p.mode(), pick) {
            (_, Pick::Pane(i)) => {
                let pane = st.entries[i].pane;
                self.palette = None;
                return Some(AppRequest::Jump(pane));
            }
            (Mode::Shortcuts, Pick::Command(i)) => st.shortcuts[i].action.clone(),
            (_, Pick::Command(i)) => st.commands[i].action.clone(),
        };
        if action == PaletteAction::ShowShortcuts {
            st.p = Palette { query: "?".to_string(), ..Palette::default() };
            return None;
        }
        self.palette = None;
        (action != PaletteAction::Dismiss).then_some(AppRequest::Palette(action))
    }

    /// Types `query` into the open palette, e.g. `?` for the shortcut list.
    pub fn set_palette_query(&mut self, query: &str) {
        if let Some(st) = self.palette.as_mut() {
            st.p = Palette { query: query.to_string(), ..Palette::default() };
            self.window.request_redraw();
        }
    }

    /// Runs a shortcut's action for the palette, as if its keys were pressed.
    pub fn run_action(&mut self, action: Action, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        self.perform(action, spawner, clipboard)
    }
}

fn palette_entry(ws: &Workspace, id: PaneId, pane: &Pane, hidden: bool) -> Entry {
    let agent = pane.agent.kind.map_or("", |k| k.label);
    let cwd = pane.cwd().map(|p| p.display().to_string()).unwrap_or_default();
    let branch = ws.branch.clone().unwrap_or_default();
    let what = if agent.is_empty() { pane.title.as_str() } else { agent };
    Entry {
        pane: id,
        label: format!("{} · {}{}", ws.name, what, if hidden { " (hidden)" } else { "" }),
        detail: if branch.is_empty() { cwd.clone() } else { format!("{branch}  {cwd}") },
        haystack: format!("{} {} {} {} {} {}", ws.name, branch, agent, pane.title, cwd, if hidden { "hidden" } else { "" }),
        waiting: pane.agent.state == AgentState::Waiting,
        last_active: pane.agent.last_active,
        since: pane.agent.since,
    }
}

/// One line of the palette: a marker (a waiting dot for panes), the label, a dimmed detail, and shortcut keys.
struct PaletteRow {
    marker: &'static str,
    label: String,
    detail: String,
    keys: String,
}

/// The palette's box and the cells its text is laid out in.
struct PaletteBox {
    area: Rect,
    /// Columns inside the border.
    inner: usize,
    mode: Mode,
}

impl OsWindow {
    /// The command palette, on top of everything: a query line and the best matches under it.
    /// Panes show a waiting dot and their folder; commands show their shortcut on the right.
    pub(super) fn draw_palette(&mut self, p: &mut Painter) {
        let Some((query, selected, rows)) = self.palette_rows() else { return };
        let mode = self.palette.as_ref().map_or(Mode::All, |st| st.p.mode());
        let size = self.window.inner_size();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let cols = config::PALETTE_WIDTH_COLS.min(((size.width as f32 / cw) as usize).saturating_sub(2)).max(8);
        let (w, h) = (cols as f32 * cw, (config::PALETTE_ROWS as f32 + 2.5) * ch);
        let area = Rect::new(((size.width as f32 - w) / 2.0).round(), (size.height as f32 * 0.15).round(), w, h);
        let b = PaletteBox { area, inner: cols - 2, mode };
        p.back.push(Instance::rect(area, rgba(config::PALETTE_BG, 1.0)));
        push_frame(&mut p.back, area, 1.0, rgba(config::PALETTE_BORDER, 1.0));
        self.draw_query(p, &b, &query);
        if mode == Mode::Input {
            let hint = "Branch for a new agent workspace in a git worktree · enter creates · esc cancels";
            let text = Text {
                at: [area.x + cw * 1.5, area.y + ch * 2.0],
                text: hint,
                color: theme::dim(theme::FOREGROUND),
                style: FontStyle::Regular,
                max_cols: b.inner.saturating_sub(1),
            };
            self.draw_text(p, &text);
        }

        let first = selected.saturating_sub(config::PALETTE_ROWS - 1);
        for (n, (i, row)) in rows.into_iter().enumerate().skip(first).take(config::PALETTE_ROWS).enumerate() {
            let y = area.y + ch * (2.0 + n as f32);
            if i == selected {
                let bar = Rect::new(area.x + 1.0, y, w - 2.0, ch);
                p.back.push(Instance::rect(bar, rgba(config::PALETTE_SELECTED_BG, 1.0)));
            }
            self.draw_palette_row(p, &row, &RowSpot { at: [area.x, y], cols: b.inner, selected: i == selected });
        }
    }

    /// The query, its query line's cursor and the rule under it, or a hint while the query is empty.
    fn draw_query(&mut self, p: &mut Painter, b: &PaletteBox, query: &str) {
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let (x, y) = (b.area.x, b.area.y + ch * 0.5);
        let used = clip(query, b.inner.saturating_sub(1)).chars().count();
        let asking = b.mode == Mode::Confirm;
        if !asking {
            p.back.push(Instance::rect(Rect::new(x + cw + used as f32 * cw, y, 2.0, ch), rgba(theme::CURSOR, 1.0)));
        }
        p.back.push(Instance::rect(Rect::new(x + cw * 0.5, y + ch * 1.25, b.area.w - cw, 1.0), rgba(config::PALETTE_BORDER, 0.8)));
        let text = if asking {
            Text {
                at: [x + cw, y],
                text: query,
                color: theme::dim(theme::FOREGROUND),
                style: FontStyle::Regular,
                max_cols: b.inner.saturating_sub(1),
            }
        } else if query.is_empty() {
            let hint = "Search sessions and commands    > commands    ? shortcuts";
            Text {
                at: [x + cw * 1.5, y],
                text: hint,
                color: theme::dim(theme::FOREGROUND),
                style: FontStyle::Regular,
                max_cols: b.inner.saturating_sub(1),
            }
        } else {
            Text { at: [x + cw, y], text: query, color: theme::FOREGROUND, style: FontStyle::Regular, max_cols: b.inner.saturating_sub(1) }
        };
        self.draw_text(p, &text);
    }

    fn draw_palette_row(&mut self, p: &mut Painter, row: &PaletteRow, spot: &RowSpot) {
        let cw = self.glyphs.metrics.cell_w;
        let RowSpot { at: [x, y], cols: inner, selected } = *spot;
        let (fg, faint) = if selected {
            (config::PALETTE_SELECTED_FG, config::PALETTE_SELECTED_FG)
        } else {
            (theme::FOREGROUND, theme::dim(theme::FOREGROUND))
        };
        let marker_color = if row.marker == "●" { config::AGENT_WAITING } else { faint };
        self.draw_text(p, &Text { at: [x + cw, y], text: row.marker, color: marker_color, style: FontStyle::Bold, max_cols: 1 });
        let key_cols = row.keys.chars().count();
        let room = inner.saturating_sub(2 + if key_cols > 0 { key_cols + 2 } else { 0 });
        let style = if selected { FontStyle::Bold } else { FontStyle::Regular };
        let used = self.draw_text(p, &Text { at: [x + cw * 3.0, y], text: &row.label, color: fg, style, max_cols: room });
        if key_cols > 0 {
            let at = [x + cw * (1.0 + (inner - key_cols) as f32), y];
            self.draw_text(p, &Text { at, text: &row.keys, color: faint, style: FontStyle::Regular, max_cols: key_cols });
        }
        let room = room.saturating_sub(used + 2);
        if !row.detail.is_empty() && room > 3 {
            let at = [x + cw * (3.0 + (used + 2) as f32), y];
            self.draw_text(p, &Text { at, text: &row.detail, color: faint, style: FontStyle::Regular, max_cols: room });
        }
    }

    /// The query, the selected row and every matching row, or `None` when the palette is closed.
    fn palette_rows(&self) -> Option<(String, usize, Vec<PaletteRow>)> {
        let picks = self.palette_picks();
        let st = self.palette.as_ref()?;
        let mode = st.p.mode();
        let rows = picks.into_iter().map(|pick| match pick {
            Pick::Pane(i) => {
                let e = &st.entries[i];
                let marker = if e.waiting { "●" } else { " " };
                PaletteRow { marker, label: e.label.clone(), detail: e.detail.clone(), keys: String::new() }
            }
            Pick::Command(i) => {
                let c = if mode == Mode::Shortcuts { &st.shortcuts[i] } else { &st.commands[i] };
                PaletteRow { marker: "›", label: c.label.clone(), detail: String::new(), keys: c.keys.clone() }
            }
        });
        // A question shows its message on the query line.
        let query = match &st.p.ask {
            Some(Ask::Confirm(message)) => message.clone(),
            _ => st.p.query.clone(),
        };
        Some((query, st.p.selected, rows.collect()))
    }
}
