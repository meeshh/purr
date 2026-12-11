//! The command palette as the window shows it: its rows, keys and choices.

use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use crate::agents::AgentState;
use crate::bindings::{Action, Panel};
use crate::layout::Layout;
use crate::palette::{self, Command, Entry, Mode, Palette, PaletteAction, Pick};

use super::{AppRequest, Clipboard, OsWindow, PaletteState, Spawner};

impl OsWindow {
    /// One entry per pane in every workspace of this window.
    pub fn palette_entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for ws in &self.workspaces {
            for tab in &ws.tabs {
                for id in &tab.panes {
                    let Some(pane) = self.panes.get(id) else { continue };
                    let agent = pane.agent.kind.map_or("", |k| k.label);
                    let cwd = pane.cwd().map(|p| p.display().to_string()).unwrap_or_default();
                    let branch = ws.branch.clone().unwrap_or_default();
                    let what = if agent.is_empty() { pane.title.as_str() } else { agent };
                    out.push(Entry {
                        pane: *id,
                        label: format!("{} · {}", ws.name, what),
                        detail: if branch.is_empty() { cwd.clone() } else { format!("{branch}  {cwd}") },
                        haystack: format!("{} {} {} {} {}", ws.name, branch, agent, pane.title, cwd),
                        waiting: pane.agent.state == AgentState::Waiting,
                        last_active: pane.agent.last_active,
                    });
                }
            }
        }
        out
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
                let title = tab.active_pane().and_then(|id| self.panes.get(&id)).map_or("purr", |p| p.title.as_str());
                out.push(Command::new(format!("Go to tab {}: {title}", i + 1), w(FocusTab(i))));
            }
        }
        if self.agent_mode {
            out.push(Command::new("Focus the workspaces panel", w(FocusPanel(Panel::Workspaces))));
            out.push(Command::new("Focus the sessions panel", w(FocusPanel(Panel::Sessions))));
        }
        for (label, action) in [
            ("New tab", NewTab),
            ("Close tab", CloseTab),
            ("New split", NewWindow),
            ("Close split", CloseWindow),
            ("Next layout", NextLayout),
            ("Layout: horizontal", GotoLayout(Layout::Horizontal)),
            ("Layout: fat", GotoLayout(Layout::Fat)),
            ("Layout: grid", GotoLayout(Layout::Grid)),
            ("Layout: stack", GotoLayout(Layout::Stack)),
            ("New OS window", NewOsWindow),
            ("Toggle fullscreen", ToggleFullscreen),
            ("Clear the screen and scrollback", ClearToCursor),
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
        }
    }

    pub(super) fn palette_key(&mut self, event: &KeyEvent) -> Option<AppRequest> {
        let mods = self.modifiers;
        let len = self.palette_picks().len();
        let st = self.palette.as_mut()?;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.palette = None,
            Key::Named(NamedKey::Enter) => return self.palette_choose(),
            Key::Named(NamedKey::ArrowUp) => st.p.move_selection(-1, len),
            Key::Named(NamedKey::ArrowDown) => st.p.move_selection(1, len),
            Key::Named(NamedKey::Backspace) => st.p.backspace(),
            _ => {
                if mods.super_key() || mods.control_key() {
                    return None;
                }
                if let Some(text) = event.text.as_ref().filter(|t| !t.chars().any(char::is_control)) {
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
        let pick = *picks.get(st.p.selected)?;
        self.window.request_redraw();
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
            st.p = Palette { query: "?".to_string(), selected: 0 };
            return None;
        }
        self.palette = None;
        Some(AppRequest::Palette(action))
    }

    /// Types `query` into the open palette, e.g. `?` for the shortcut list.
    pub fn set_palette_query(&mut self, query: &str) {
        if let Some(st) = self.palette.as_mut() {
            st.p = Palette { query: query.to_string(), selected: 0 };
            self.window.request_redraw();
        }
    }

    /// Runs a shortcut's action for the palette, as if its keys were pressed.
    pub fn run_action(&mut self, action: Action, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        self.perform(action, spawner, clipboard)
    }
}
