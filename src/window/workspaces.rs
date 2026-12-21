//! A window's workspaces: making, restoring, saving, closing and switching between them.

use std::path::{Path, PathBuf};

use crate::agents;
use crate::bindings::Panel;
use crate::layout::Layout;
use crate::pane::{Pane, PaneId, Program};
use crate::state::{SavedPane, SavedTab, SavedWorkspace};

use super::{OsWindow, Spawner, Tab, Workspace};
use crate::git::worktree::Worktree;

fn dir_name(path: &Path) -> String {
    path.file_name().map_or_else(|| String::from("~"), |n| n.to_string_lossy().into_owned())
}

/// What a new workspace starts with.
pub struct WorkspaceSpec {
    /// The user's name for it; without one it is named after its project.
    pub name: Option<String>,
    pub root: PathBuf,
    /// Typed into its first shell, not run.
    pub prefill: Option<String>,
    pub worktree: Option<Worktree>,
}

impl WorkspaceSpec {
    /// A plain workspace in `root`.
    pub fn plain(name: Option<String>, root: PathBuf) -> Self {
        WorkspaceSpec { name, root, prefill: None, worktree: None }
    }
}

impl OsWindow {
    /// The window with one shell, in `cwd` or the home folder.
    pub fn with_shell(self, spawner: &mut Spawner, cwd: Option<PathBuf>) -> Option<OsWindow> {
        let mut w = self;
        // The hidden workspace every window has; agent mode shows it in the sidebar.
        let root = cwd.clone().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/"));
        w.push_workspace(spawner, None, root);
        w.new_tab(spawner, cwd);
        w.workspaces.last().is_some_and(|ws| !ws.tabs.is_empty()).then_some(w)
    }

    /// A window with the saved workspaces, each with fresh shells in the saved folders.
    /// Agents that were running get their resume command typed but not run.
    pub fn with_saved(self, spawner: &mut Spawner, saved: &[SavedWorkspace]) -> Option<OsWindow> {
        let mut w = self;
        w.agent_mode = true;
        for s in saved {
            w.add_saved(spawner, s);
        }
        (!w.workspaces.is_empty()).then_some(w)
    }

    /// A fresh shell for a saved pane: in its folder, with its saved output above the prompt
    /// (consumed from disk) and its agent's resume command ready to run.
    fn spawn_saved(&self, spawner: &mut Spawner, sp: &SavedPane, root: &Path) -> Option<Pane> {
        let cwd = sp.cwd.clone().filter(|p| p.is_dir()).or_else(|| Some(root.to_path_buf()).filter(|p| p.is_dir()));
        let history = sp.scrollback.as_deref().and_then(crate::scrollback::take);
        let mut pane = spawner.spawn_restored(self.provisional_size(), cwd, history)?;
        if let Some(key) = sp.agent.as_deref() {
            pane.agent.kind = agents::by_key(key);
            pane.agent.session_id = sp.session_id.clone();
            pane.agent.restore_base(sp.session_base.clone());
            pane.prefill = agents::resume_command(key, sp.session_id.as_deref());
        }
        Some(pane)
    }

    /// Adds a saved workspace and shows it. False if none of its panes could start.
    pub fn add_saved(&mut self, spawner: &mut Spawner, saved: &SavedWorkspace) -> bool {
        spawner.next_workspace = spawner.next_workspace.max(saved.id + 1);
        let mut tabs = Vec::new();
        for st in &saved.tabs {
            let mut panes = Vec::new();
            for sp in &st.panes {
                let Some(pane) = self.spawn_saved(spawner, sp, &saved.root) else { continue };
                panes.push(pane.id);
                self.panes.insert(pane.id, pane);
            }
            if !panes.is_empty() {
                let layout = Layout::from_name(&st.layout).unwrap_or(Layout::Horizontal);
                tabs.push(Tab { active: st.active.min(panes.len() - 1), panes, layout, git: None, zoomed_from: None, broadcast: None });
            }
        }
        if tabs.is_empty() {
            return false;
        }
        let active_tab = saved.active_tab.min(tabs.len() - 1);
        self.workspaces.push(Workspace {
            id: saved.id,
            name: saved.name.clone(),
            // Older state files didn't say: a name other than the folder's was typed by someone.
            named: saved.named.unwrap_or_else(|| saved.name != dir_name(&saved.root)),
            root: saved.root.clone(),
            tabs,
            active_tab,
            branch: None,
            return_to: None,
            worktree: saved.worktree.clone(),
            merged: false,
        });
        self.focus_workspace(self.workspaces.len() - 1);
        true
    }

