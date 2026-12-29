//! Moving, detaching and hiding sessions as the user sees it: the pickers and the sessions panel's rows.

use std::time::Instant;

use crate::agents::{self, AgentState};
use crate::bindings::Action;
use crate::config::{self, theme, theme::Rgb};
use crate::palette::{Command, MoveTarget, PaletteAction};
use crate::pane::{Pane, PaneId};

use super::chrome::PanelRow;
use super::session_moves::{self, is_stray};
use super::sidebar::SidebarHit;
use super::{OsWindow, Spawner};

/// The state's word in the panel and the pickers, and its colour.
fn state_word(state: AgentState) -> (&'static str, Rgb) {
    match state {
        AgentState::Shell => ("shell", theme::dim(theme::FOREGROUND)),
        AgentState::Working => ("working", config::AGENT_WORKING),
        AgentState::Waiting => ("waiting", config::AGENT_WAITING),
        AgentState::Done => ("done", config::AGENT_DONE),
    }
}

/// The mark after a row's note while a process in the pane has the microphone on.
fn mic_mark(p: &Pane) -> &'static str {
    if p.mic.shown { " ☎" } else { "" }
}

/// What the panel calls a pane: the agent's session label while it runs, else the agent's name, else the title.
fn pane_label(p: &Pane) -> String {
    match p.agent.kind {
        Some(k) if p.agent.state != AgentState::Shell => agents::session_label(k, &p.title),
        Some(k) => k.label.to_string(),
        None => p.title.clone(),
    }
}

impl OsWindow {
    /// The keys' side of moving, detaching, hiding and showing.
    pub(super) fn arrange_sessions(&mut self, action: Action, spawner: &mut Spawner) {
        if action == Action::ShowHidden {
            return self.ask_show_hidden();
        }
        let Some(id) = self.active_pane_id() else { return };
        match action {
            Action::MoveSession if self.agent_mode => self.ask_move_session(id),
            Action::DetachSession if self.agent_mode => {
                self.detach_session(spawner, id);
            }
            Action::HideSession => {
                self.hide_session(id);
            }
            _ => {}
        }
    }

    /// Asks which workspace `pane` goes to: the other workspaces, Stray and a new one.
    pub(super) fn ask_move_session(&mut self, pane: PaneId) {
        let here = session_moves::workspace_of(&self.workspaces, pane);
        let mut choices = Vec::new();
        for (i, ws) in self.workspaces.iter().enumerate().filter(|(i, _)| Some(*i) != here) {
            let to = MoveTarget::Workspace(ws.id);
            choices.push(Command::new(format!("Workspace {}: {}", i + 1, ws.name), PaletteAction::MoveSession { pane, to }));
        }
        if !here.is_some_and(|i| is_stray(&self.workspaces[i])) {
            choices.push(Command::new("Stray", PaletteAction::MoveSession { pane, to: MoveTarget::Stray }));
        }
        choices.push(Command::new("New workspace…", PaletteAction::MoveSession { pane, to: MoveTarget::New }));
        self.confirm("Move session to…".into(), choices);
    }

    /// Shows the hidden session, or asks which one when there are several.
    pub(super) fn ask_show_hidden(&mut self) {
        let hidden = self.hidden_panes();
        match hidden.as_slice() {
            [] => {}
            [(_, id)] => {
                self.show_session(*id);
            }
            _ => {
                let choices = hidden.iter().filter_map(|(_, id)| self.show_choice(*id)).collect();
                self.confirm("Show hidden session…".into(), choices);
            }
        }
    }

    /// "claude · waiting · title", the picker's row for a hidden session.
    fn show_choice(&self, id: PaneId) -> Option<Command> {
        let p = self.panes.get(&id)?;
        let name = p.agent.kind.map_or("shell", |k| k.label);
        let (word, _) = state_word(p.agent.state);
        Some(Command::new(format!("{name} · {word} · {}", p.title), PaletteAction::ShowSession(id)))
    }

    /// The hidden panes the sessions panel lists: the active workspace's, and other workspaces' running agents.
    pub(super) fn listed_hidden(&self) -> Vec<(usize, PaneId)> {
        let running = |id: &PaneId| self.panes.get(id).is_some_and(|p| p.agent.state != AgentState::Shell);
        self.hidden_panes().into_iter().filter(|(wi, id)| *wi == self.active_ws || running(id)).collect()
    }

    /// The sessions panel's rows: the listed panes, then the hidden ones, dimmed.
    pub(super) fn session_panel_rows(&self) -> Vec<PanelRow> {
        let active = self.active_pane_id();
        let panes = self.session_panes();
        let hidden = self.listed_hidden();
        // Once other workspaces' agents are listed, say which workspace each row is in.
        let several = panes.iter().map(|(wi, _, _)| wi).chain(hidden.iter().map(|(wi, _)| wi)).any(|wi| *wi != self.active_ws);
        let mut rows: Vec<PanelRow> = panes.into_iter().filter_map(|(wi, t, id)| self.session_row((wi, t, id), several, active)).collect();
        rows.extend(hidden.into_iter().filter_map(|(wi, id)| self.hidden_row(wi, id, several)));
        rows
    }

    /// The row of the pane `id` in tab `t` of workspace `wi`.
    fn session_row(&self, (wi, t, id): (usize, usize, PaneId), several: bool, active: Option<PaneId>) -> Option<PanelRow> {
        let p = self.panes.get(&id)?;
        let label = pane_label(p);
        let (word, note_color) = state_word(p.agent.state);
        let note = if p.agent.state == AgentState::Shell {
            format!("{word}{}", mic_mark(p))
        } else {
            let age = agents::compact_duration(Instant::now().saturating_duration_since(p.agent.since));
            let mark = if p.agent.unseen { " ●" } else { "" };
            format!("{word} {age}{mark}{}", mic_mark(p))
        };
        let text = if several { format!("{}:{} {label}", self.workspaces[wi].name, t + 1) } else { format!("{} {label}", t + 1) };
        Some(PanelRow {
            hit: SidebarHit::Pane(id),
            text,
            note,
            note_color,
            current: Some(id) == active,
            workspace: Some(wi),
            branch: None,
            dim: false,
        })
    }

    /// The dimmed row of a hidden pane.
    fn hidden_row(&self, wi: usize, id: PaneId, several: bool) -> Option<PanelRow> {
        let p = self.panes.get(&id)?;
        let label = pane_label(p);
        let text = if several { format!("{}:· {label}", self.workspaces[wi].name) } else { format!("· {label}") };
        let note = format!("{}{}", if p.agent.unseen { "hidden ●" } else { "hidden" }, mic_mark(p));
        let note_color = theme::dim(theme::FOREGROUND);
        Some(PanelRow { hit: SidebarHit::Pane(id), text, note, note_color, current: false, workspace: Some(wi), branch: None, dim: true })
    }
}
