//! The application: its OS windows, saved state, settings and menu bar.

mod commands;
mod events;
mod panes;
mod permissions;
mod quick;
mod update;
mod worktrees;

pub use worktrees::WorktreeDone;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::gpu::Gpu;
use crate::pane::{PaneId, UserEvent};
use crate::secure_input::{self, SecureInput};
use crate::state::{Saver, State};
use crate::window::{Clipboard, OsWindow, Spawner};
use crate::{menu, platform, state, whats_new, window};

/// How often agent mode wakes up to look at the panes.
const TICK: Duration = Duration::from_millis(500);
/// Even if nothing else changed, agent mode saves its workspaces this often (cwds drift).
const PERIODIC_SAVE: Duration = Duration::from_secs(30);

pub struct App {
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
    /// The version to announce once a window exists (set after an update).
    pending_notice: Option<String>,
    updater: crate::update::Updater,
    /// Whether to open the new purr once this one has exited (the user chose Restart).
    relaunch: bool,
    /// When agent mode last looked for merged worktrees.
    last_merged_check: Instant,
    /// Whether such a look is still running.
    merged_busy: Arc<AtomicBool>,
    /// Permission requests waiting on a banner's answer.
    permissions: crate::permission::Requests,
    /// macOS secure keyboard entry, on at password prompts.
    secure: SecureInput<platform::Carbon>,
    /// Whether the quit-time save (with scrollback) already ran.
    quit_saved: bool,
    /// The quick terminal, once it has slid in for the first time.
    quick: Option<quick::Quick>,
}

/// The scrollback keys a saved workspace refers to.
fn workspace_keys(ws: &state::SavedWorkspace) -> impl Iterator<Item = String> + '_ {
    ws.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.scrollback.clone())
}

/// Writes each pane's output (from `snapshot`) to its file in `scrollback/` and records the key.
fn store_histories(state: &mut State) {
    for ws in &mut state.workspaces {
        for (i, tab) in ws.tabs.iter_mut().enumerate() {
            for (j, pane) in tab.panes.iter_mut().enumerate() {
                let Some(text) = pane.history.take() else { continue };
                let key = format!("{}-{i}-{j}", ws.id);
                match crate::scrollback::write(&key, &text) {
                    Ok(()) => pane.scrollback = Some(key),
                    Err(e) => eprintln!("[purr] could not save scrollback {key}: {e}"),
                }
            }
        }
    }
}

/// Decides whether this launch follows an update, and records the running version in the state file.
fn check_version(state: &mut State, had_state: bool) -> Option<String> {
    let notice = whats_new::whats_new(state.last_seen_version.as_deref(), had_state, whats_new::VERSION);
    if state.last_seen_version.as_deref() != Some(whats_new::VERSION) {
        state.last_seen_version = Some(whats_new::VERSION.to_string());
        if let Err(e) = state::save(state) {
            eprintln!("[purr] could not save state: {e}");
        }
    }
    notice
}

