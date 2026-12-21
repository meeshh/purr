//! What the app does for menu items, palette commands, window requests, the control socket and agent alerts.

use std::path::PathBuf;
use std::time::Instant;

use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::agents::{AgentState, Signal};
use crate::finished::CommandAlert;
use crate::git::worktree::Worktree;
use crate::ipc::Command;
use crate::palette::{MoveTarget, PaletteAction};
use crate::pane::PaneId;
use crate::window::{Alert, AppRequest, OsWindow, WorkspaceSpec};
use crate::{agents, bindings, config, menu, palette, platform, whats_new};

use super::App;

impl App {
    /// Runs a menu bar item in the focused window (or any window, if none has focus).
    pub(super) fn menu_command(&mut self, event_loop: &ActiveEventLoop, tag: usize) {
        let Some(command) = self.menu.as_ref().and_then(|m| m.commands.get(tag)).cloned() else { return };
        let focused = self.windows.iter().find(|(_, w)| w.is_focused()).map(|(id, _)| *id);
        let target = focused.or_else(|| self.windows.iter().find(|(_, w)| !w.is_quick()).map(|(id, _)| *id));
        match command {
            menu::MenuCommand::QuickTerminal => self.toggle_quick(event_loop),
            menu::MenuCommand::Website => platform::open_url(menu::WEBSITE),
            menu::MenuCommand::WhatsNew => platform::open_url(&whats_new::release_url(whats_new::VERSION)),
            menu::MenuCommand::Toggle(setting) => match setting {
                menu::Setting::AgentMode => self.set_agent_mode(!self.agent_mode),
                menu::Setting::AgentDefault => {
                    self.state.agent_default = !self.state.agent_default;
                    self.settings_changed();
                }
                menu::Setting::Sound => {
                    self.state.sound = !self.state.sound;
                    self.settings_changed();
                }
                menu::Setting::Banner => {
                    self.state.banner = !self.state.banner;
                    self.settings_changed();
                }
                menu::Setting::SecureKeyboard => {
                    self.state.secure_keyboard.0 = !self.state.secure_keyboard.0;
                    self.settings_changed();
                }
            },
            // With every window closed, only a new one makes sense.
            menu::MenuCommand::Action(bindings::Action::NewOsWindow) if target.is_none() => self.open_window(event_loop, None, None),
            menu::MenuCommand::Action(bindings::Action::Quit) if target.is_none() => event_loop.exit(),
            command => {
                let Some(id) = target else { return };
                match command {
                    menu::MenuCommand::Action(action) => {
                        let request = self.windows.get_mut(&id).and_then(|w| w.run_action(action, &mut self.spawner, &mut self.clipboard));
                        if let Some(request) = request {
                            self.handle_request(event_loop, id, request);
                        }
                    }
                    menu::MenuCommand::Palette(action) => self.apply_palette_action(event_loop, id, action),
                    menu::MenuCommand::Shortcuts => {
                        self.handle_request(event_loop, id, AppRequest::OpenPalette);
                        if let Some(w) = self.windows.get_mut(&id) {
                            w.set_palette_query("?");
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn palette_actions(&mut self) -> Vec<palette::Command> {
        let parked: Vec<(u64, String)> = if self.agent_mode {
            self.sync_state(false);
            self.state.workspaces.iter().filter(|w| w.window.is_none()).map(|w| (w.id, w.name.clone())).collect()
        } else {
            Vec::new()
        };
        let mut out = palette::snippet_commands(&crate::snippets::load());
        out.extend(palette::actions(self.agent_mode, &self.state, &parked));
        out.extend(self.update_command());
        out
    }

    pub(super) fn apply_palette_action(&mut self, event_loop: &ActiveEventLoop, id: WindowId, action: PaletteAction) {
        if self.quick_ignores(id, &action) {
            return;
        }
        match action {
            PaletteAction::ToggleQuickTerminal => return self.toggle_quick(event_loop),
            PaletteAction::Window(action) => {
                let request = self.windows.get_mut(&id).and_then(|w| w.run_action(action, &mut self.spawner, &mut self.clipboard));
                if let Some(request) = request {
                    self.handle_request(event_loop, id, request);
                }
                return;
            }
            // The window shows the shortcut list itself.
            PaletteAction::ShowShortcuts => return,
            PaletteAction::WhatsNew => {
                platform::open_url(&whats_new::release_url(whats_new::VERSION));
                return;
            }
            PaletteAction::Update => {
                self.update_clicked(event_loop);
                return;
            }
            PaletteAction::Snippet { text, run } => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.type_text(&text, run);
                }
                return;
            }
            PaletteAction::NewWorkspace => {
                if let Some(w) = self.windows.get_mut(&id) {
                    let root = w.active_cwd().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/"));
                    w.new_workspace(&mut self.spawner, WorkspaceSpec::plain(None, root));
                }
            }
            PaletteAction::AskAgentBranch => return self.ask_branch(id),
            PaletteAction::AgentWorkspace(branch) => return self.start_create(id, branch),
            PaletteAction::RemoveWorktree => return self.start_remove(id),
            PaletteAction::ForceRemoveWorktree(ws) => return self.remove_now(event_loop, ws, true),
            PaletteAction::Dismiss => return,
            PaletteAction::CloseWorkspace => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.close_workspace();
                }
            }
            PaletteAction::ToggleAgentMode => self.set_agent_mode(!self.agent_mode),
            PaletteAction::AgentDefault(on) => {
                self.state.agent_default = on;
                self.settings_changed();
            }
            PaletteAction::Sound(on) => {
                self.state.sound = on;
                self.settings_changed();
            }
            PaletteAction::Banner(on) => {
                self.state.banner = on;
                self.settings_changed();
            }
            PaletteAction::Reopen(ws) => {
                if !self.agent_mode || !self.reopen(id, ws) {
                    return;
                }
            }
            PaletteAction::ForgetScrollback => self.forget_scrollback(),
            PaletteAction::MoveSession { pane, to } => self.change_session(pane, Some(to)),
            PaletteAction::ShowSession(pane) => self.change_session(pane, None),
        }
        if self.agent_mode {
            self.saver.mark(Instant::now());
        }
    }

    /// Moves `pane` to `to`, or shows it when it is hidden and `to` is `None`, in the window that holds it.
    fn change_session(&mut self, pane: PaneId, to: Option<MoveTarget>) {
        let Some(w) = self.windows.values_mut().find(|w| w.has_pane(pane)) else { return };
        match to {
            Some(to) => w.move_session(&mut self.spawner, pane, to),
            None => w.show_session(pane),
        };
        w.window.request_redraw();
    }

    /// Reopens a parked workspace in window `id`; false when there was nothing to reopen.
    fn reopen(&mut self, id: WindowId, ws: u64) -> bool {
        let Some(pos) = self.state.workspaces.iter().position(|w| w.id == ws) else { return false };
        let saved = self.state.workspaces.remove(pos);
        if let Some(w) = self.windows.get_mut(&id)
            && !w.add_saved(&mut self.spawner, &saved)
        {
            self.state.workspaces.push(saved);
        }
        true
    }

    fn forget_scrollback(&mut self) {
        for pane in self.state.workspaces.iter_mut().flat_map(|w| &mut w.tabs).flat_map(|t| &mut t.panes) {
            pane.scrollback = None;
        }
        crate::scrollback::forget_all();
        self.save_now();
    }

    pub(super) fn handle_request(&mut self, event_loop: &ActiveEventLoop, id: WindowId, request: AppRequest) {
        match request {
            AppRequest::NewOsWindow(cwd) => self.open_window(event_loop, cwd, None),
            AppRequest::CloseOsWindow => self.close_window(event_loop, id),
            // `exiting` saves, with the panes' scrollback.
            AppRequest::Quit => event_loop.exit(),
            AppRequest::OpenPalette => {
                let entries: Vec<_> = self.windows.values().flat_map(OsWindow::palette_entries).collect();
                let actions = self.palette_actions();
                if let Some(w) = self.windows.get_mut(&id) {
                    w.open_palette(entries, actions);
                }
            }
            AppRequest::Jump(pane) => self.jump(pane),
            AppRequest::Review(pane) => {
                if let Some(w) = self.windows.values_mut().find(|w| w.has_pane(pane)) {
                    w.review_changes(pane, &self.spawner);
                    w.window.request_redraw();
                }
            }
            AppRequest::Palette(action) => self.apply_palette_action(event_loop, id, action),
            AppRequest::ToggleAgentMode => self.set_agent_mode(!self.agent_mode),
            AppRequest::Update => self.update_clicked(event_loop),
            AppRequest::Changed => {
                if self.agent_mode {
                    self.saver.mark(Instant::now());
                }
            }
        }
        self.collect_closed();
    }

    /// Brings the window holding `pane` forward with the pane focused.
    pub(super) fn jump(&mut self, pane: PaneId) {
        if let Some(w) = self.window_of(pane) {
            w.window.set_minimized(false);
            w.window.focus_window();
            w.jump_to(pane);
            w.window.request_redraw();
        }
    }

    /// The window holding `from_pane`, else the focused one, else any.
    fn target_window(&self, from_pane: Option<u64>) -> Option<WindowId> {
        let find = |pred: &dyn Fn(&OsWindow) -> bool| self.windows.iter().find(|(_, w)| !w.is_quick() && pred(w)).map(|(id, _)| *id);
        from_pane.and_then(|p| find(&|w| w.has_pane(p))).or_else(|| find(&OsWindow::is_focused)).or_else(|| find(&|_| true))
    }

    /// Opens a workspace for a control command and answers it.
    fn open_workspace(&mut self, from_pane: Option<u64>, spec: WorkspaceSpec) -> String {
        let Some(w) = self.target_window(from_pane).and_then(|id| self.windows.get_mut(&id)) else {
            return String::from("error\tno window");
        };
        if w.new_workspace(&mut self.spawner, spec) {
            self.saver.mark(Instant::now());
            String::from("ok")
        } else {
            String::from("error\tcould not start a shell")
        }
    }

    /// A command from the `purr` CLI or an agent's hook; the reply goes back over the socket.
    pub(super) fn control(&mut self, command: Command) -> String {
        let ok = String::from("ok");
        match command {
            Command::Agent(on) => {
                self.set_agent_mode(on);
                ok
            }
            Command::AgentDefault(on) => {
                self.state.agent_default = on;
                self.settings_changed();
                ok
            }
            Command::Sound(on) => {
                self.state.sound = on;
                self.settings_changed();
                ok
            }
            Command::Banner(on) => {
                self.state.banner = on;
                self.settings_changed();
                ok
            }
            Command::NewWorkspace { name, dir, from_pane } => {
                if !self.agent_mode {
                    return String::from("error\tagent mode is off: run `purr agent on`");
                }
                let name = Some(name).filter(|n| !n.is_empty());
                self.open_workspace(from_pane, WorkspaceSpec::plain(name, dir))
            }
            Command::AgentWorkspace { branch, dir, repo, base, agent, from_pane } => {
                if !self.agent_mode {
                    return String::from("error\tagent mode is off: run `purr agent on`");
                }
                if agents::by_key(&agent).is_none() {
                    return format!("error\tunknown agent {agent}");
                }
                let worktree = Worktree { path: dir.clone(), branch: branch.clone(), repo, base };
                self.open_workspace(
                    from_pane,
                    WorkspaceSpec { name: Some(branch), root: dir, prefill: Some(agent), worktree: Some(worktree) },
                )
            }
            Command::PaneList | Command::PaneRead { .. } | Command::PaneSend { .. } | Command::PaneState { .. } => {
                self.pane_command(command)
            }
            Command::Permission { .. } => ok,
            Command::Hook { pane, agent, event, session } => {
                let Some(w) = self.window_of(pane) else { return String::from("error\tno such pane") };
                if let Some(p) = w.pane_mut(pane) {
                    if p.agent.kind.is_none() {
                        p.agent.kind = agents::by_key(&agent);
                    }
                    p.agent.on(Signal::Hook(event, session), Instant::now());
                    p.note_session_start();
                }
                w.window.request_redraw();
                if self.agent_mode {
                    self.saver.mark(Instant::now());
                }
                ok
            }
        }
    }

    /// Plays and shows a long command's end, unless muted. The banner's text is purr's own plus the
    /// command's name (control characters stripped, length capped).
    pub(super) fn command_alert(&self, a: &CommandAlert) {
        if self.state.sound {
            platform::play_sound(a.sound());
        }
        if self.state.banner {
            platform::notify(&a.title(), &a.body(), a.pane);
        }
    }

    /// Plays and shows what `tick` collected, unless muted. The banner's title is
    /// purr's own (agent and workspace); the pane's title, which any program can set,
    /// only appears in the body, so it can't pose as a system message.
    pub(super) fn alert(&self, alert: &Alert) {
        let (sound, status) = match alert.state {
            AgentState::Waiting => ("Glass", "Waiting for you"),
            AgentState::Done => ("Pop", "Finished"),
            _ => return,
        };
        if self.state.sound {
            platform::play_sound(sound);
        }
        if self.state.banner {
            let title: String = alert.title.chars().filter(|c| !c.is_control()).take(config::TAB_TITLE_MAX_CHARS).collect();
            let body = if title.trim().is_empty() { status.to_string() } else { format!("{status}: {title}") };
            platform::notify(&alert.source, &body, alert.pane);
        }
    }
}
