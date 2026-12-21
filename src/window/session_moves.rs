//! Moving sessions between workspaces, detaching them to "Stray", and hiding and showing them.
//!
//! The functions at the top work on the workspace list alone, so tests need no window. A hidden session
//! stays in `OsWindow::panes` (its process lives and its alerts still fire) but is in no tab.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::layout::Layout;
use crate::palette::MoveTarget;
use crate::pane::PaneId;

use super::{OsWindow, Spawner, Tab, Workspace};

/// The workspace that sessions detached from their own are collected in.
pub(super) const STRAY: &str = "Stray";

/// A session hidden from view, and where it was.
pub(super) struct HiddenPane {
    pub(super) pane: PaneId,
    /// The tab it was in, while that tab lives.
    pub(super) tab: Option<u64>,
    /// Its position in that tab.
    pub(super) index: usize,
}

/// Where a pane was when it was taken out.
pub(super) struct Taken {
    pub(super) ws: u64,
    pub(super) tab: Option<u64>,
    pub(super) index: usize,
}

/// A fresh tab id; ids are not saved.
pub(super) fn next_tab_id() -> u64 {
    static NEXT_TAB: AtomicU64 = AtomicU64::new(1);
    NEXT_TAB.fetch_add(1, Ordering::Relaxed)
}

impl Tab {
    pub(super) fn active_pane(&self) -> Option<PaneId> {
        self.panes.get(self.active).copied()
    }

    /// A tab of `panes` with the first active and nothing else set.
    pub(super) fn new(panes: Vec<PaneId>, layout: Layout) -> Tab {
        Tab { id: next_tab_id(), panes, active: 0, layout, zoomed_from: None, broadcast: None, git: None }
    }
}

impl Workspace {
    /// `name` is the user's; without one the workspace is named after its project, and follows it.
    pub(super) fn new(id: u64, name: Option<String>, root: PathBuf) -> Workspace {
        let named = name.is_some();
        let name = name.unwrap_or_else(|| crate::agents::project_name(&root));
        Workspace {
            id,
            name,
            named,
            root,
            tabs: Vec::new(),
            hidden: Vec::new(),
            active_tab: 0,
            branch: None,
            return_to: None,
            worktree: None,
            merged: false,
        }
    }

    /// No tabs and no hidden sessions: nothing keeps the workspace open.
    pub(super) fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.hidden.is_empty()
    }
}

pub(super) fn is_stray(ws: &Workspace) -> bool {
    ws.named && ws.name == STRAY
}

/// The index of the workspace holding `id`, in a tab or hidden.
pub(super) fn workspace_of(workspaces: &[Workspace], id: PaneId) -> Option<usize> {
    workspaces.iter().position(|w| w.hidden.iter().any(|h| h.pane == id) || w.tabs.iter().any(|t| t.panes.contains(&id)))
}

/// Takes `id` out of a tab of `ws`; the tab goes too when it empties.
fn take_from_tabs(ws: &mut Workspace, id: PaneId) -> Option<Taken> {
    let ti = ws.tabs.iter().position(|t| t.panes.contains(&id))?;
    let tab = &mut ws.tabs[ti];
    tab.panes_changed();
    let pi = tab.panes.iter().position(|p| *p == id)?;
    tab.panes.remove(pi);
    if pi < tab.active || tab.active >= tab.panes.len() {
        tab.active = tab.active.saturating_sub(1);
    }
    let tab_id = tab.id;
    if tab.panes.is_empty() {
        ws.tabs.remove(ti);
        if ti < ws.active_tab || ws.active_tab >= ws.tabs.len() {
            ws.active_tab = ws.active_tab.saturating_sub(1);
        }
    }
    Some(Taken { ws: ws.id, tab: Some(tab_id), index: pi })
}

/// Removes `id` from its tab or from a hidden list. Never removes workspaces.
pub(super) fn take_pane(workspaces: &mut [Workspace], id: PaneId) -> Option<Taken> {
    for ws in workspaces.iter_mut() {
        if let Some(hi) = ws.hidden.iter().position(|h| h.pane == id) {
            let h = ws.hidden.remove(hi);
            return Some(Taken { ws: ws.id, tab: h.tab, index: h.index });
        }
        if let Some(taken) = take_from_tabs(ws, id) {
            return Some(taken);
        }
    }
    None
}

/// Removes the workspace `ws_id` if it is empty, fixing `active`. Returns the id of the closed workspace.
pub(super) fn drop_empty(workspaces: &mut Vec<Workspace>, active: &mut usize, ws_id: u64) -> Option<u64> {
    let wi = workspaces.iter().position(|w| w.id == ws_id)?;
    if !workspaces[wi].is_empty() {
        return None;
    }
    let gone = workspaces.remove(wi);
    if wi < *active || *active >= workspaces.len() {
        *active = active.saturating_sub(1);
    }
    Some(gone.id)
}

/// Adds a tab holding `id` at the end of `ws`; returns its index.
pub(super) fn push_tab(ws: &mut Workspace, id: PaneId) -> usize {
    ws.tabs.push(Tab::new(vec![id], Layout::Horizontal));
    ws.tabs.len() - 1
}

/// Moves `pane` into a new last tab of workspace `to`. False when it is already there or unknown.
pub(super) fn move_pane_to(workspaces: &mut Vec<Workspace>, active: &mut usize, pane: PaneId, to: u64) -> bool {
    let (Some(from), Some(target)) = (workspace_of(workspaces, pane), workspaces.iter().position(|w| w.id == to)) else {
        return false;
    };
    if from == target {
        return false;
    }
    let Some(taken) = take_pane(workspaces, pane) else { return false };
    let ws = &mut workspaces[target];
    let new_tab = push_tab(ws, pane);
    drop_empty(workspaces, active, taken.ws);
    if let Some(i) = workspaces.iter().position(|w| w.id == taken.ws) {
        *active = i;
    } else if let Some(i) = workspaces.iter().position(|w| w.id == to) {
        workspaces[i].active_tab = new_tab;
        *active = i;
    }
    true
}

