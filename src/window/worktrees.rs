//! Agent workspaces that own a git worktree: finding them, closing them by id, and the palette's
//! branch question and confirmations.

use std::collections::HashSet;

use super::{OsWindow, PaletteState};
use crate::git::worktree::Worktree;
use crate::palette::{Ask, Command, Palette};

impl OsWindow {
    /// Every workspace's id and worktree.
    pub fn worktrees(&self) -> Vec<(u64, Worktree)> {
        self.workspaces.iter().filter_map(|ws| Some((ws.id, ws.worktree.clone()?))).collect()
    }

    /// The active workspace's id and worktree.
    pub fn active_worktree(&self) -> Option<(u64, Worktree)> {
        let ws = self.ws()?;
        Some((ws.id, ws.worktree.clone()?))
    }

    pub fn worktree_of(&self, ws: u64) -> Option<Worktree> {
        self.workspaces.iter().find(|w| w.id == ws)?.worktree.clone()
    }

    /// Closes the workspace with this id. False if this window has none.
    pub fn close_workspace_id(&mut self, ws: u64) -> bool {
        let Some(i) = self.workspaces.iter().position(|w| w.id == ws) else { return false };
        self.close_workspace_at(i);
        self.window.request_redraw();
        true
    }

    /// Marks the workspaces in `merged` as merged and the others as not. True if any flag changed.
    pub fn set_merged(&mut self, merged: &HashSet<u64>) -> bool {
        let mut changed = false;
        for ws in self.workspaces.iter_mut().filter(|w| w.worktree.is_some()) {
            let now = merged.contains(&ws.id);
            changed |= ws.merged != now;
            ws.merged = now;
        }
        changed
    }

    /// Opens the palette as a question for a branch name.
    pub fn ask_branch(&mut self) {
        let p = Palette { query: "feat/".to_string(), selected: 0, ask: Some(Ask::Branch) };
        self.open_ask(p, Vec::new());
    }

    /// Opens the palette with a question and the `choices` that answer it.
    pub fn confirm(&mut self, message: String, choices: Vec<Command>) {
        let p = Palette { query: String::new(), selected: 0, ask: Some(Ask::Confirm(message)) };
        self.open_ask(p, choices);
    }

    fn open_ask(&mut self, p: Palette, commands: Vec<Command>) {
        self.palette = Some(PaletteState { p, entries: Vec::new(), commands, shortcuts: Vec::new() });
        self.window.request_redraw();
    }
}
