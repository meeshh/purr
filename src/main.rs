//! purr: a small terminal for macOS with kitty's tabs, windows and layouts.

mod agents;
mod bindings;
mod cli;
mod config;
mod files;
mod glyphs;
mod gpu;
mod input;
mod ipc;
mod layout;
mod macos;
mod menu;
mod palette;
mod pane;
mod state;
mod window;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::vte::ansi::Rgb;
use winit::application::ApplicationHandler;
use winit::event::{Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::macos::EventLoopBuilderExtMacOS;
use winit::window::WindowId;

use agents::{AgentState, Signal};
use gpu::Gpu;
use ipc::Command;
use palette::PaletteAction;
use pane::{PaneId, UserEvent};
use state::{Saver, State};
use window::{Alert, AppRequest, Clipboard, OsWindow, Spawner};

/// How often agent mode wakes up to look at the panes.
const TICK: Duration = Duration::from_millis(500);
/// Even if nothing else changed, agent mode saves its workspaces this often (cwds drift).
const PERIODIC_SAVE: Duration = Duration::from_secs(30);

struct App {
    gpu: Option<Gpu>,
    windows: HashMap<WindowId, OsWindow>,
    spawner: Spawner,
    clipboard: Clipboard,
    state: State,
    saver: Saver,
    agent_mode: bool,
    socket: PathBuf,
    next_slot: u32,
    last_periodic: Instant,
    /// The menu bar's commands by tag, and which tags show a setting's checkmark.
    menu: Option<menu::Built>,
}

impl App {
    fn new(proxy: EventLoopProxy<UserEvent>, socket: PathBuf) -> Self {
        let state = state::load();
        let spawner = Spawner { proxy, next_id: 0, socket: socket.clone(), next_workspace: state.next_workspace_id.max(1) };
        App {
            gpu: None,
            windows: HashMap::new(),
            spawner,
            clipboard: Clipboard::new(),
            agent_mode: state.agent_default,
            state,
            saver: Saver::default(),
            socket,
            next_slot: 0,
            last_periodic: Instant::now(),
            menu: None,
        }
    }

    /// Opens a window: with `saved` workspaces restored into it, or a fresh one.
    fn open_window(&mut self, event_loop: &ActiveEventLoop, cwd: Option<PathBuf>, saved: Option<(u32, &[state::SavedWorkspace])>) {
        let Some(window) = window::create(event_loop) else { return };
        let surface = if let Some(gpu) = &self.gpu {
            gpu.instance.create_surface(window.clone()).expect("create surface")
        } else {
            let (gpu, surface) = Gpu::new(window.clone());
            self.gpu = Some(gpu);
            surface
        };
        let gpu = self.gpu.as_ref().expect("gpu");
        let made = match saved {
            Some((_, list)) => OsWindow::restore(window, gpu, surface, &mut self.spawner, list),
            None => OsWindow::new(window, gpu, surface, &mut self.spawner, cwd),
        };
        match made {
            Some(mut w) => {
                w.slot = match saved {
                    Some((slot, _)) => slot,
                    None => self.next_slot,
                };
                self.next_slot = self.next_slot.max(w.slot + 1);
                w.set_agent_mode(self.agent_mode);
                #[cfg(debug_assertions)]
                if saved.is_none() {
                    w.demo(&mut self.spawner, &mut self.clipboard);
                }
                w.relayout();
                self.windows.insert(w.id(), w);
                if self.agent_mode {
                    self.saver.mark(Instant::now());
                }
            }
            None if self.windows.is_empty() && saved.is_none() => event_loop.exit(),
            None => {}
        }
    }

    fn close_window(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        // Park the window's workspaces in the state before it goes.
        if self.agent_mode {
            self.sync_state();
        }
        self.windows.remove(&id);
        if self.agent_mode {
            self.sync_state();
            self.saver.mark(Instant::now());
        }
        if self.windows.is_empty() {
            event_loop.exit();
        }
    }

    fn window_of(&mut self, pane: PaneId) -> Option<&mut OsWindow> {
        self.windows.values_mut().find(|w| w.has_pane(pane))
    }

    // ---- state ----------------------------------------------------------

    /// Brings the saved workspaces up to date with the windows. Workspaces no window shows are parked.
    fn sync_state(&mut self) {
        let mut closed = HashSet::new();
        let mut live = Vec::new();
        for w in self.windows.values_mut() {
            closed.extend(w.closed_workspaces.drain(..));
            live.extend(w.snapshot());
        }
        let live_ids: HashSet<u64> = live.iter().map(|w| w.id).collect();
        self.state.workspaces.retain(|w| !closed.contains(&w.id) && !live_ids.contains(&w.id));
        for w in &mut self.state.workspaces {
            w.window = None;
        }
        live.sort_by_key(|w| (w.window, w.id));
        self.state.workspaces.extend(live);
        self.state.next_workspace_id = self.state.next_workspace_id.max(self.spawner.next_workspace);
    }

    /// Forgets workspaces that closed. Only agent mode keeps workspaces in the state.
    fn collect_closed(&mut self) {
        let mut any = false;
        for w in self.windows.values_mut() {
            for id in w.closed_workspaces.drain(..) {
                self.state.workspaces.retain(|s| s.id != id);
                any = true;
            }
        }
        if any && self.agent_mode {
            self.saver.mark(Instant::now());
        }
    }

    /// Writes state.toml now. Normal mode leaves the saved workspaces as they were.
    fn save_now(&mut self) {
        if self.agent_mode {
            self.sync_state();
        }
        if let Err(e) = state::save(&self.state) {
            eprintln!("[purr] could not save state: {e}");
        }
        self.saver.clear();
    }

    fn set_agent_mode(&mut self, on: bool) {
        if self.agent_mode == on {
            return;
        }
        if !on {
            self.save_now();
        }
        self.agent_mode = on;
        for w in self.windows.values_mut() {
            w.set_agent_mode(on);
        }
        if on {
            // Workspaces saved by an earlier run that weren't restored become parked.
            self.sync_state();
            self.saver.mark(Instant::now());
        }
        self.refresh_menu();
    }

    /// Saves a change to the settings straight away.
    fn settings_changed(&mut self) {
        self.save_now();
        self.refresh_menu();
    }

    /// Puts the menu bar's checkmarks in line with the settings.
    fn refresh_menu(&self) {
        let Some(built) = &self.menu else { return };
        for (tag, setting) in &built.checks {
            let on = match setting {
                menu::Setting::AgentMode => self.agent_mode,
                menu::Setting::AgentDefault => self.state.agent_default,
                menu::Setting::Sound => self.state.sound,
                menu::Setting::Banner => self.state.banner,
            };
            macos::set_menu_checked(*tag, on);
        }
    }

    /// Runs a menu bar item in the focused window (or any window, if none has focus).
    fn menu_command(&mut self, event_loop: &ActiveEventLoop, tag: usize) {
        let Some(command) = self.menu.as_ref().and_then(|m| m.commands.get(tag)).cloned() else { return };
        let target = self.windows.iter().find(|(_, w)| w.is_focused()).map(|(id, _)| *id).or_else(|| self.windows.keys().next().copied());
        match command {
            menu::MenuCommand::Website => macos::open_url(menu::WEBSITE),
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

    fn palette_actions(&mut self) -> Vec<palette::Command> {
        let parked: Vec<(u64, String)> = if self.agent_mode {
            self.sync_state();
            self.state.workspaces.iter().filter(|w| w.window.is_none()).map(|w| (w.id, w.name.clone())).collect()
        } else {
            Vec::new()
        };
        palette::actions(self.agent_mode, self.state.agent_default, self.state.sound, self.state.banner, &parked)
    }

    fn apply_palette_action(&mut self, event_loop: &ActiveEventLoop, id: WindowId, action: PaletteAction) {
        match action {
            PaletteAction::Window(action) => {
                let request = self.windows.get_mut(&id).and_then(|w| w.run_action(action, &mut self.spawner, &mut self.clipboard));
                if let Some(request) = request {
                    self.handle_request(event_loop, id, request);
                }
                return;
            }
            // The window shows the shortcut list itself.
            PaletteAction::ShowShortcuts => return,
            PaletteAction::NewWorkspace => {
                if let Some(w) = self.windows.get_mut(&id) {
                    let root = w.active_cwd().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/"));
                    let name = root.file_name().map_or_else(|| String::from("workspace"), |n| n.to_string_lossy().into_owned());
                    w.new_workspace(&mut self.spawner, name, root);
                }
            }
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
                if !self.agent_mode {
                    return;
                }
                let Some(pos) = self.state.workspaces.iter().position(|w| w.id == ws) else { return };
                let saved = self.state.workspaces.remove(pos);
                if let Some(w) = self.windows.get_mut(&id)
                    && !w.add_saved(&mut self.spawner, &saved)
                {
                    self.state.workspaces.push(saved);
                }
            }
        }
        if self.agent_mode {
            self.saver.mark(Instant::now());
        }
    }

    // ---- requests -----------------------------------------------------

    fn handle_request(&mut self, event_loop: &ActiveEventLoop, id: WindowId, request: AppRequest) {
        match request {
            AppRequest::NewOsWindow(cwd) => self.open_window(event_loop, cwd, None),
            AppRequest::CloseOsWindow => self.close_window(event_loop, id),
            AppRequest::Quit => {
                if self.agent_mode {
                    self.save_now();
                }
                event_loop.exit();
            }
            AppRequest::OpenPalette => {
                let entries: Vec<_> = self.windows.values().flat_map(OsWindow::palette_entries).collect();
                let actions = self.palette_actions();
                if let Some(w) = self.windows.get_mut(&id) {
                    w.open_palette(entries, actions);
                }
            }
            AppRequest::Jump(pane) => self.jump(pane),
            AppRequest::Palette(action) => self.apply_palette_action(event_loop, id, action),
            AppRequest::ToggleAgentMode => self.set_agent_mode(!self.agent_mode),
            AppRequest::Changed => {
                if self.agent_mode {
                    self.saver.mark(Instant::now());
                }
            }
        }
        self.collect_closed();
    }

    /// Brings the window holding `pane` forward with the pane focused.
    fn jump(&mut self, pane: PaneId) {
        if let Some(w) = self.window_of(pane) {
            w.window.set_minimized(false);
            w.window.focus_window();
            w.jump_to(pane);
            w.window.request_redraw();
        }
    }

    /// A command from the `purr` CLI or an agent's hook; the reply goes back over the socket.
    fn control(&mut self, command: Command) -> String {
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
                let target = from_pane.and_then(|p| self.windows.iter().find(|(_, w)| w.has_pane(p)).map(|(id, _)| *id));
                let target = target
                    .or_else(|| self.windows.iter().find(|(_, w)| w.is_focused()).map(|(id, _)| *id))
                    .or_else(|| self.windows.keys().next().copied());
                let Some(w) = target.and_then(|id| self.windows.get_mut(&id)) else { return String::from("error\tno window") };
                let name = if name.is_empty() {
                    dir.file_name().map_or_else(|| String::from("workspace"), |n| n.to_string_lossy().into_owned())
                } else {
                    name
                };
                if w.new_workspace(&mut self.spawner, name, dir) {
                    self.saver.mark(Instant::now());
                    ok
                } else {
                    String::from("error\tcould not start a shell")
                }
            }
            Command::Hook { pane, agent, event, session } => {
                let Some(w) = self.window_of(pane) else { return String::from("error\tno such pane") };
                if let Some(p) = w.pane_mut(pane) {
                    if p.agent.kind.is_none() {
                        p.agent.kind = agents::by_key(&agent);
                    }
                    p.agent.on(Signal::Hook(event, session), Instant::now());
                }
                w.window.request_redraw();
                if self.agent_mode {
                    self.saver.mark(Instant::now());
                }
                ok
            }
        }
    }

    /// Plays and shows what `tick` collected, unless muted. The banner's title is
    /// purr's own (agent and workspace); the pane's title, which any program can set,
    /// only appears in the body, so it can't pose as a system message.
    fn alert(&self, alert: &Alert) {
        let (sound, status) = match alert.state {
            AgentState::Waiting => ("Glass", "Waiting for you"),
            AgentState::Done => ("Pop", "Finished"),
            _ => return,
        };
        if self.state.sound {
            macos::play_sound(sound);
        }
        if self.state.banner {
            let title: String = alert.title.chars().filter(|c| !c.is_control()).take(config::TAB_TITLE_MAX_CHARS).collect();
            let body = if title.trim().is_empty() { status.to_string() } else { format!("{status}: {title}") };
            macos::notify(&alert.source, &body, alert.pane);
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.menu.is_none() {
            let built = menu::build();
            let checkable: Vec<usize> = built.checks.iter().map(|(tag, _)| *tag).collect();
            macos::install_menu(&built.menus, &checkable, self.spawner.proxy.clone());
            self.menu = Some(built);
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
            if now.duration_since(self.last_periodic) >= PERIODIC_SAVE {
                self.last_periodic = now;
                self.saver.mark(now);
            }
        }
        if self.saver.due(now) {
            self.save_now();
        }
        if self.agent_mode || self.saver.is_dirty() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + TICK));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if self.agent_mode {
            self.save_now();
        }
        let _ = std::fs::remove_file(&self.socket);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(gpu) = self.gpu.as_ref() else { return };
        let Some(win) = self.windows.get_mut(&id) else { return };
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
            WindowEvent::MouseInput { state, button, .. } => {
                win.mouse_input(state, button);
                None
            }
            WindowEvent::MouseWheel { delta, .. } => {
                win.wheel(delta);
                None
            }
            _ => None,
        };
        if let Some(request) = request {
            self.handle_request(event_loop, id, request);
        }
        if self.windows.get(&id).is_some_and(OsWindow::is_empty) {
            self.close_window(event_loop, id);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Term(pane_id, event) => self.term_event(event_loop, pane_id, event),
            UserEvent::Control(command, reply) => {
                let answer = self.control(command);
                let _ = reply.send(answer);
            }
            UserEvent::Attention(pane_id) => {
                if let Some(pane) = self.window_of(pane_id).and_then(|w| w.pane_mut(pane_id)) {
                    pane.agent.on(Signal::Notify, Instant::now());
                }
            }
            UserEvent::NotificationClicked(pane_id) => self.jump(pane_id),
            UserEvent::Menu(tag) => self.menu_command(event_loop, tag),
        }
        self.collect_closed();
        self.refresh_menu();
    }
}

