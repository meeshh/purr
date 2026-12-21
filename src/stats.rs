//! `PURR_STATS`: how long frames take, written once a second while a window draws, for measuring the renderer.
//! `PURR_STATS=1` (or `-`) writes to stderr; any other value is a file to append to. A line covers the second
//! or so before it, as average/most:
//!
//! `frames 58  build 0.41/1.20 ms  gpu 6.80/16.10 ms  panes 12 drawn 104 kept  instances 21034  key→frame 7.90/12.30 ms (9 keys)`
//!
//! `build` turns the window's state into instances. `gpu` gets a surface texture (which waits for the display
//! when frames queue up), uploads and submits. `panes` counts the panes drawn again and those reused from their
//! cache. `key→frame` runs from a key press to the next frame being handed to the system, not to the screen
//! lighting up.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const REPORT_EVERY: Duration = Duration::from_secs(1);

enum Sink {
    Stderr,
    File(PathBuf),
}

/// Durations added up, with the longest.
#[derive(Default)]
struct Timing {
    total: Duration,
    most: Duration,
    count: u32,
}

impl Timing {
    fn add(&mut self, d: Duration) {
        self.total += d;
        self.most = self.most.max(d);
        self.count += 1;
    }

    /// `avg/most` in milliseconds.
    fn show(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let avg = if self.count == 0 { 0.0 } else { ms(self.total) / f64::from(self.count) };
        format!("{avg:.2}/{:.2} ms", ms(self.most))
    }
}

/// When a frame started, when its instances were built, and when it was submitted.
pub struct FrameTimes {
    pub start: Instant,
    pub built: Instant,
    pub done: Instant,
    pub instances: usize,
}

/// One second's counts, emptied after each report.
#[derive(Default)]
struct Window {
    since: Option<Instant>,
    frames: u32,
    build: Timing,
    gpu: Timing,
    key: Timing,
    drawn: u32,
    kept: u32,
    instances: usize,
}

pub struct Stats {
    sink: Sink,
    now: Window,
    /// The first key pressed since the last frame.
    key_at: Option<Instant>,
}

impl Stats {
    pub fn from_env() -> Option<Stats> {
        let value = std::env::var_os("PURR_STATS")?;
        let sink = if value == "1" || value == "-" { Sink::Stderr } else { Sink::File(PathBuf::from(value)) };
        Some(Stats { sink, now: Window::default(), key_at: None })
    }

    pub fn key(&mut self, at: Instant) {
        self.key_at.get_or_insert(at);
    }

    /// A pane was drawn again, or (`kept`) reused from its cache.
    pub fn pane(&mut self, kept: bool) {
        if kept {
            self.now.kept += 1;
        } else {
            self.now.drawn += 1;
        }
    }

    pub fn frame(&mut self, t: FrameTimes) {
        let w = &mut self.now;
        let since = *w.since.get_or_insert(t.start);
        w.frames += 1;
        w.build.add(t.built - t.start);
        w.gpu.add(t.done - t.built);
        w.instances = w.instances.max(t.instances);
        if let Some(key) = self.key_at.take() {
            w.key.add(t.done.saturating_duration_since(key));
        }
        if t.done - since >= REPORT_EVERY {
            let line = std::mem::take(&mut self.now).line();
            self.write(&line);
        }
    }

    fn write(&self, line: &str) {
        match &self.sink {
            Sink::Stderr => eprintln!("[purr] {line}"),
            Sink::File(path) => {
                let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
                if let Ok(mut file) = file {
                    let _ = writeln!(file, "{line}");
                }
            }
        }
    }
}

impl Window {
    fn line(&self) -> String {
        let mut line = format!(
            "frames {}  build {}  gpu {}  panes {} drawn {} kept  instances {}",
            self.frames,
            self.build.show(),
            self.gpu.show(),
            self.drawn,
            self.kept,
            self.instances
        );
        if self.key.count > 0 {
            let _ = write!(line, "  key→frame {} ({} keys)", self.key.show(), self.key.count);
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats() -> Stats {
        Stats { sink: Sink::Stderr, now: Window::default(), key_at: None }
    }

    fn frame(start: Instant, build_ms: u64, gpu_ms: u64) -> FrameTimes {
        let built = start + Duration::from_millis(build_ms);
        FrameTimes { start, built, done: built + Duration::from_millis(gpu_ms), instances: 100 }
    }

    #[test]
    fn timing_shows_the_average_and_the_most() {
        let mut t = Timing::default();
        t.add(Duration::from_millis(1));
        t.add(Duration::from_millis(3));
        assert_eq!(t.show(), "2.00/3.00 ms");
        assert_eq!(Timing::default().show(), "0.00/0.00 ms");
    }

    #[test]
    fn a_line_counts_frames_and_panes() {
        let mut s = stats();
        let t0 = Instant::now();
        s.pane(true);
        s.pane(false);
        s.frame(frame(t0, 1, 4));
        assert_eq!(s.now.line(), "frames 1  build 1.00/1.00 ms  gpu 4.00/4.00 ms  panes 1 drawn 1 kept  instances 100");
    }

    #[test]
    fn a_key_is_timed_to_the_next_frame_only() {
        let mut s = stats();
        let t0 = Instant::now();
        s.key(t0);
        s.key(t0 + Duration::from_millis(2));
        s.frame(frame(t0, 1, 4));
        s.frame(frame(t0 + Duration::from_millis(10), 1, 4));
        assert_eq!(s.now.key.count, 1);
        assert_eq!(s.now.key.most, Duration::from_millis(5));
    }

    #[test]
    fn the_counts_start_over_after_a_report() {
        let mut s = stats();
        let t0 = Instant::now();
        s.frame(frame(t0, 1, 1));
        s.frame(frame(t0 + REPORT_EVERY, 1, 1));
        assert_eq!(s.now.frames, 0);
        assert!(s.now.since.is_none());
    }
}
