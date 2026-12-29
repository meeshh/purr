//! One kitty "window": a shell in a PTY with its own terminal state.

use std::borrow::Cow;
use std::collections::HashMap;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
use winit::event_loop::EventLoopProxy;

use crate::agents::Tracker;
use crate::config::{MARK_SLACK, SCROLLBACK_LINES};
use crate::graphics::SharedImages;
use crate::marks::SharedMarks;
use crate::tap::{Shared, SharedCwd, TapPty, TapReader};

pub type PaneId = u64;

/// What a pane runs: the user's shell, or `git commit` in a tab of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Program {
    #[default]
    Shell,
    /// `git commit`, with the user's editor, in a tab that closes when git is done.
    GitCommit,
}

/// How to start a pane: where, with what extra environment, and what program.
pub struct Launch {
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
    pub program: Program,
    /// Saved scrollback, sanitized, fed to the terminal before the shell starts.
    pub history: Option<Vec<u8>>,
    /// Where purr's shell integration files are (`None`: off, or not a shell); see `shell_integration`.
    pub integration: Option<PathBuf>,
}

#[derive(Debug)]
pub enum UserEvent {
    Term(PaneId, Event),
    Control(crate::ipc::Command, std::sync::mpsc::Sender<String>),
    /// OSC 9 / OSC 777 notification seen in a pane's output.
    Attention(PaneId),
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no notifications yet"))]
    NotificationClicked(PaneId),
    /// A permission banner was answered (`None`: dismissed or opened). The id is the request's.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no notifications yet"))]
    PermissionAnswer(u64, Option<crate::permission::Decision>),
    /// A menu bar item was chosen; the tag indexes `menu::Built::commands`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no menu bar yet"))]
    Menu(usize),
    /// A command ended (`133;D`) in a pane whose shell was seen to start it (`133;C`).
    CommandEnd(PaneId, crate::finished::Ended),
    /// A git view's worker has news.
    GitWake,
    /// The quick terminal's global hotkey was pressed.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no quick terminal yet"))]
    QuickTerminal,
    /// The updater has news.
    Update(crate::update::Event),
    /// A git worktree job (create, check, remove, merged scan) finished.
    Worktree(crate::app::WorktreeDone),
}

/// Sends one pane's terminal events to the app's event loop.
#[derive(Clone)]
pub struct EventProxy {
    pub(crate) proxy: EventLoopProxy<UserEvent>,
    pub(crate) pane: PaneId,
    /// Set when the terminal reports it has parsed what it was given (`Wakeup`); the PTY tap
    /// waits for it before recording a prompt mark.
    pub(crate) parsed: Arc<AtomicBool>,
}

impl EventProxy {
    pub fn new(proxy: EventLoopProxy<UserEvent>, pane: PaneId) -> Self {
        Self { proxy, pane, parsed: Arc::new(AtomicBool::new(false)) }
    }
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        if matches!(event, Event::Wakeup) {
            self.parsed.store(true, Ordering::Release);
        }
        let _ = self.proxy.send_event(UserEvent::Term(self.pane, event));
    }
}

pub struct GridSize {
    pub cols: usize,
    pub lines: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub struct Pane {
    pub id: PaneId,
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    sender: EventLoopSender,
    master_fd: RawFd,
    shell_pid: u32,
    pub title: String,
    pub bell: bool,
    pub agent: Tracker,
    /// Text typed into the shell once it has printed its prompt (session restore).
    pub prefill: Option<String>,
    pub saw_output: bool,
    pub program: Program,
    /// OSC 133 prompt marks. Lock order: `term`, then this.
    pub marks: SharedMarks,
    /// Images shown with the kitty graphics protocol. Lock order: `term`, `marks`, then this.
    pub images: SharedImages,
    /// The folder the shell last reported with OSC 7.
    reported_cwd: SharedCwd,
    size: WindowSize,
    /// Whether a process in this pane is recording from the microphone, for the ☎ mark.
    pub mic: crate::mic::Hold,
}

impl Pane {
    /// Starts the user's shell (or `git commit`) for the pane that `listener` reports for.
    pub fn spawn(listener: EventProxy, size: WindowSize, launch: Launch) -> std::io::Result<Pane> {
        let Launch { cwd, mut env, program, history, integration } = launch;
        let id = listener.pane;
        let config = Config { scrolling_history: SCROLLBACK_LINES + MARK_SLACK, ..Config::default() };
        let grid = GridSize { cols: size.num_cols as usize, lines: size.num_lines as usize };
        let term = Arc::new(FairMutex::new(Term::new(config, &grid, listener.clone())));
        if let Some(bytes) = history {
            Processor::<StdSyncHandler>::new().advance(&mut *term.lock(), &bytes);
        }

        // Finder starts apps in `/`, so a window with no pane to inherit from opens in the home folder.
        let cwd = cwd.or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let shell = match program {
            Program::GitCommit => crate::editor_commit::prepare(&mut env),
            // In a Flatpak the shell runs on the host, through `flatpak-spawn`; zsh and bash load purr's marks.
            Program::Shell => crate::shell_integration::shell_command(integration.as_deref(), cwd.as_deref(), &mut env),
        };
        let title = match program {
            Program::GitCommit => "git commit",
            Program::Shell => "purr",
        };
        let options = tty::Options { shell, working_directory: cwd, env, ..tty::Options::default() };
        let pty = tty::new(&options, size, id)?;
        let master_fd = pty.file().as_raw_fd();
        let shell_pid = pty.child().id();
        let shared = Shared::default();
        let (marks, reported_cwd, images) = (shared.marks.clone(), shared.cwd.clone(), shared.images.clone());
        images.lock().unwrap_or_else(PoisonError::into_inner).set_cell(u32::from(size.cell_width), u32::from(size.cell_height));
        let reader = TapReader::new(pty.file().try_clone()?, &listener, term.clone(), shared)?;
        let pty = TapPty { inner: pty, reader };

        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();

        Ok(Pane {
            id,
            term,
            sender,
            master_fd,
            shell_pid,
            title: String::from(title),
            bell: false,
            agent: Tracker::new(Instant::now()),
            prefill: None,
            saw_output: false,
            program,
            marks,
            images,
            reported_cwd,
            size,
            mic: Default::default(),
        })
    }

