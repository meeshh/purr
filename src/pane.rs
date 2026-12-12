//! One kitty "window": a shell in a PTY with its own terminal state.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use polling::{Event as PollEvent, PollMode, Poller};
use winit::event_loop::EventLoopProxy;

use crate::agents::Tracker;
use crate::config::SCROLLBACK_LINES;

pub type PaneId = u64;

/// What a pane runs: the user's shell, or lazygit in a tab of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Program {
    #[default]
    Shell,
    Lazygit,
    /// `git commit`, with the user's editor, in a tab that closes when git is done.
    GitCommit,
}

/// How to start a pane: where, with what extra environment, and what program.
pub struct Launch {
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
    pub program: Program,
}

#[derive(Debug)]
pub enum UserEvent {
    Term(PaneId, Event),
    Control(crate::ipc::Command, std::sync::mpsc::Sender<String>),
    /// OSC 9 / OSC 777 notification seen in a pane's output.
    Attention(PaneId),
    NotificationClicked(PaneId),
    /// A menu bar item was chosen; the tag indexes `menu::Built::commands`.
    Menu(usize),
    /// A git view's worker has news.
    GitWake,
}

/// Sends one pane's terminal events to the app's event loop.
#[derive(Clone)]
pub struct EventProxy {
    proxy: EventLoopProxy<UserEvent>,
    pane: PaneId,
}

impl EventProxy {
    pub fn new(proxy: EventLoopProxy<UserEvent>, pane: PaneId) -> Self {
        Self { proxy, pane }
    }
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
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

/// Spots OSC 9 and OSC 777;notify sequences in the raw PTY output. The state
/// survives reads that split a sequence in two.
#[derive(Default)]
struct OscScanner {
    state: ScanState,
    buf: [u8; 10],
    len: usize,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum ScanState {
    #[default]
    Ground,
    Esc,
    Osc,
}

/// What the start of an OSC body says about it.
#[derive(PartialEq)]
enum OscKind {
    Notification,
    Undecided,
    Other,
}

impl OscKind {
    /// OSC 9 is a notification unless it is OSC 9;4, a progress report; OSC 777 must say `notify`.
    fn of(body: &[u8]) -> Self {
        const PROGRESS: &[u8] = b"9;4;";
        const NOTIFY: &[u8] = b"777;notify";
        if body.starts_with(PROGRESS) {
            Self::Other
        } else if body.starts_with(b"9;") {
            if PROGRESS.starts_with(body) { Self::Undecided } else { Self::Notification }
        } else if body == NOTIFY {
            Self::Notification
        } else if NOTIFY.starts_with(body) || b"9;".starts_with(body) {
            Self::Undecided
        } else {
            Self::Other
        }
    }
}

impl OscScanner {
    /// Number of notification sequences that started in `bytes`.
    fn feed(&mut self, bytes: &[u8]) -> usize {
        bytes.iter().filter(|&&b| self.step(b)).count()
    }

    /// Advances by one byte. Returns true when that byte shows a notification has started.
    fn step(&mut self, b: u8) -> bool {
        match (self.state, b) {
            (_, 0x1b) => self.state = ScanState::Esc,
            (ScanState::Esc, b']') => {
                self.state = ScanState::Osc;
                self.len = 0;
            }
            (ScanState::Ground | ScanState::Esc, _) => self.state = ScanState::Ground,
            (ScanState::Osc, _) => return self.osc_byte(b),
        }
        false
    }

    fn osc_byte(&mut self, b: u8) -> bool {
        if b == 0x07 || self.len == self.buf.len() {
            self.state = ScanState::Ground;
            return false;
        }
        self.buf[self.len] = b;
        self.len += 1;
        match OscKind::of(&self.buf[..self.len]) {
            OscKind::Undecided => false,
            kind => {
                self.state = ScanState::Ground;
                kind == OscKind::Notification
            }
        }
    }
}

struct TapReader {
    file: File,
    scanner: OscScanner,
    proxy: EventLoopProxy<UserEvent>,
    pane: PaneId,
}

impl Read for TapReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        if self.scanner.feed(&buf[..n]) > 0 {
            let _ = self.proxy.send_event(UserEvent::Attention(self.pane));
        }
        Ok(n)
    }
}

/// The PTY, with a tap on what the shell prints.
struct TapPty {
    inner: tty::Pty,
    reader: TapReader,
}

impl EventedReadWrite for TapPty {
    type Reader = TapReader;
    type Writer = File;

    unsafe fn register(&mut self, poll: &Arc<Poller>, interest: PollEvent, mode: PollMode) -> std::io::Result<()> {
        // SAFETY: forwarded unchanged; our caller upholds `register`'s contract for the inner PTY.
        unsafe { self.inner.register(poll, interest, mode) }
    }

    fn reregister(&mut self, poll: &Arc<Poller>, interest: PollEvent, mode: PollMode) -> std::io::Result<()> {
        self.inner.reregister(poll, interest, mode)
    }

    fn deregister(&mut self, poll: &Arc<Poller>) -> std::io::Result<()> {
        self.inner.deregister(poll)
    }

    fn reader(&mut self) -> &mut TapReader {
        &mut self.reader
    }

    fn writer(&mut self) -> &mut File {
        self.inner.writer()
    }
}

impl EventedPty for TapPty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.inner.next_child_event()
    }
}

