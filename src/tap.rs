//! A tap on the PTY's output: it spots notifications, and cuts the stream at each OSC 133 prompt
//! mark so the mark can be recorded at the cursor where the terminal has parsed everything
//! before it and nothing after it.
//!
//! The terminal's event loop reads and parses in a loop, holding the terminal's lock. To get
//! the parsed state at a mark, `read` returns the bytes up to the mark and keeps the rest back
//! (`leftover`) until the loop reports (`parsed`, set when the event proxy sees `Wakeup`) that
//! it has parsed them, which it does when it has run out of bytes to read. The next `read`,
//! now outside that loop's lock, records the mark. A socket pair registered with the poller
//! wakes the loop for that next `read` when the PTY itself has nothing more to say.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, OnResize, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use polling::{Event as PollEvent, PollMode, Poller};

use crate::finished::Run;
use crate::graphics::{Cursor, GraphicsTap, Images, Outcome, PlaceRequest, SharedImages};
use crate::marks::{self, AbsPoint, Marks, SharedMarks};
use crate::osc::{Mark, OscScanner, Step};
use crate::pane::{EventProxy, PaneId, UserEvent};

/// How long a mark waits for the terminal to parse the bytes before it, before it is dropped.
const PARSE_WAIT: Duration = Duration::from_millis(50);

/// The last folder the shell reported with OSC 7.
pub type SharedCwd = Arc<Mutex<Option<PathBuf>>>;

/// What the tap fills in and the pane reads.
#[derive(Clone)]
pub struct Shared {
    pub marks: SharedMarks,
    pub cwd: SharedCwd,
    pub images: SharedImages,
}

impl Default for Shared {
    fn default() -> Self {
        Self { marks: Marks::shared(), cwd: SharedCwd::default(), images: Images::shared() }
    }
}

pub struct TapReader {
    file: File,
    scanner: OscScanner,
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
    pane: PaneId,
    term: Arc<FairMutex<Term<EventProxy>>>,
    marks: SharedMarks,
    cwd: SharedCwd,
    /// Set by the event proxy when the terminal has parsed what it was given.
    parsed: Arc<AtomicBool>,
    /// Bytes read after a mark, handed out once the mark is recorded.
    leftover: Vec<u8>,
    /// A mark or image cut out of the stream, and when, waiting for `parsed`.
    pending: Option<(Cut, Instant)>,
    gfx: GraphicsTap,
    /// Registered with the poller; readable while there is something left for `read` to do.
    wake: (UnixStream, UnixStream),
    woken: bool,
}

impl TapReader {
    pub fn new(file: File, listener: &EventProxy, term: Arc<FairMutex<Term<EventProxy>>>, shared: Shared) -> std::io::Result<Self> {
        let wake = UnixStream::pair()?;
        wake.0.set_nonblocking(true)?;
        wake.1.set_nonblocking(true)?;
        Ok(Self {
            file,
            scanner: OscScanner::default(),
            proxy: listener.proxy.clone(),
            pane: listener.pane,
            term,
            marks: shared.marks,
            cwd: shared.cwd,
            parsed: listener.parsed.clone(),
            leftover: Vec::new(),
            pending: None,
            gfx: GraphicsTap::new(shared.images),
            wake,
            woken: false,
        })
    }

    /// Whether a pending mark may be left behind: false while the terminal is still parsing.
    fn settle_pending(&mut self) -> bool {
        let Some((cut, since)) = self.pending.take() else { return true };
        if self.parsed.load(Ordering::Acquire) {
            match cut {
                Cut::Mark(mark) => self.capture(mark, since),
                Cut::Place(request) => self.capture_place(request),
            }
            true
        } else if since.elapsed() < PARSE_WAIT {
            self.pending = Some((cut, since));
            false
        } else {
            true
        }
    }