impl App {
    fn term_event(&mut self, event_loop: &ActiveEventLoop, pane_id: PaneId, event: TermEvent) {
        let Some(win) = self.window_of(pane_id) else { return };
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

/// kitty runs the account's login shell, not whatever `$SHELL` we inherited.
fn use_account_shell() {
    // SAFETY: getpwuid returns null or a pointer to a static record whose `pw_shell` is null or a C
    // string; it's read before any other passwd call could overwrite it.
    let shell = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_shell.is_null() {
            return;
        }
        std::ffi::CStr::from_ptr((*pw).pw_shell).to_string_lossy().into_owned()
    };
    if std::path::Path::new(&shell).exists() {
        // SAFETY: called first thing in `main`, before any other thread exists.
        unsafe { std::env::set_var("SHELL", shell) };
    }
}

fn main() {
    // `purr agent on`, `purr hooks install …` and friends run here and exit; anything else starts the GUI.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    use_account_shell();
    // Sets TERM and COLORTERM for the shells we start.
    alacritty_terminal::tty::setup_env();
    // purr installs its own menu bar once the app is running (menu.rs).
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    builder.with_default_menu(false);
    // Debug builds: `PURR_BACKGROUND=1` starts without taking focus, so a test run can't
    // catch keystrokes meant for another app.
    #[cfg(debug_assertions)]
    if std::env::var_os("PURR_BACKGROUND").is_some() {
        builder.with_activate_ignoring_other_apps(false);
    }
    let event_loop = builder.build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let socket = ipc::socket_path();
    ipc::serve(socket.clone(), event_loop.create_proxy());
    macos::init_notifications(event_loop.create_proxy());
    let mut app = App::new(event_loop.create_proxy(), socket);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("[purr] {e}");
    }
}
