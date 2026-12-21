//! Agent mode's sidebar panels: workspaces and sessions, driven by keyboard and mouse.

use winit::keyboard::NamedKey;

use crate::agents::AgentState;
use crate::bindings::{Action, KeyId, Panel};
use crate::palette::PaletteAction;
use crate::pane::PaneId;

use super::{AppRequest, Clipboard, OsWindow, Spawner};

/// A row of the sidebar: a workspace, one of the active workspace's tabs, or a pane (session). `Review` is the
/// right-hand part of a session's row, which opens the git view on what the session changed.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum SidebarHit {
    Workspace(usize),
    Tab(usize),
    Pane(PaneId),
    Review(PaneId),
}

impl OsWindow {
    /// The workspaces panel's rows: every workspace, with the active one's tabs under it.
    pub(super) fn workspace_rows(&self) -> Vec<SidebarHit> {
        let mut out = Vec::new();
        for (i, ws) in self.workspaces.iter().enumerate() {
            out.push(SidebarHit::Workspace(i));
            if i == self.active_ws {
                out.extend((0..ws.tabs.len()).map(SidebarHit::Tab));
            }
        }
        out
    }

    /// The sessions panel's rows: every pane of the active workspace, and the running agents of
    /// every other one, in workspace order, then the hidden ones.
    fn session_rows(&self) -> Vec<SidebarHit> {
        let hidden = self.listed_hidden().into_iter().map(|(_, id)| id);
        self.session_panes().into_iter().map(|(_, _, id)| id).chain(hidden).map(SidebarHit::Pane).collect()
    }

    /// The panes the sessions panel lists, with the index of their workspace and tab.
    pub(super) fn session_panes(&self) -> Vec<(usize, usize, PaneId)> {
        let running = |id: &PaneId| self.panes.get(id).is_some_and(|p| p.agent.state != AgentState::Shell);
        self.workspaces
            .iter()
            .enumerate()
            .flat_map(|(wi, ws)| ws.tabs.iter().enumerate().flat_map(move |(ti, tab)| tab.panes.iter().map(move |&id| (wi, ti, id))))
            .filter(|(wi, _, id)| *wi == self.active_ws || running(id))
            .collect()
    }

    /// Where the highlight starts in a panel: on what is showing now.
    fn current_row(&self, panel: Panel) -> usize {
        let (rows, want) = match panel {
            Panel::Workspaces => (self.workspace_rows(), SidebarHit::Tab(self.active_tab())),
            Panel::Sessions => (self.session_rows(), self.active_pane_id().map_or(SidebarHit::Tab(usize::MAX), SidebarHit::Pane)),
            Panel::Terminal => return 0,
        };
        rows.iter().position(|r| *r == want).unwrap_or(0)
    }

    pub(super) fn focus_panel(&mut self, panel: Panel) {
        let panel = if self.agent_mode { panel } else { Panel::Terminal };
        if panel == self.panel {
            return;
        }
        match panel {
            Panel::Workspaces => self.cursor[0] = self.current_row(panel),
            Panel::Sessions => self.cursor[1] = self.current_row(panel),
            Panel::Terminal => {}
        }
        // Programs see focus leave while the keyboard is in the sidebar.
        self.send_focus(panel == Panel::Terminal);
        self.panel = panel;
        self.window.request_redraw();
    }

    /// A click in the sidebar: anywhere in a panel focuses it; on a row it also highlights the
    /// row and switches to its workspace, tab or session, keeping the keyboard in the panel.
    pub(super) fn sidebar_click(&mut self, x: f32, y: f32) -> bool {
        if !self.agent_mode || x >= self.sidebar_width() {
            return false;
        }
        let [top, bottom] = self.sidebar_boxes();
        let panel = if top.contains(x, y) {
            Panel::Workspaces
        } else if bottom.contains(x, y) {
            Panel::Sessions
        } else {
            return true;
        };
        let hit = self.sidebar_hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
        self.focus_panel(panel);
        if let Some(hit) = hit {
            self.activate_row(hit);
            let rows = if panel == Panel::Workspaces { self.workspace_rows() } else { self.session_rows() };
            let which = if panel == Panel::Workspaces { 0 } else { 1 };
            if let Some(i) = rows.iter().position(|r| *r == hit) {
                self.cursor[which] = i;
            }
        }
        self.window.request_redraw();
        true
    }

    /// Shows what a sidebar row stands for.
    fn activate_row(&mut self, hit: SidebarHit) {
        match hit {
            SidebarHit::Workspace(i) => self.focus_workspace(i),
            SidebarHit::Tab(t) => self.focus_tab(t),
            SidebarHit::Pane(p) | SidebarHit::Review(p) => self.jump_to(p),
        }
    }