    /// Records `mark`, cut out of the stream at `now`, at the cursor. Called with no terminal lock
    /// held by this thread's loop.
    fn capture(&self, mark: Mark, now: Instant) {
        // `lock_unfair`, not `lock`: the event loop holds a lease that `lock` would wait for.
        let mut term = self.term.lock_unfair();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        marks::sync(&mut marks, &mut term);
        let history = term.grid().history_size();
        let cursor = term.grid().cursor.point;
        let at = AbsPoint { line: marks.abs(history, cursor.line.0), col: cursor.column.0 };
        marks.record(mark, at);
        match mark {
            Mark::Output => {
                let line = marks.take_input().map(|from| command_line(&term, &marks, from)).unwrap_or_default();
                marks.start_run(Run { since: now, line, alt_screen: false });
            }
            Mark::End(exit) => {
                if let Some(ended) = marks.end_run(now, exit) {
                    let _ = self.proxy.send_event(UserEvent::CommandEnd(self.pane, ended));
                }
            }
            Mark::Prompt | Mark::Input => {}
        }
    }

    /// Hands out leftover bytes first, then reads the PTY.
    fn fill(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.leftover.is_empty() { self.file.read(buf) } else { Ok(take_leftover(&mut self.leftover, buf)) }
    }

    /// Keeps one byte in the wake socket while there is a pending mark or leftover bytes.
    fn update_wake(&mut self) {
        let want = self.pending.is_some() || !self.leftover.is_empty();
        if want == self.woken {
            return;
        }
        if want {
            let _ = (&self.wake.1).write(&[1]);
        } else {
            let _ = (&self.wake.0).read(&mut [0; 8]);
        }
        self.woken = want;
    }

    fn read_chunk(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !self.settle_pending() {
            return Err(ErrorKind::WouldBlock.into());
        }
        let n = self.fill(buf)?;
        let scan = scan_chunk(&mut self.scanner, &mut self.gfx, &buf[..n]);
        if scan.notifications > 0 {
            let _ = self.proxy.send_event(UserEvent::Attention(self.pane));
        }
        if let Some(path) = scan.cwd {
            *self.cwd.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
        }
        for reply in scan.replies {
            self.reply(reply);
        }
        let Some((cut, end)) = scan.cut else { return Ok(n) };
        stash_after_mark(&mut self.leftover, &buf[end..n]);
        self.pending = Some((cut, Instant::now()));
        self.parsed.store(false, Ordering::Release);
        Ok(end)
    }

    /// Writes `reply` to the shell, through the pane's event handler.
    fn reply(&self, reply: String) {
        let _ = self.proxy.send_event(UserEvent::Term(self.pane, Event::PtyWrite(reply)));
    }

    /// Places an image at the cursor, once the terminal has parsed everything before it, and
    /// queues the cursor movement that steps past it ahead of the bytes still to come.
    fn capture_place(&mut self, request: PlaceRequest) {
        let placed = {
            let mut term = self.term.lock_unfair();
            let alt = term.mode().contains(TermMode::ALT_SCREEN);
            let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            marks::sync(&mut marks, &mut term);
            let cursor = term.grid().cursor.point;
            let line = if alt { i64::from(cursor.line.0) } else { marks.abs(term.grid().history_size(), cursor.line.0) as i64 };
            self.gfx.place(request, Cursor { line, col: cursor.column.0, alt })
        };
        if let Some(reply) = placed.reply {
            self.reply(reply);
        }
        if let Some(moved) = placed.moved {
            stash_after_mark(&mut self.leftover, &moved);
        }
    }
}

/// Where a chunk is cut: at a prompt mark, or after an image's APC, for the cursor it lands at.
enum Cut {
    Mark(Mark),
    Place(PlaceRequest),
}

/// What `scan_chunk` found in a chunk.
#[derive(Default)]
struct ChunkScan {
    notifications: usize,
    cwd: Option<PathBuf>,
    /// Answers to graphics commands that need no cursor.
    replies: Vec<String>,
    /// The first mark or image placement, and the index just past its terminator.
    cut: Option<(Cut, usize)>,
}