/// Writes the files zsh and bash load; `None` (marks off in purr's own panes) if that fails.
fn install_shell_integration() -> Option<PathBuf> {
    let dir = crate::shell_integration::dir()?;
    match crate::shell_integration::install(&dir) {
        Ok(()) => Some(dir),
        Err(e) => {
            eprintln!("[purr] could not write shell integration: {e}");
            None
        }
    }
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>, socket: PathBuf) -> Self {
        let had_state = state::exists();
        let mut state = state::load();
        let pending_notice = check_version(&mut state, had_state);
        let shell_integration = if state.shell_integration.0 { install_shell_integration() } else { None };
        let spawner =
            Spawner { proxy, next_id: 0, socket: socket.clone(), next_workspace: state.next_workspace_id.max(1), shell_integration };
        let mut updater = crate::update::Updater::new(state.update_check.0);
        updater.start_check(&spawner.proxy, std::time::SystemTime::now());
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
            pending_notice,
            updater,
            relaunch: false,
            // The first look comes at once, so restored worktrees show their state.
            last_merged_check: Instant::now().checked_sub(worktrees::MERGED_INTERVAL).unwrap_or_else(Instant::now),
            merged_busy: Arc::new(AtomicBool::new(false)),
            permissions: crate::permission::Requests::default(),
            secure: SecureInput::new(platform::Carbon),
            quit_saved: false,
            quick: None,
        }
    }

    /// Whether the loop wakes every `TICK`: agent mode, a save waiting, or a focused window (for secure input).
    fn wants_tick(&self) -> bool {
        self.agent_mode || self.saver.is_dirty() || self.windows.values().any(OsWindow::is_focused)
    }

    /// Turns secure input on or off, and shows the 🔒 in the focused window while it is on.
    fn update_secure_input(&mut self) {
        let prompt = self.windows.values().any(OsWindow::wants_secure_input);
        self.secure.set(secure_input::wanted(platform::app_is_active(), [self.state.secure_keyboard.0, prompt]));
        let on = self.secure.is_on();
        for w in self.windows.values_mut() {
            let focused = w.is_focused();
            w.set_secure_lock(on && focused);
        }
    }

    /// Drops notices that ran out and returns when the next one will.
    fn notice_wake(&mut self, now: Instant) -> Option<Instant> {
        self.windows
            .values_mut()
            .filter_map(|w| {
                w.expire_notice(now);
                w.notice_deadline()
            })
            .min()
    }

    /// An empty `OsWindow` on `window`, starting the GPU with the first one.
    fn blank_window(&mut self, window: Arc<Window>) -> OsWindow {
        let surface = if let Some(gpu) = &self.gpu {
            gpu.instance.create_surface(window.clone()).expect("create surface")
        } else {
            let (gpu, surface) = Gpu::new(window.clone());
            self.gpu = Some(gpu);
            surface
        };
        let mut blank = OsWindow::new(window, self.gpu.as_ref().expect("gpu"), surface);
        blank.ligatures = state::On(self.state.ligatures.0 && cfg!(target_os = "macos"));
        blank
    }

    /// The windows other than the quick terminal, which never keeps purr alive.
    fn normal_windows(&self) -> usize {
        self.windows.values().filter(|w| !w.is_quick()).count()
    }

    /// Opens a window: with `saved` workspaces restored into it, or a fresh one.
    fn open_window(&mut self, event_loop: &ActiveEventLoop, cwd: Option<PathBuf>, saved: Option<(u32, &[state::SavedWorkspace])>) {
        let Some(window) = window::create(event_loop, window::window_attributes()) else { return };
        let blank = self.blank_window(window);
        let made = match saved {
            Some((_, list)) => blank.with_saved(&mut self.spawner, list),
            None => blank.with_shell(&mut self.spawner, cwd),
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
                self.push_badge();
                if self.agent_mode {
                    self.saver.mark(Instant::now());
                }
            }
            None if self.normal_windows() == 0 && saved.is_none() => event_loop.exit(),
            None => {}
        }
    }

    fn close_window(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        if self.close_quick(id) {
            return;
        }
        // The last window going is the app quitting: keep the panes' scrollback.
        let last = self.normal_windows() == 1 && self.windows.contains_key(&id);
        if last {
            self.save_for_quit();
        }
        // Park the window's workspaces in the state before it goes.
        if self.agent_mode {
            self.sync_state(false);
        }
        self.windows.remove(&id);
        if self.agent_mode {
            self.sync_state(false);
            self.saver.mark(Instant::now());
        }
        if self.normal_windows() == 0 {
            if last && self.agent_mode {
                // Park the workspaces, as closing the last window always has; the scrollback keys stay.
                self.write_state();
            }
            event_loop.exit();
        }
    }

    fn window_of(&mut self, pane: PaneId) -> Option<&mut OsWindow> {
        self.windows.values_mut().find(|w| w.has_pane(pane))
    }

    // ---- state ----------------------------------------------------------

    /// Brings the saved workspaces up to date with the windows. Workspaces no window shows are parked.
    /// With `history`, the panes' scrollback comes along (only on the way out).
    fn sync_state(&mut self, history: bool) {
        let mut closed = HashSet::new();
        let mut live = Vec::new();
        for w in self.windows.values_mut() {
            closed.extend(w.closed_workspaces.drain(..));
            live.extend(w.snapshot(history));
        }
        crate::scrollback::forget(self.state.workspaces.iter().filter(|w| closed.contains(&w.id)).flat_map(workspace_keys));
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
                crate::scrollback::forget(self.state.workspaces.iter().filter(|s| s.id == id).flat_map(workspace_keys));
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
            self.sync_state(false);
        }
        self.write_state();
    }

    /// Writes state.toml as it is, then deletes the scrollback files it no longer refers to.
    fn write_state(&mut self) {
        match state::save(&self.state) {
            Ok(()) => crate::scrollback::prune(&state::history_keys(&self.state)),
            Err(e) => eprintln!("[purr] could not save state: {e}"),
        }
        self.saver.clear();
    }

    /// The last save before purr exits: agent mode keeps each pane's scrollback for the next launch.
    fn save_for_quit(&mut self) {
        if !self.agent_mode || self.quit_saved {
            return;
        }
        self.quit_saved = true;
        self.sync_state(true);
        store_histories(&mut self.state);
        self.write_state();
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
            self.sync_state(false);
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
                menu::Setting::SecureKeyboard => self.state.secure_keyboard.0,
            };
            platform::set_menu_checked(*tag, on);
        }
    }

    // ---- requests -----------------------------------------------------
}