impl OnResize for TapPty {
    fn on_resize(&mut self, size: WindowSize) {
        self.inner.on_resize(size);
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
    size: WindowSize,
}

impl Pane {
    /// Starts the user's shell (or lazygit) for the pane that `listener` reports for.
    pub fn spawn(listener: EventProxy, size: WindowSize, launch: Launch) -> std::io::Result<Pane> {
        let Launch { cwd, mut env, program } = launch;
        let id = listener.pane;
        let config = Config { scrolling_history: SCROLLBACK_LINES, ..Config::default() };
        let grid = GridSize { cols: size.num_cols as usize, lines: size.num_lines as usize };
        let term = Arc::new(FairMutex::new(Term::new(config, &grid, listener.clone())));

        // Finder starts apps in `/`, so a window with no pane to inherit from opens in the home folder.
        let cwd = cwd.or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let shell = match program {
            Program::Lazygit => crate::lazygit::prepare(&mut env),
            Program::GitCommit => crate::editor_commit::prepare(&mut env),
            Program::Shell => None,
        };
        let title = match program {
            Program::Lazygit => "lazygit",
            Program::GitCommit => "git commit",
            Program::Shell => "purr",
        };
        let options = tty::Options { shell, working_directory: cwd, env, ..tty::Options::default() };
        let pty = tty::new(&options, size, id)?;
        let master_fd = pty.file().as_raw_fd();
        let shell_pid = pty.child().id();
        let reader = TapReader { file: pty.file().try_clone()?, scanner: OscScanner::default(), proxy: listener.proxy.clone(), pane: id };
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
            size,
        })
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
        self.size = size;
        let grid = GridSize { cols: size.num_cols as usize, lines: size.num_lines as usize };
        self.term.lock().resize(grid);
        let _ = self.sender.send(Msg::Resize(size));
    }

    pub fn cols(&self) -> usize {
        self.size.num_cols as usize
    }

    pub fn lines(&self) -> usize {
        self.size.num_lines as usize
    }

    /// The working directory of the program in the foreground, so new
    /// windows and tabs open where you are.
    pub fn cwd(&self) -> Option<PathBuf> {
        // SAFETY: `master_fd` is the PTY's open master, owned by the pane's event loop while the pane lives.
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        if pgid <= 0 {
            return None;
        }
        process_cwd(pgid)
    }

    /// The foreground process group of the PTY, and whether that is the shell itself.
    pub fn foreground(&self) -> Option<(libc::pid_t, bool)> {
        // SAFETY: as in `cwd`.
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        (pgid > 0).then_some((pgid, pgid as u32 == self.shell_pid))
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    // SAFETY: a plain C struct of integers and byte arrays, for which all zeroes is valid.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: `info` is writable and exactly `size` bytes long.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&raw mut info).cast::<libc::c_void>(), size) };
    if read != size {
        return None;
    }
    let bytes: &[u8] = bytemuck::cast_slice(info.pvi_cdir.vip_path.as_flattened());
    let path = std::ffi::CStr::from_bytes_until_nul(bytes).ok()?;
    let path = PathBuf::from(path.to_str().ok()?);
    path.is_dir().then_some(path)
}

/// The executable's basename and the arguments of a process.
pub fn process_info(pid: libc::pid_t) -> Option<(String, Vec<String>)> {
    let mut path = [0u8; 4096];
    // SAFETY: `path` is writable for the length passed.
    let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast::<libc::c_void>(), path.len() as u32) };
    if len <= 0 {
        return None;
    }
    let path = std::str::from_utf8(&path[..len as usize]).ok()?;
    let exe = path.rsplit('/').next().unwrap_or(path).to_string();

    // KERN_PROCARGS2: argc, the exec path, NUL padding, then argv and the environment.
    let mut size: libc::size_t = 0;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: with a null buffer, sysctl only writes the needed size into `size`.
    let rc = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &raw mut size, std::ptr::null_mut(), 0) };
    if rc != 0 || size < 4 {
        return Some((exe, Vec::new()));
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` is writable for `size` bytes, and sysctl writes back how many it used.
    let rc = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast::<libc::c_void>(), &raw mut size, std::ptr::null_mut(), 0) };
    if rc != 0 || size < 4 {
        return Some((exe, Vec::new()));
    }
    buf.truncate(size);
    Some((exe, parse_procargs(&buf)))
}

fn parse_procargs(buf: &[u8]) -> Vec<String> {
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
    let mut rest = &buf[4..];
    // Skip the exec path, then the padding after it.
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    rest = &rest[end..];
    let start = rest.iter().position(|&b| b != 0).unwrap_or(rest.len());
    rest = &rest[start..];
    rest.split(|&b| b == 0).take(argc).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_finds_osc_9_and_777() {
        let mut s = OscScanner::default();
        assert_eq!(s.feed(b"hi \x1b]9;done\x07"), 1);
        assert_eq!(s.feed(b"\x1b]777;notify;title;body\x1b\\"), 1);
        assert_eq!(s.feed(b"\x1b]9;4;1;50\x07"), 0);
        assert_eq!(s.feed(b"\x1b]0;title\x07\x1b[31mred"), 0);
        assert_eq!(s.feed(b"\x1b]777;other;x\x07"), 0);
    }

    #[test]
    fn scanner_survives_split_reads() {
        let mut s = OscScanner::default();
        let seq = b"x\x1b]777;notify;t;b\x07";
        let hits: usize = seq.chunks(1).map(|c| s.feed(c)).sum();
        assert_eq!(hits, 1);
        let mut s = OscScanner::default();
        assert_eq!(s.feed(b"\x1b"), 0);
        assert_eq!(s.feed(b"]9;4"), 0);
        assert_eq!(s.feed(b";1\x07"), 0);
        assert_eq!(s.feed(b"\x1b]9"), 0);
        assert_eq!(s.feed(b";hello"), 1);
    }

    #[test]
    fn procargs_parse() {
        let mut buf = 2i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/bin/node\0\0\0claude\0--x\0HOME=/\0");
        assert_eq!(parse_procargs(&buf), vec!["claude", "--x"]);
    }
}
