//! Watching panes for coding agents: what runs in each, whether it needs you, the bell, and the git branch
//! each workspace is on.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use winit::window::UserAttentionType;

use crate::agents::{self, AgentState, Foreground, Signal};
use crate::finished::{CommandAlert, Ended, Verdict, command_label, should_alert};
use crate::mic;
use crate::pane::{Pane, PaneId};

use super::{Alert, OsWindow, Tab, session_moves};

/// How long a restored pane's shell must stay quiet before its resume command is typed in.
const PREFILL_QUIET: Duration = Duration::from_millis(300);
/// How often workspaces look up their git branch again.
const BRANCH_INTERVAL: Duration = Duration::from_secs(5);
/// Process lookups kept between ticks before the cache is dropped.
const PROC_CACHE_MAX: usize = 64;

impl OsWindow {
    /// Detection and alerts, once per timer wake-up. Only does anything in agent mode.
    pub fn tick(&mut self, now: Instant, alerts: &mut Vec<Alert>) {
        if !self.agent_mode {
            return;
        }
        if self.proc_cache.len() > PROC_CACHE_MAX {
            self.proc_cache.clear();
        }
        let mut changed = self.mark_active_seen();
        let ids: Vec<PaneId> = self.panes.keys().copied().collect();
        for id in ids {
            changed |= self.watch_pane(id, now);
            if let Some(alert) = self.alert_for(id, now) {
                alerts.push(alert);
            }
        }
        changed |= self.mark_active_seen();
        if now.duration_since(self.last_branch) >= BRANCH_INTERVAL {
            self.last_branch = now;
            changed |= self.refresh_projects();
        }
        changed |= self.watch_mic(now);
        changed |= self.age_clock(now);
        if changed {
            self.window.request_redraw();
        }
    }

    /// Marks the panes with a process on the microphone. Returns whether any mark changed.
    fn watch_mic(&mut self, now: Instant) -> bool {
        if crate::flatpak::is_flatpak() {
            return false;
        }
        let pids = crate::platform::mic_pids();
        let live = if pids.is_empty() {
            HashSet::new()
        } else {
            let shells: Vec<_> = self.panes.iter().map(|(id, p)| (p.shell_pid(), *id)).collect();
            mic::owners(&pids, &shells, crate::process::parent)
        };
        let mut changed = false;
        for (id, pane) in &mut self.panes {
            changed |= pane.mic.update(live.contains(id), now);
        }
        changed
    }

    /// True about once a second while a session's age is on show, so the sidebar's counters move.
    fn age_clock(&mut self, now: Instant) -> bool {
        if now.duration_since(self.last_clock) < Duration::from_secs(1) {
            return false;
        }
        let aged =
            self.session_panes().into_iter().any(|(_, _, id)| self.panes.get(&id).is_some_and(|p| p.agent.state != AgentState::Shell));
        if aged {
            self.last_clock = now;
        }
        aged
    }

    /// Updates what runs in a pane and types a restored session's resume command once the shell is ready.
    /// Returns whether the pane's agent state changed.
    fn watch_pane(&mut self, id: PaneId, now: Instant) -> bool {
        let Some(pane) = self.panes.get_mut(&id) else { return false };
        let mut changed = false;
        if let Some((pid, is_shell)) = pane.foreground() {
            let fg = if is_shell {
                Foreground::Shell
            } else {
                let info = self.proc_cache.entry(pid).or_insert_with(|| crate::process::info(pid));
                info.as_ref().and_then(|(name, argv)| agents::identify(name, argv)).map_or(Foreground::Program, Foreground::Agent)
            };
            changed |= pane.agent.on(Signal::Foreground(fg), now);
        }
        changed |= pane.agent.on(Signal::Tick, now);
        pane.note_session_start();
        let quiet = now.duration_since(pane.agent.last_output) >= PREFILL_QUIET;
        if pane.saw_output
            && quiet
            && let Some(text) = pane.prefill.take()
        {
            pane.write(text.into_bytes());
        }
        changed
    }

    /// The alert a pane's agent has due, unless you are looking right at it.
    fn alert_for(&mut self, id: PaneId, now: Instant) -> Option<Alert> {
        let seen = self.seen(id);
        let pane = self.panes.get_mut(&id)?;
        let state = pane.agent.take_alert(now)?;
        if seen {
            return None;
        }
        let title = pane.title.clone();
        Some(Alert { pane: id, state, source: self.alert_source(id), title })
    }

    /// A banner's title for a pane: its agent, and its workspace when there are several.
    pub fn alert_source(&self, id: PaneId) -> String {
        let agent = self.panes.get(&id).and_then(|p| p.agent.kind).map_or("purr", |k| k.label);
        let workspace = session_moves::workspace_of(&self.workspaces, id).map(|wi| &self.workspaces[wi]);
        match workspace {
            Some(ws) if self.workspaces.len() > 1 => format!("{agent} · {}", ws.name),
            _ => agent.to_string(),
        }
    }

    /// Clears the "done, not seen" mark of the pane you are looking at. Returns whether it had one.
    fn mark_active_seen(&mut self) -> bool {
        let Some(id) = self.active_pane_id().filter(|id| self.seen(*id)) else { return false };
        let Some(pane) = self.panes.get_mut(&id) else { return false };
        let had = pane.agent.unseen;
        pane.agent.mark_seen();
        had
    }

    /// Whether you are looking right at a pane: it is the active one in a focused window of the active app.
    pub fn seen(&self, id: PaneId) -> bool {
        self.active_pane_id() == Some(id) && self.focused && crate::platform::app_is_active()
    }

    /// The alert for a command that just ended in a pane, if it ran long and you weren't looking.
    /// Works with agent mode off, so it asks git for the branch rather than trusting `Workspace::branch`.
    pub fn command_finished(&self, id: PaneId, ended: &Ended) -> Option<CommandAlert> {
        let pane = self.panes.get(&id)?;
        let words: Vec<String> = ended.line.split_whitespace().map(String::from).collect();
        let by_name = words.first().is_some_and(|w| agents::identify(w, &words).is_some());
        let verdict =
            Verdict { ran: ended.ran, seen: self.seen(id), agent: pane.agent.kind.is_some() || by_name, alt_screen: ended.alt_screen };
        if !should_alert(&verdict) {
            return None;
        }
        let label = command_label(&ended.line)?;
        let ws = &self.workspaces[session_moves::workspace_of(&self.workspaces, id)?];
        let branch = agents::git_branch(&pane.cwd().unwrap_or_else(|| ws.root.clone()));
        let place = branch.map_or_else(|| ws.name.clone(), |b| format!("{} / {b}", ws.name));
        Some(CommandAlert { pane: id, label, exit: ended.exit, place })
    }

    /// Looks up each workspace's git branch, and its project for a workspace the user didn't name,
    /// from its active pane's folder. Returns whether any changed.
    fn refresh_projects(&mut self) -> bool {
        let mut changed = false;
        for wi in 0..self.workspaces.len() {
            let ws = &self.workspaces[wi];
            let active = ws.tabs.get(ws.active_tab).and_then(Tab::active_pane).and_then(|id| self.panes.get(&id));
            let dir = active.and_then(Pane::cwd).unwrap_or_else(|| ws.root.clone());
            let branch = agents::git_branch(&dir);
            let name = (!ws.named).then(|| agents::project_name(&dir)).filter(|n| *n != ws.name);
            let ws = &mut self.workspaces[wi];
            if branch != ws.branch {
                ws.branch = branch;
                changed = true;
            }
            if let Some(name) = name {
                ws.name = name;
                changed = true;
            }
        }
        changed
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
}
