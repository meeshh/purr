//! Agent workspaces' git worktrees: making and removing them, and the periodic look at which are merged.
//! Git runs on its own threads and reports back as `UserEvent::Worktree`; nothing here blocks the UI.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::git::worktree::{self, Worktree};
use crate::palette::{Command, PaletteAction};
use crate::pane::UserEvent;
use crate::window::{OsWindow, WorkspaceSpec};

use super::App;

/// How often agent mode looks for worktrees whose branch has been merged.
pub(super) const MERGED_INTERVAL: Duration = Duration::from_secs(120);

/// The agent whose command a new agent workspace types.
const PALETTE_AGENT: &str = "claude";

/// What a git job found.
#[derive(Debug)]
pub enum WorktreeDone {
    Created {
        window: WindowId,
        agent: String,
        result: Result<Worktree, String>,
    },
    /// What stands in the way of removing the workspace's worktree.
    Checked {
        ws: u64,
        result: Vec<String>,
    },
    Removed(Result<String, String>),
    /// The workspaces whose branch is merged.
    Merged(Vec<u64>),
}

/// Fetches each repo once, then lists the workspaces whose branch is merged.
fn scan_merged(list: &[(u64, Worktree)]) -> Vec<u64> {
    let mut repos: Vec<&PathBuf> = Vec::new();
    for (_, wt) in list {
        if !repos.contains(&&wt.repo) {
            repos.push(&wt.repo);
        }
    }
    for repo in repos {
        worktree::fetch(repo);
    }
    list.iter().filter(|(_, wt)| worktree::is_merged(wt)).map(|(id, _)| *id).collect()
}

impl App {
    /// Runs `job` on a thread and delivers its result to the event loop.
    fn spawn_job(&self, job: impl FnOnce() -> WorktreeDone + Send + 'static) {
        let proxy = self.spawner.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::Worktree(job()));
        });
    }

    /// The window `id` if it is still open, else the focused one, else any.
    fn target(&self, id: Option<WindowId>) -> Option<WindowId> {
        id.filter(|id| self.windows.contains_key(id))
            .or_else(|| self.windows.iter().find(|(_, w)| w.is_focused()).map(|(id, _)| *id))
            .or_else(|| self.windows.keys().next().copied())
    }

    fn window_id_of_ws(&self, ws: u64) -> Option<WindowId> {
        self.windows.iter().find(|(_, w)| w.worktree_of(ws).is_some()).map(|(id, _)| *id)
    }

    pub(super) fn ask_branch(&mut self, id: WindowId) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.ask_branch();
        }
    }

    /// Makes the worktree for `branch` off the active pane's repository.
    pub(super) fn start_create(&mut self, id: WindowId, branch: String) {
        let Some(w) = self.windows.get(&id) else { return };
        let from = w.active_cwd().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/"));
        self.spawn_job(move || WorktreeDone::Created {
            window: id,
            agent: PALETTE_AGENT.to_string(),
            result: worktree::create(&from, &branch),
        });
    }

    fn on_created(&mut self, window: WindowId, agent: String, result: Result<Worktree, String>) {
        let wt = match result {
            Ok(wt) => wt,
            Err(e) => return self.tell(Some(window), format!("Could not create the worktree: {e}")),
        };
        let spec = WorkspaceSpec { name: Some(wt.branch.clone()), root: wt.path.clone(), prefill: Some(agent), worktree: Some(wt) };
        let Some(id) = self.target(Some(window)) else { return };
        let opened = self.windows.get_mut(&id).is_some_and(|w| w.new_workspace(&mut self.spawner, spec));
        if opened {
            self.saver.mark(Instant::now());
        } else {
            self.tell(Some(id), "The worktree was made, but its shell could not start.".to_string());
        }
    }

    /// Shows `message` in the palette, with an OK to dismiss it.
    fn tell(&mut self, window: Option<WindowId>, message: String) {
        let id = self.target(window);
        if let Some(w) = id.and_then(|id| self.windows.get_mut(&id)) {
            w.confirm(message, vec![Command::new("OK", PaletteAction::Dismiss)]);
        }
    }

    /// "Remove worktree": looks for uncommitted or unmerged work first.
    pub(super) fn start_remove(&mut self, id: WindowId) {
        let Some((ws, wt)) = self.windows.get(&id).and_then(OsWindow::active_worktree) else { return };
        self.spawn_job(move || WorktreeDone::Checked { ws, result: worktree::blockers(&wt) });
    }

    fn on_checked(&mut self, event_loop: &ActiveEventLoop, ws: u64, blockers: Vec<String>) {
        if blockers.is_empty() {
            return self.remove_now(event_loop, ws, false);
        }
        let Some(id) = self.window_id_of_ws(ws) else { return };
        let message = format!("{}: remove anyway? Those changes are lost.", blockers.join(", "));
        let choices = vec![
            Command::new("Remove worktree and branch anyway", PaletteAction::ForceRemoveWorktree(ws)),
            Command::new("Cancel", PaletteAction::Dismiss),
        ];
        if let Some(w) = self.windows.get_mut(&id) {
            w.confirm(message, choices);
        }
    }

    /// Closes the workspace `ws`, then removes its worktree and branch on a thread.
    pub(super) fn remove_now(&mut self, event_loop: &ActiveEventLoop, ws: u64, force: bool) {
        let Some(id) = self.window_id_of_ws(ws) else { return };
        let Some(w) = self.windows.get_mut(&id) else { return };
        let Some(wt) = w.worktree_of(ws) else { return };
        w.close_workspace_id(ws);
        if w.is_empty() {
            self.close_window(event_loop, id);
        }
        self.collect_closed();
        self.spawn_job(move || WorktreeDone::Removed(worktree::remove(&wt, force)));
    }

    /// Looks for merged worktrees every `MERGED_INTERVAL`, one scan at a time.
    pub(super) fn merged_tick(&mut self, now: Instant) {
        if now.duration_since(self.last_merged_check) < MERGED_INTERVAL {
            return;
        }
        self.last_merged_check = now;
        let list: Vec<(u64, Worktree)> = self.windows.values().flat_map(OsWindow::worktrees).collect();
        if list.is_empty() || self.merged_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let busy = self.merged_busy.clone();
        self.spawn_job(move || {
            let merged = scan_merged(&list);
            busy.store(false, Ordering::SeqCst);
            WorktreeDone::Merged(merged)
        });
    }

    pub(super) fn worktree_event(&mut self, event_loop: &ActiveEventLoop, done: WorktreeDone) {
        match done {
            WorktreeDone::Created { window, agent, result } => self.on_created(window, agent, result),
            WorktreeDone::Checked { ws, result } => self.on_checked(event_loop, ws, result),
            WorktreeDone::Removed(Err(e)) => self.tell(None, e),
            WorktreeDone::Removed(Ok(_)) => {}
            WorktreeDone::Merged(ids) => {
                let merged: HashSet<u64> = ids.into_iter().collect();
                for w in self.windows.values_mut() {
                    if w.set_merged(&merged) {
                        w.window.request_redraw();
                    }
                }
            }
        }
    }
}
