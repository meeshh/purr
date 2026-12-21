//! The event loop's callbacks: windows, keyboard and mouse, timers, and what the terminals report.

use std::sync::PoisonError;
use std::time::{Instant, SystemTime};

use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::Rgb;
use winit::application::ApplicationHandler;
use winit::event::{Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

use crate::agents::Signal;
use crate::graphics::Timeline;
use crate::ipc::Command;
use crate::pane::{PaneId, UserEvent};
use crate::window::{AppRequest, OsWindow};
use crate::{config, marks, menu, platform};

use super::{App, PERIODIC_SAVE, TICK};

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.menu.is_none() {
            let built = menu::build();
            let checkable: Vec<usize> = built.checks.iter().map(|(tag, _)| *tag).collect();
            platform::install_menu(&built.menus, &checkable, self.spawner.proxy.clone());
            self.menu = Some(built);
            self.register_quick_key();
            self.refresh_menu();
        }
        if !self.windows.is_empty() {
            return;
        }
        if self.agent_mode {
            let mut slots: Vec<u32> = self.state.workspaces.iter().filter_map(|w| w.window).collect();
            slots.sort_unstable();
            slots.dedup();
            for slot in slots {
                let saved: Vec<_> = self.state.workspaces.iter().filter(|w| w.window == Some(slot)).cloned().collect();
                self.open_window(event_loop, None, Some((slot, saved.as_slice())));
            }
        }
        if self.windows.is_empty() {
            self.open_window(event_loop, None, None);
        }
        if let Some(version) = self.pending_notice.take() {
            let target =
                self.windows.iter().find(|(_, w)| w.is_focused()).map(|(id, _)| *id).or_else(|| self.windows.keys().next().copied());
            if let Some(w) = target.and_then(|id| self.windows.get_mut(&id)) {
                w.show_notice(&version, Instant::now());
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.agent_mode {
            let mut alerts = Vec::new();
            for w in self.windows.values_mut() {
                w.tick(now, &mut alerts);
            }
            for alert in &alerts {
                self.alert(alert);
            }
            self.collect_closed();
            self.expire_permissions(now);
            self.merged_tick(now);
            if now.duration_since(self.last_periodic) >= PERIODIC_SAVE {
                self.last_periodic = now;
                self.saver.mark(now);
            }
        }
        if self.saver.due(now) {
            self.save_now();
        }
        let wall = SystemTime::now();
        self.check_for_update(wall);
        self.update_secure_input();
        let tick = self.wants_tick().then_some(now + TICK);
        match [tick, self.notice_wake(now), self.updater.next_wake(now, wall)].into_iter().flatten().min() {
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.secure.set(false);
        if self.agent_mode {
            self.save_for_quit();
        }
        let _ = std::fs::remove_file(&self.socket);
        if self.relaunch {
            crate::update::relaunch_after_exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(gpu) = self.gpu.as_ref() else { return };
        let Some(win) = self.windows.get_mut(&id) else { return };
        if !matches!(event, WindowEvent::RedrawRequested) {
            win.view_changed();
        }
        let lost_focus = matches!(event, WindowEvent::Focused(false));
        let request = match event {
            WindowEvent::CloseRequested => Some(AppRequest::CloseOsWindow),
            WindowEvent::RedrawRequested => {
                win.render(gpu);
                None
            }
            WindowEvent::Resized(_) => {
                win.resized(gpu);
                None
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                win.rescale(gpu);
                None
            }
            WindowEvent::Focused(focused) => {
                win.focus_changed(focused);
                None
            }
            WindowEvent::ModifiersChanged(m) => {
                win.modifiers_changed(m.state());
                None
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => win.key(event, &mut self.spawner, &mut self.clipboard),
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                win.ime_preedit(&text);
                None
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                win.ime_commit(text);
                None
            }
            WindowEvent::CursorMoved { position, .. } => {
                win.cursor_moved(position);
                None
            }
            WindowEvent::MouseInput { state, button, .. } => win.mouse_input(state, button),
            WindowEvent::DroppedFile(path) => {
                win.file_dropped(&path);
                None
            }
            WindowEvent::MouseWheel { delta, .. } => {
                win.wheel(delta);
                None
            }
            _ => None,
        };
        if lost_focus {
            self.quick_focus_lost(id);
        }
        if let Some(request) = request {
            self.handle_request(event_loop, id, request);
        }
        if self.windows.get(&id).is_some_and(OsWindow::is_empty) {
            self.close_window(event_loop, id);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        // A terminal's own events change only its pane; anything else may change how any pane looks.
        if !matches!(event, UserEvent::Term(..)) {
            self.windows.values_mut().for_each(OsWindow::view_changed);
        }
        match event {
            UserEvent::Term(pane_id, event) => self.term_event(event_loop, pane_id, event),
            UserEvent::Control(cmd @ Command::Permission { .. }, reply) => self.permission_request(cmd, reply),
            UserEvent::PermissionAnswer(id, d) => self.permission_answer(id, d),
            UserEvent::Control(command, reply) => {
                let answer = self.control(command);
                let _ = reply.send(answer);
            }
            UserEvent::Attention(pane_id) => {
                if let Some(pane) = self.window_of(pane_id).and_then(|w| w.pane_mut(pane_id)) {
                    pane.agent.on(Signal::Notify, Instant::now());
                }
            }
            UserEvent::CommandEnd(pane_id, ended) => {
                let alert = self.window_of(pane_id).and_then(|w| w.command_finished(pane_id, &ended));
                if let Some(alert) = alert {
                    self.command_alert(&alert);
                }
            }
            UserEvent::NotificationClicked(pane_id) => self.jump(pane_id),
            UserEvent::Menu(tag) => self.menu_command(event_loop, tag),
            UserEvent::QuickTerminal => self.toggle_quick(event_loop),
            UserEvent::Update(e) => self.update_event(e),
            UserEvent::Worktree(done) => self.worktree_event(event_loop, done),
            UserEvent::GitWake => {
                for w in self.windows.values_mut() {
                    if w.poll_git() {
                        w.window.request_redraw();
                    }
                }
            }
        }
        self.collect_closed();
        self.refresh_menu();
    }
}

impl App {
    fn term_event(&mut self, event_loop: &ActiveEventLoop, pane_id: PaneId, event: TermEvent) {
        let Some(win) = self.window_of(pane_id) else { return };
        win.pane_changed(pane_id);
        // OSC 52: reads are refused, so a program can't quietly pull what you copied
        // elsewhere. Writes are taken only from the pane you are typing in, so output
        // in a background pane (a remote host, a file being printed) can't swap the
        // clipboard for a command you are about to paste.
        if let TermEvent::ClipboardStore(_, text) = event {
            if win.has_keyboard(pane_id) && text.len() <= config::OSC52_MAX_BYTES {
                self.clipboard.set(text);
            }
            return;
        }
        match event {
            TermEvent::Wakeup => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.saw_output = true;
                    let mut term = pane.term.lock();
                    let mut marks = pane.marks.lock().unwrap_or_else(PoisonError::into_inner);
                    marks::sync(&mut marks, &mut term);
                    let alt = term.mode().contains(TermMode::ALT_SCREEN);
                    let timeline = Timeline { trimmed: marks.trimmed(), epoch: marks.epoch(), alt };
                    pane.images.lock().unwrap_or_else(PoisonError::into_inner).sync(timeline);
                    drop((marks, term));
                    pane.agent.on(Signal::Output, Instant::now());
                }
                win.window.request_redraw();
            }
            TermEvent::MouseCursorDirty | TermEvent::CursorBlinkingChange => win.window.request_redraw(),
            TermEvent::Title(title) => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.title = title;
                    pane.agent.on(Signal::Title, Instant::now());
                }
                win.update_title();
                win.window.request_redraw();
            }
            TermEvent::ResetTitle => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.title = String::from("purr");
                }
                win.update_title();
                win.window.request_redraw();
            }
            TermEvent::Bell => win.bell(pane_id),
            TermEvent::PtyWrite(text) => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.write(text.into_bytes());
                }
            }
            TermEvent::ColorRequest(index, reply) => {
                let c = win.color_for(pane_id, index);
                let answer = reply(Rgb { r: c[0], g: c[1], b: c[2] });
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.write(answer.into_bytes());
                }
            }
            TermEvent::TextAreaSizeRequest(reply) => {
                if let Some(size) = win.text_area_size(pane_id) {
                    let answer = reply(size);
                    if let Some(pane) = win.pane_mut(pane_id) {
                        pane.write(answer.into_bytes());
                    }
                }
            }
            TermEvent::Exit | TermEvent::ChildExit(_) => {
                win.remove_pane(pane_id);
                if win.is_empty() {
                    let id = win.id();
                    self.close_window(event_loop, id);
                }
            }
            _ => {}
        }
    }
}
