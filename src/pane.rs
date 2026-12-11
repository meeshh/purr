//! One kitty "window": a shell in a PTY with its own terminal state.

use std::borrow::Cow;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty;
use winit::event_loop::EventLoopProxy;

use crate::config::SCROLLBACK_LINES;

pub type PaneId = u64;

#[derive(Debug)]
pub enum UserEvent {
    Term(PaneId, Event),
}

#[derive(Clone)]
pub struct EventProxy {
    proxy: EventLoopProxy<UserEvent>,
    pane: PaneId,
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

pub struct Pane {
    pub id: PaneId,
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    sender: EventLoopSender,
    master_fd: RawFd,
    pub title: String,
    pub bell: bool,
    size: WindowSize,
}

impl Pane {
    pub fn spawn(id: PaneId, proxy: EventLoopProxy<UserEvent>, size: WindowSize, cwd: Option<PathBuf>) -> std::io::Result<Pane> {
        let listener = EventProxy { proxy, pane: id };
        let config = Config { scrolling_history: SCROLLBACK_LINES, ..Config::default() };
        let grid = GridSize { cols: size.num_cols as usize, lines: size.num_lines as usize };
        let term = Arc::new(FairMutex::new(Term::new(config, &grid, listener.clone())));

        // Finder starts apps in `/`, so a window with no pane to inherit from opens in the home folder.
        let cwd = cwd.or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let options = tty::Options { working_directory: cwd, ..tty::Options::default() };
        let pty = tty::new(&options, size, id)?;
        let master_fd = pty.file().as_raw_fd();

        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();

        Ok(Pane { id, term, sender, master_fd, title: String::from("purr"), bell: false, size })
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
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        if pgid <= 0 {
            return None;
        }
        process_cwd(pgid)
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut libc::c_void, size)
    };
    if read != size {
        return None;
    }
    let path = unsafe { std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char) };
    let path = PathBuf::from(path.to_str().ok()?);
    path.is_dir().then_some(path)
}