/// Takes `pane` out of its tab and keeps it hidden in the same workspace.
pub(super) fn hide_pane(workspaces: &mut [Workspace], pane: PaneId) -> bool {
    for ws in workspaces.iter_mut() {
        if let Some(t) = take_from_tabs(ws, pane) {
            ws.hidden.push(HiddenPane { pane, tab: t.tab, index: t.index });
            return true;
        }
    }
    false
}

/// Puts a hidden `pane` back in its old tab, else in a new last tab of the active workspace, and focuses it.
pub(super) fn show_pane(workspaces: &mut [Workspace], active: &mut usize, pane: PaneId) -> bool {
    let Some(wi) = workspaces.iter().position(|w| w.hidden.iter().any(|h| h.pane == pane)) else { return false };
    let ws = &mut workspaces[wi];
    let Some(hi) = ws.hidden.iter().position(|h| h.pane == pane) else { return false };
    let h = ws.hidden.remove(hi);
    let old = h.tab.and_then(|id| ws.tabs.iter().position(|t| t.id == id));
    if let Some(ti) = old {
        let tab = &mut ws.tabs[ti];
        tab.panes_changed();
        let at = h.index.min(tab.panes.len());
        tab.panes.insert(at, pane);
        tab.active = at;
        ws.active_tab = ti;
        *active = wi;
        return true;
    }
    let to = (*active).min(workspaces.len() - 1);
    let ws = &mut workspaces[to];
    ws.active_tab = push_tab(ws, pane);
    *active = to;
    true
}

/// The index of the Stray workspace, made with `make` when there is none.
pub(super) fn stray_index(workspaces: &mut Vec<Workspace>, make: impl FnOnce() -> Workspace) -> usize {
    if let Some(i) = workspaces.iter().position(is_stray) {
        return i;
    }
    workspaces.push(make());
    workspaces.len() - 1
}

impl OsWindow {
    /// Notes in `closed_workspaces` that workspace `id` is gone, if it is.
    fn note_if_closed(&mut self, id: u64) {
        if !self.workspaces.iter().any(|w| w.id == id) {
            self.closed_workspaces.push(id);
        }
    }

    /// Moves a session to another workspace of this window; its process keeps running. Agent mode only.
    pub fn move_session(&mut self, spawner: &mut Spawner, pane: PaneId, to: MoveTarget) -> bool {
        let Some(from) = workspace_of(&self.workspaces, pane).filter(|_| self.agent_mode) else { return false };
        let from_ws = &self.workspaces[from];
        let from_id = from_ws.id;
        let root = self.panes.get(&pane).and_then(super::super::pane::Pane::cwd).unwrap_or_else(|| from_ws.root.clone());
        if matches!(to, MoveTarget::Workspace(id) if !self.workspaces.iter().any(|w| w.id == id)) {
            return false;
        }
        if matches!(to, MoveTarget::Stray) && is_stray(from_ws) {
            return false;
        }
        self.send_focus(false);
        let target = match to {
            MoveTarget::Workspace(id) => id,
            MoveTarget::Stray => {
                let make = || Workspace::new(spawner.new_workspace_id(), Some(STRAY.into()), root);
                let i = stray_index(&mut self.workspaces, make);
                self.workspaces[i].id
            }
            MoveTarget::New => {
                let ws = Workspace::new(spawner.new_workspace_id(), None, root);
                let id = ws.id;
                self.workspaces.push(ws);
                id
            }
        };
        let moved = move_pane_to(&mut self.workspaces, &mut self.active_ws, pane, target);
        self.note_if_closed(from_id);
        self.after_focus_change();
        self.relayout();
        moved
    }

    /// Moves a session to Stray.
    pub(super) fn detach_session(&mut self, spawner: &mut Spawner, pane: PaneId) -> bool {
        self.move_session(spawner, pane, MoveTarget::Stray)
    }

    /// Takes a session out of view; it keeps running and alerting.
    pub(super) fn hide_session(&mut self, pane: PaneId) -> bool {
        if self.is_hidden(pane) || workspace_of(&self.workspaces, pane).is_none() {
            return false;
        }
        self.send_focus(false);
        let hidden = hide_pane(&mut self.workspaces, pane);
        self.after_focus_change();
        self.relayout();
        hidden
    }

    /// Brings a hidden session back and focuses it.
    pub fn show_session(&mut self, pane: PaneId) -> bool {
        let Some(from) = workspace_of(&self.workspaces, pane).filter(|_| self.is_hidden(pane)) else { return false };
        let from_id = self.workspaces[from].id;
        self.send_focus(false);
        let shown = show_pane(&mut self.workspaces, &mut self.active_ws, pane);
        if let Some(gone) = drop_empty(&mut self.workspaces, &mut self.active_ws, from_id) {
            self.closed_workspaces.push(gone);
        }
        self.after_focus_change();
        self.relayout();
        shown
    }

    pub(super) fn is_hidden(&self, pane: PaneId) -> bool {
        self.workspaces.iter().any(|w| w.hidden.iter().any(|h| h.pane == pane))
    }

    /// Every hidden session with the index of its workspace, in workspace order.
    pub(super) fn hidden_panes(&self) -> Vec<(usize, PaneId)> {
        self.workspaces.iter().enumerate().flat_map(|(wi, w)| w.hidden.iter().map(move |h| (wi, h.pane))).collect()
    }
}

#[cfg(test)]
#[path = "session_moves_tests.rs"]
mod tests;