    /// The saved form of every workspace, for state.toml. With `history`, each pane's output comes along.
    pub fn snapshot(&self, history: bool) -> Vec<SavedWorkspace> {
        if self.is_quick() {
            return Vec::new();
        }
        self.workspaces
            .iter()
            .map(|ws| SavedWorkspace {
                id: ws.id,
                name: ws.name.clone(),
                named: Some(ws.named),
                root: ws.root.clone(),
                window: Some(self.slot),
                worktree: ws.worktree.clone(),
                active_tab: ws.active_tab,
                tabs: ws
                    .tabs
                    .iter()
                    // The git tab is opened on demand, not brought back.
                    .filter(|t| t.git.is_none())
                    .map(|t| SavedTab {
                        layout: t.saved_layout().name().to_string(),
                        active: t.active,
                        panes: t
                            .panes
                            .iter()
                            .filter_map(|id| self.panes.get(id))
                            // `git commit` tabs are opened on demand, not brought back after a restart.
                            .filter(|p| p.program == Program::Shell)
                            .map(|p| SavedPane {
                                cwd: p.cwd(),
                                agent: p.agent.kind.map(|k| k.key.to_string()),
                                session_id: p.agent.session_id.clone(),
                                session_base: p.agent.base.clone(),
                                scrollback: None,
                                history: if history { crate::scrollback::dump(&p.term.lock(), crate::scrollback::MAX_LINES) } else { None },
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect()
    }

    /// `name` is the user's; without one the workspace is named after its project, and follows it.
    fn push_workspace(&mut self, spawner: &mut Spawner, name: Option<String>, root: PathBuf) {
        let id = spawner.new_workspace_id();
        let named = name.is_some();
        let name = name.unwrap_or_else(|| agents::project_name(&root));
        let tabs = Vec::new();
        let ws = Workspace { id, name, named, root, tabs, active_tab: 0, branch: None, return_to: None, worktree: None, merged: false };
        self.workspaces.push(ws);
        self.active_ws = self.workspaces.len() - 1;
    }

    /// A new workspace with one shell in `root`, shown at once. Agent mode only.
    /// Without a `name` it is named after the project its active pane is in.
    pub fn new_workspace(&mut self, spawner: &mut Spawner, spec: WorkspaceSpec) -> bool {
        if !self.agent_mode {
            return false;
        }
        self.send_focus(false);
        let previous = self.active_ws;
        self.push_workspace(spawner, spec.name, spec.root.clone());
        self.new_tab(spawner, Some(spec.root));
        if self.ws().is_some_and(|ws| ws.tabs.is_empty()) {
            // The shell wouldn't start: undo.
            self.workspaces.pop();
            self.active_ws = previous;
            return false;
        }
        if let Some(pane) = self.active_pane_id().and_then(|id| self.panes.get_mut(&id)) {
            pane.prefill = spec.prefill;
        }
        if let Some(ws) = self.workspaces.get_mut(self.active_ws) {
            ws.worktree = spec.worktree;
        }
        true
    }

    pub fn close_workspace(&mut self) {
        self.close_workspace_at(self.active_ws);
    }

    /// Closes the workspace at `i`, with its panes. Agent mode only.
    pub(super) fn close_workspace_at(&mut self, i: usize) {
        if !self.agent_mode || i >= self.workspaces.len() {
            return;
        }
        let ws = self.workspaces.remove(i);
        if i < self.active_ws {
            self.active_ws -= 1;
        }
        self.closed_workspaces.push(ws.id);
        for tab in ws.tabs {
            for id in tab.panes {
                self.panes.remove(&id);
            }
        }
        self.active_ws = self.active_ws.min(self.workspaces.len().saturating_sub(1));
        self.after_focus_change();
        self.relayout();
    }

    pub(super) fn focus_workspace(&mut self, i: usize) {
        if i < self.workspaces.len() && i != self.active_ws {
            self.send_focus(false);
            self.active_ws = i;
            self.after_focus_change();
            self.relayout();
        }
    }

    pub(super) fn cycle_workspace(&mut self, delta: isize) {
        let n = self.workspaces.len() as isize;
        if n > 1 {
            self.focus_workspace((self.active_ws as isize + delta).rem_euclid(n) as usize);
        }
    }

    pub fn set_agent_mode(&mut self, on: bool) {
        if self.is_quick() {
            return;
        }
        self.agent_mode = on;
        self.panel = Panel::Terminal;
        self.palette = None;
        self.sidebar_hits.clear();
        self.relayout();
    }

    /// Switches to the workspace, tab and pane that hold `pane`.
    pub fn jump_to(&mut self, pane: PaneId) {
        let Some((wi, ti, pi)) = self.workspaces.iter().enumerate().find_map(|(wi, ws)| {
            ws.tabs.iter().enumerate().find_map(|(ti, t)| t.panes.iter().position(|p| *p == pane).map(|pi| (wi, ti, pi)))
        }) else {
            return;
        };
        self.send_focus(false);
        self.active_ws = wi;
        self.workspaces[wi].active_tab = ti;
        self.workspaces[wi].tabs[ti].active = pi;
        self.after_focus_change();
        self.relayout();
    }
}