    /// The process id of the pane's shell.
    pub fn shell_pid(&self) -> libc::pid_t {
        self.shell_pid as libc::pid_t
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.sender.send(Msg::Input(bytes));
        }
    }

    pub fn resize(&mut self, size: WindowSize) {
        if (size.num_cols, size.num_lines, size.cell_width, size.cell_height)
            == (self.size.num_cols, self.size.num_lines, self.size.cell_width, self.size.cell_height)
        {
            return;
        }
        let cols_changed = size.num_cols != self.size.num_cols;
        self.size = size;
        self.images.lock().unwrap_or_else(PoisonError::into_inner).set_cell(u32::from(size.cell_width), u32::from(size.cell_height));
        let grid = GridSize { cols: size.num_cols as usize, lines: size.num_lines as usize };
        let mut term = self.term.lock();
        term.resize(grid);
        let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        if cols_changed {
            // Reflow moves lines, and with them the marks' places.
            marks.clear();
        }
        if !term.mode().contains(TermMode::ALT_SCREEN) {
            // Growing the height pulls lines back out of the history; that is not a lost line.
            marks.rebase(term.grid().history_size());
        }
        drop((marks, term));
        let _ = self.sender.send(Msg::Resize(size));
    }

    pub fn cols(&self) -> usize {
        self.size.num_cols as usize
    }

    pub fn lines(&self) -> usize {
        self.size.num_lines as usize
    }

    /// Records the commit the folder is at when an agent session starts, for reviewing what it changed.
    pub fn note_session_start(&mut self) {
        if self.agent.take_start() {
            self.agent.base = self.cwd().and_then(|d| crate::git::head_commit(&d));
        }
    }

    /// The working directory of the program in the foreground, so new
    /// windows and tabs open where you are. Where the process can't be looked up (a Flatpak's
    /// host shell), the folder the shell reported with OSC 7.
    pub fn cwd(&self) -> Option<PathBuf> {
        self.process_cwd().or_else(|| self.reported_cwd.lock().unwrap_or_else(PoisonError::into_inner).clone().filter(|p| p.is_dir()))
    }

    fn process_cwd(&self) -> Option<PathBuf> {
        if crate::flatpak::is_flatpak() {
            return None;
        }
        // SAFETY: `master_fd` is the PTY's open master, owned by the pane's event loop while the pane lives.
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        if pgid <= 0 {
            return None;
        }
        crate::process::cwd(pgid)
    }

    /// The foreground process group of the PTY, and whether that is the shell itself. `None` in a
    /// Flatpak: the host's pids are outside the sandbox's pid namespace.
    pub fn foreground(&self) -> Option<(libc::pid_t, bool)> {
        if crate::flatpak::is_flatpak() {
            return None;
        }
        // SAFETY: as in `cwd`.
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        (pgid > 0).then_some((pgid, pgid as u32 == self.shell_pid))
    }

    /// Whether the PTY is in canonical mode with echo off: a program is asking for a password.
    pub fn at_password_prompt(&self) -> bool {
        // SAFETY: an all-zero `termios` is a valid value of a plain C struct.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: as in `cwd`, and `t` is a valid, writable termios.
        let rc = unsafe { libc::tcgetattr(self.master_fd, &raw mut t) };
        rc == 0 && crate::secure_input::at_password_prompt(t.c_lflag)
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}
