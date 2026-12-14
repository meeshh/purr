//! A workspace's tabs and their panes: opening, closing, focusing and reordering them.

use std::path::PathBuf;

use alacritty_terminal::term::TermMode;

use crate::bindings::Panel;
use crate::layout::Layout;
use crate::pane::{PaneId, Program};

use super::{OsWindow, Spawner, Tab};

impl OsWindow {
    pub(super) fn new_tab(&mut self, spawner: &mut Spawner, cwd: Option<PathBuf>) {
        self.new_program_tab(spawner, cwd, Program::Shell);
    }

    pub(super) fn new_program_tab(&mut self, spawner: &mut Spawner, cwd: Option<PathBuf>, program: Program) {
        let Some(pane) = spawner.spawn_program(self.provisional_size(), cwd, program) else { return };
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return };
        let insert_at = if ws.tabs.is_empty() { 0 } else { ws.active_tab + 1 };
        ws.tabs.insert(insert_at, Tab { panes: vec![pane.id], active: 0, layout: Layout::Horizontal, git: None, zoomed_from: None });
        self.panes.insert(pane.id, pane);
        self.focus_tab(insert_at);
    }

    pub(super) fn new_pane(&mut self, spawner: &mut Spawner, cwd: Option<PathBuf>) {
        // The git tab holds only the git view; a split from it opens in a tab of its own.
        if self.in_git_tab() {
            return self.new_tab(spawner, cwd);
        }
        let size = self.provisional_size();
        let Some(pane) = spawner.spawn(size, cwd) else { return };
        let id = pane.id;
        self.panes.insert(id, pane);
        if let Some(tab) = self.tab_mut() {
            tab.unzoom();
            let at = (tab.active + 1).min(tab.panes.len());
            tab.panes.insert(at, id);
            self.focus_pane(at);
        }
        self.relayout();
    }

    /// cmd+g. In lazygit's tab it goes back to the pane you came from; anywhere else it goes to the
    /// workspace's lazygit tab, opening one next to this tab, in this folder, if there is none.
    pub(super) fn toggle_lazygit(&mut self, spawner: &mut Spawner) {
        let lazygit_tab = self.ws().and_then(|ws| ws.tabs.iter().position(|t| self.runs_lazygit(t)));
        let here = self.active_pane_id();
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return };
        if lazygit_tab.is_some() && lazygit_tab == Some(ws.active_tab) {
            let from = ws.return_to.take().and_then(|id| ws.tabs.iter().position(|t| t.panes.contains(&id)));
            let back = from.unwrap_or_else(|| ws.active_tab.saturating_sub(1));
            self.focus_tab(back);
            return;
        }
        ws.return_to = here;
        match lazygit_tab {
            Some(i) => self.focus_tab(i),
            None => self.new_program_tab(spawner, self.active_cwd(), Program::Lazygit),
        }
    }

    fn runs_lazygit(&self, tab: &Tab) -> bool {
        tab.panes.iter().any(|id| self.panes.get(id).is_some_and(|p| p.program == Program::Lazygit))
    }

    /// Drops the workspace at `wi` if it has no tabs left, and remembers that it closed.
    pub(super) fn drop_workspace_if_empty(&mut self, wi: usize) {
        if !self.workspaces.get(wi).is_some_and(|w| w.tabs.is_empty()) {
            return;
        }
        let gone = self.workspaces.remove(wi);
        self.closed_workspaces.push(gone.id);
        if wi < self.active_ws || self.active_ws >= self.workspaces.len() {
            self.active_ws = self.active_ws.saturating_sub(1);
        }
    }

    /// Closes a pane wherever it lives; empty tabs and workspaces close with it.
    pub fn remove_pane(&mut self, id: PaneId) {
        self.panes.remove(&id);
        let Some(wi) = self.workspaces.iter().position(|w| w.tabs.iter().any(|t| t.panes.contains(&id))) else { return };
        let ws = &mut self.workspaces[wi];
        let ti = ws.tabs.iter().position(|t| t.panes.contains(&id)).unwrap_or(0);
        let tab = &mut ws.tabs[ti];
        tab.unzoom();
        let pi = tab.panes.iter().position(|p| *p == id).unwrap_or(0);
        tab.panes.remove(pi);
        if pi < tab.active || tab.active >= tab.panes.len() {
            tab.active = tab.active.saturating_sub(1);
        }
        if tab.panes.is_empty() {
            ws.tabs.remove(ti);
            if ti < ws.active_tab || ws.active_tab >= ws.tabs.len() {
                ws.active_tab = ws.active_tab.saturating_sub(1);
            }
        }
        self.drop_workspace_if_empty(wi);
        self.after_focus_change();
        self.relayout();
    }

    pub(super) fn close_tab(&mut self) {
        let wi = self.active_ws;
        let Some(ws) = self.workspaces.get_mut(wi) else { return };
        if ws.active_tab >= ws.tabs.len() {
            return;
        }
        let tab = ws.tabs.remove(ws.active_tab);
        ws.active_tab = ws.active_tab.min(ws.tabs.len().saturating_sub(1));
        for id in tab.panes {
            self.panes.remove(&id);
        }
        self.drop_workspace_if_empty(wi);
        self.after_focus_change();
        self.relayout();
    }

    pub(super) fn focus_tab(&mut self, i: usize) {
        if i < self.tab_count() {
            self.send_focus(false);
            self.workspaces[self.active_ws].active_tab = i;
            self.after_focus_change();
            self.relayout();
        }
    }

    pub(super) fn focus_pane(&mut self, i: usize) {
        let Some(tab) = self.tab() else { return };
        if i >= tab.panes.len() || i == tab.active {
            return;
        }
        self.send_focus(false);
        if let Some(tab) = self.tab_mut() {
            tab.active = i;
        }
        self.after_focus_change();
        // Stack shows only the active pane, so the layout changes with focus.
        self.relayout();
    }

    pub(super) fn after_focus_change(&mut self) {
        if let Some(id) = self.active_pane_id()
            && let Some(p) = self.panes.get_mut(&id)
        {
            p.bell = false;
        }
        self.send_focus(true);
        self.update_title();
        self.sync_git_visibility();
    }

    /// Focus in/out reports (DECSET 1004) for programs like vim.
    pub(super) fn send_focus(&self, focused: bool) {
        if let Some(pane) = self.active_pane()
            && pane.term.lock().mode().contains(TermMode::FOCUS_IN_OUT)
        {
            pane.write(if focused { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] });
        }
    }

    pub fn update_title(&self) {
        let title = if self.in_git_tab() { "git" } else { self.active_pane().map_or("purr", |p| p.title.as_str()) };
        self.window.set_title(title);
    }

    /// Next / previous window. In agent mode the sidebar's two panels are stops in the same
    /// ring, before the panes: workspaces, sessions, pane 1, pane 2, … and round again.
    pub(super) fn cycle_pane(&mut self, delta: isize) {
        let Some(tab) = self.tab() else { return };
        let (n, active) = (tab.panes.len(), tab.active);
        if !self.agent_mode {
            if n > 1 {
                self.focus_pane((active as isize + delta).rem_euclid(n as isize) as usize);
            }
            return;
        }
        let here = match self.panel {
            Panel::Workspaces => 0,
            Panel::Sessions => 1,
            Panel::Terminal => 2 + active,
        };
        let next = (here as isize + delta).rem_euclid(2 + n as isize) as usize;
        match next {
            0 => self.focus_panel(Panel::Workspaces),
            1 => self.focus_panel(Panel::Sessions),
            i => {
                self.focus_pane(i - 2);
                self.focus_panel(Panel::Terminal);
            }
        }
    }

    pub(super) fn move_pane(&mut self, delta: isize) {
        let Some(tab) = self.tab_mut() else { return };
        let n = tab.panes.len() as isize;
        if n < 2 {
            return;
        }
        let to = (tab.active as isize + delta).rem_euclid(n) as usize;
        tab.panes.swap(tab.active, to);
        tab.active = to;
        self.relayout();
    }

    pub(super) fn move_tab(&mut self, delta: isize) {
        let n = self.tab_count() as isize;
        if n < 2 {
            return;
        }
        let ws = &mut self.workspaces[self.active_ws];
        let to = (ws.active_tab as isize + delta).rem_euclid(n) as usize;
        ws.tabs.swap(ws.active_tab, to);
        ws.active_tab = to;
        self.window.request_redraw();
    }
}