/// Steps every byte through the OSC and graphics scanners, stopping after the first cut.
fn scan_chunk(osc: &mut OscScanner, gfx: &mut GraphicsTap, bytes: &[u8]) -> ChunkScan {
    let mut scan = ChunkScan::default();
    for (i, &b) in bytes.iter().enumerate() {
        match gfx.step(b) {
            Some(Outcome::Reply(reply)) => scan.replies.push(reply),
            Some(Outcome::Place(request)) => {
                scan.cut = Some((Cut::Place(request), i + 1));
                break;
            }
            None => {}
        }
        match osc.step(b) {
            Step::Nothing => {}
            Step::Notification => scan.notifications += 1,
            Step::Cwd(path) => scan.cwd = Some(path),
            Step::Mark(mark) => {
                scan.cut = Some((Cut::Mark(mark), i + 1));
                break;
            }
        }
    }
    scan
}

impl Read for TapReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let result = self.read_chunk(buf);
        self.update_wake();
        result
    }
}

/// The text on the line of `from`, from its column to the end: the command line as typed.
fn command_line<T>(term: &Term<T>, marks: &Marks, from: AbsPoint) -> String {
    let history = term.grid().history_size();
    let in_grid = |line: &i32| *line >= -(history as i32) && *line < term.screen_lines() as i32;
    let Some(line) = marks.grid_line(history, from.line).filter(in_grid) else { return String::new() };
    let row = &term.grid()[Line(line)];
    (from.col..term.columns())
        .map(|col| &row[Column(col)])
        .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
        .map(|cell| cell.c)
        .collect()
}

/// Moves as many leftover bytes as fit into `buf` and returns how many.
fn take_leftover(leftover: &mut Vec<u8>, buf: &mut [u8]) -> usize {
    let n = leftover.len().min(buf.len());
    buf[..n].copy_from_slice(&leftover[..n]);
    leftover.drain(..n);
    n
}

/// Puts the bytes that followed a mark back in front of what is still left over.
fn stash_after_mark(leftover: &mut Vec<u8>, after: &[u8]) {
    leftover.splice(0..0, after.iter().copied());
}

/// The PTY, with a tap on what the shell prints.
pub struct TapPty {
    pub inner: tty::Pty,
    pub reader: TapReader,
}

impl EventedReadWrite for TapPty {
    type Reader = TapReader;
    type Writer = File;

    unsafe fn register(&mut self, poll: &Arc<Poller>, interest: PollEvent, mode: PollMode) -> std::io::Result<()> {
        // SAFETY: forwarded unchanged; our caller upholds `register`'s contract for the inner PTY.
        unsafe { self.inner.register(poll, interest, mode)? };
        // SAFETY: the wake socket is deregistered (in `deregister`) before the reader that owns it drops.
        // The event loop polls its PTY with `Event::readable(0)`, which is `PTY_READ_WRITE_TOKEN`; the wake socket
        // takes the same key, so its events reach `pty_read`.
        unsafe { poll.add_with_mode(&self.reader.wake.0, PollEvent::readable(interest.key), mode) }
    }

    fn reregister(&mut self, poll: &Arc<Poller>, interest: PollEvent, mode: PollMode) -> std::io::Result<()> {
        self.inner.reregister(poll, interest, mode)?;
        poll.modify_with_mode(&self.reader.wake.0, PollEvent::readable(interest.key), mode)
    }