    /// Enter on a row: shows what it stands for and, for tabs and sessions, hands the keyboard back.
    fn open_row(&mut self, row: Option<SidebarHit>) {
        match row {
            Some(SidebarHit::Workspace(i)) if i == self.active_ws => self.focus_panel(Panel::Terminal),
            Some(SidebarHit::Workspace(i)) => {
                self.focus_workspace(i);
                // The tabs under it moved the rows; keep the highlight on the workspace.
                self.cursor[0] = self.workspace_rows().iter().position(|r| *r == SidebarHit::Workspace(self.active_ws)).unwrap_or(0);
            }
            Some(SidebarHit::Tab(t)) => {
                self.focus_tab(t);
                self.focus_panel(Panel::Terminal);
            }
            Some(SidebarHit::Pane(p) | SidebarHit::Review(p)) => {
                self.jump_to(p);
                self.focus_panel(Panel::Terminal);
            }
            None => {}
        }
    }

    /// A left click on a session's status: the click that reviews its changes, if the row offers it.
    pub(super) fn review_click(&self, x: f32, y: f32) -> Option<PaneId> {
        match self.sidebar_hits.iter().find(|(r, _)| r.contains(x, y)) {
            Some((_, SidebarHit::Review(p))) if self.agent_mode => Some(*p),
            _ => None,
        }
    }

    /// The letter keys that act on the session row under the cursor: r reviews its changes, m moves it to another
    /// workspace, h hides it, or shows it again when it is hidden.
    fn session_key(&mut self, key: Option<char>, row: Option<SidebarHit>, spawner: &mut Spawner) -> Option<AppRequest> {
        self.window.request_redraw();
        let Some(SidebarHit::Pane(p)) = row else { return None };
        match key {
            Some('r') => self.review_changes(p, spawner),
            Some('m') if self.agent_mode => self.ask_move_session(p),
            Some('h') => {
                if self.is_hidden(p) {
                    self.show_session(p);
                } else {
                    self.hide_session(p);
                }
                return Some(AppRequest::Changed);
            }
            _ => {}
        }
        None
    }

    /// Keys while a sidebar panel has the keyboard, lazygit style: j/k or arrows move,
    /// enter opens, r reviews a session's changes, m moves it, h hides or shows it, 1/2 and tab switch panels,
    /// esc goes back to the terminal.
    pub(super) fn sidebar_key(&mut self, id: &KeyId, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        if self.modifiers.super_key() || self.modifiers.control_key() {
            return None;
        }
        let which = if self.panel == Panel::Workspaces { 0 } else { 1 };
        let rows = if which == 0 { self.workspace_rows() } else { self.session_rows() };
        let up = id.named == Some(NamedKey::ArrowUp) || id.ch == Some('k');
        let down = id.named == Some(NamedKey::ArrowDown) || id.ch == Some('j');
        let open = matches!(id.named, Some(NamedKey::Enter | NamedKey::Space)) || id.ch == Some('l');
        if id.named == Some(NamedKey::Escape) || id.ch == Some('0') || id.ch == Some('q') {
            self.focus_panel(Panel::Terminal);
        } else if id.named == Some(NamedKey::Tab) {
            let next = match self.panel {
                Panel::Workspaces => Panel::Sessions,
                _ => Panel::Terminal,
            };
            self.focus_panel(next);
        } else if id.ch == Some('1') {
            self.focus_panel(Panel::Workspaces);
        } else if id.ch == Some('2') {
            self.focus_panel(Panel::Sessions);
        } else if up || down {
            let last = rows.len().saturating_sub(1);
            let c = &mut self.cursor[which];
            *c = if up { c.saturating_sub(1) } else { (*c + 1).min(last) };
        } else if open {
            self.open_row(rows.get(self.cursor[which]).copied());
        } else if matches!(id.ch, Some('r' | 'm' | 'h')) {
            return self.session_key(id.ch, rows.get(self.cursor[which]).copied(), spawner);
        } else if id.ch == Some('n') {
            return Some(AppRequest::Palette(PaletteAction::NewWorkspace));
        } else if id.ch == Some('t') {
            self.focus_panel(Panel::Terminal);
            return self.perform(Action::NewTab, spawner, clipboard);
        } else {
            return None;
        }
        self.window.request_redraw();
        None
    }

    pub fn focus_changed(&mut self, focused: bool) {
        self.focused = focused;
        self.send_focus(focused);
        self.sync_git_visibility();
        self.window.request_redraw();
    }
}