    fn deregister(&mut self, poll: &Arc<Poller>) -> std::io::Result<()> {
        // Always, so the socket is out of the poller before it can drop.
        let wake = poll.delete(&self.reader.wake.0);
        self.inner.deregister(poll)?;
        wake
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What `read_chunk` does with a chunk, without a terminal: the bytes handed out, and the
    /// leftover afterwards.
    fn step(scanner: &mut OscScanner, leftover: &mut Vec<u8>, input: &[u8], size: usize) -> (Vec<u8>, Option<Mark>) {
        let mut buf = vec![0; size];
        let n = if leftover.is_empty() {
            let n = input.len().min(size);
            buf[..n].copy_from_slice(&input[..n]);
            n
        } else {
            take_leftover(leftover, &mut buf)
        };
        let scan = scanner.feed(&buf[..n]);
        let end = scan.mark.map_or(n, |(_, end)| end);
        stash_after_mark(leftover, &buf[end..n]);
        (buf[..end].to_vec(), scan.mark.map(|(m, _)| m))
    }

    #[test]
    fn cuts_at_each_mark_and_loses_nothing() {
        let input = b"ab\x1b]133;A\x07cd\x1b]133;C\x07ef";
        let mut scanner = OscScanner::default();
        let mut leftover = Vec::new();
        let (first, mark) = step(&mut scanner, &mut leftover, input, 64);
        assert_eq!((first.as_slice(), mark), (&b"ab\x1b]133;A\x07"[..], Some(Mark::Prompt)));
        assert_eq!(leftover, b"cd\x1b]133;C\x07ef");
        let (second, mark) = step(&mut scanner, &mut leftover, &[], 64);
        assert_eq!((second.as_slice(), mark), (&b"cd\x1b]133;C\x07"[..], Some(Mark::Output)));
        let (third, mark) = step(&mut scanner, &mut leftover, &[], 64);
        assert_eq!((third.as_slice(), mark), (&b"ef"[..], None));
        assert!(leftover.is_empty());
    }

    #[test]
    fn cuts_after_a_placing_apc_and_loses_nothing() {
        // One valid transparent RGBA pixel: "AAAA" alone is not a PNG and would not place.
        let input = b"a\x1b_Ga=T,f=32,s=1,v=1;AAAAAA==\x1b\\b\x1b]133;A\x07";
        let mut osc = OscScanner::default();
        let mut gfx = GraphicsTap::new(Images::shared());
        let scan = scan_chunk(&mut osc, &mut gfx, input);
        let (cut, end) = scan.cut.expect("a cut");
        assert!(matches!(cut, Cut::Place(_)));
        assert_eq!(&input[end..], b"b\x1b]133;A\x07");
        // The rest, rescanned as the next read would, still ends at the mark.
        let scan = scan_chunk(&mut osc, &mut gfx, &input[end..]);
        assert!(matches!(scan.cut, Some((Cut::Mark(Mark::Prompt), _))));
    }

    struct Size;
    impl Dimensions for Size {
        fn total_lines(&self) -> usize {
            3
        }
        fn screen_lines(&self) -> usize {
            3
        }
        fn columns(&self) -> usize {
            10
        }
    }

    #[test]
    fn the_terminal_ignores_a_graphics_apc() {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::Processor;
        let mut term = Term::new(Config::default(), &Size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"a\x1b_Ga=T,f=100;AAAA\x1b\\b");
        let row = &term.grid()[Line(0)];
        let text: String = (0..3).map(|c| row[Column(c)].c).collect();
        assert_eq!(text.trim_end(), "ab");
    }

    #[test]
    fn a_small_buffer_keeps_the_order() {
        let input = b"abcd\x1b]133;D;1\x07efgh";
        let mut scanner = OscScanner::default();
        let mut leftover = Vec::new();
        let mut out = Vec::new();
        let mut marks = Vec::new();
        let (bytes, mark) = step(&mut scanner, &mut leftover, input, 64);
        out.extend(bytes);
        marks.extend(mark);
        // Everything after the first mark now comes back through a 3-byte buffer.
        while !leftover.is_empty() {
            let (bytes, mark) = step(&mut scanner, &mut leftover, &[], 3);
            out.extend(bytes);
            marks.extend(mark);
        }
        assert_eq!(out, input);
        assert_eq!(marks, [Mark::End(Some(1))]);
    }
}
