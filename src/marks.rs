//! Prompt marks (OSC 133): where each prompt, command output and exit status sits in a pane's
//! scrollback, in absolute lines that stay put while the history scrolls and trims.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Term, TermMode};

use crate::config::{MARK_SLACK, SCROLLBACK_LINES};
use crate::finished::{Ended, Run};
use crate::osc::Mark;

/// The commands kept per pane; the oldest go first.
const MAX_COMMANDS: usize = 4096;

/// A cell by absolute line (see `Marks::abs`) and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbsPoint {
    pub line: u64,
    pub col: usize,
}

/// One prompt, and what is known of the command typed at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub prompt: u64,
    pub output: Option<AbsPoint>,
    pub end: Option<AbsPoint>,
    pub exit: Option<i32>,
}

/// Shared between the PTY reader, which records marks, and the window, which reads them.
/// Lock order: the terminal first, then this.
pub type SharedMarks = Arc<Mutex<Marks>>;

#[derive(Default)]
pub struct Marks {
    commands: VecDeque<Command>,
    /// Lines trimmed off the top of the history so far.
    trimmed: u64,
    /// Goes up by one each time the marks are cleared: the lines they pointed at may have moved.
    epoch: u64,
    last_history: usize,
    /// Where the command line started (`133;B`), until the command runs.
    input: Option<AbsPoint>,
    /// The command now running. Kept apart from `commands`, which a resize clears.
    run: Option<Run>,
}

impl Marks {
    pub fn shared() -> SharedMarks {
        Arc::new(Mutex::new(Self::default()))
    }

    /// Where the command line started, taken: it belongs to the command about to run.
    pub fn take_input(&mut self) -> Option<AbsPoint> {
        self.input.take()
    }

    pub fn start_run(&mut self, run: Run) {
        self.run = Some(run);
    }

    /// Ends the running command, if one was seen to start.
    pub fn end_run(&mut self, now: Instant, exit: Option<i32>) -> Option<Ended> {
        let run = self.run.take()?;
        Some(Ended { ran: now.saturating_duration_since(run.since), line: run.line, exit, alt_screen: run.alt_screen })
    }

    /// Notes that a full-screen program has the screen.
    pub fn note_alt_screen(&mut self) {
        if let Some(run) = &mut self.run {
            run.alt_screen = true;
        }
    }

    pub fn record(&mut self, mark: Mark, at: AbsPoint) {
        match mark {
            Mark::Input => self.input = Some(at),
            Mark::Prompt => {
                while self.commands.back().is_some_and(|c| c.prompt >= at.line) {
                    self.commands.pop_back();
                }
                self.commands.push_back(Command { prompt: at.line, output: None, end: None, exit: None });
                if self.commands.len() > MAX_COMMANDS {
                    self.commands.pop_front();
                }
            }
            Mark::Output => {
                if let Some(last) = self.commands.back_mut().filter(|c| c.output.is_none()) {
                    last.output = Some(at);
                }
            }
            Mark::End(exit) => {
                if let Some(last) = self.commands.back_mut().filter(|c| c.output.is_some() && c.end.is_none()) {
                    last.end = Some(at);
                    last.exit = exit;
                }
            }
        }
    }

    /// Notes the history size and returns how many of its oldest lines to trim, so that the
    /// lines lost are always counted. Marks the history can no longer be trusted for are dropped.
    pub fn observe(&mut self, history: usize, max: usize) -> usize {
        if history < self.last_history || history >= max + MARK_SLACK {
            self.clear();
        }
        let excess = history.saturating_sub(max);
        self.trimmed += excess as u64;
        let trimmed = self.trimmed;
        self.commands.retain(|c| c.prompt >= trimmed);
        self.last_history = history - excess;
        excess
    }

    pub fn clear(&mut self) {
        self.commands.clear();
        self.epoch += 1;
    }

    /// Lines trimmed off the top of the history so far.
    pub fn trimmed(&self) -> u64 {
        self.trimmed
    }

    /// How many times the marks have been cleared.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Takes `history` as the new baseline after a resize, which moves lines between the history
    /// and the screen without losing any.
    pub fn rebase(&mut self, history: usize) {
        self.last_history = history;
    }

    /// The absolute line of grid line `line` (negative in the history).
    pub fn abs(&self, history: usize, line: i32) -> u64 {
        let from_top = (history as i64 + i64::from(line)).max(0) as u64;
        self.trimmed + from_top
    }

    /// The grid line of an absolute line, or None once it has been trimmed.
    pub fn grid_line(&self, history: usize, abs: u64) -> Option<i32> {
        let from_top = abs.checked_sub(self.trimmed)?;
        i32::try_from(i64::try_from(from_top).ok()? - history as i64).ok()
    }

    pub fn prev_prompt(&self, before: u64) -> Option<u64> {
        self.commands.iter().map(|c| c.prompt).rfind(|&p| p < before)
    }

    pub fn next_prompt(&self, after: u64) -> Option<u64> {
        self.commands.iter().map(|c| c.prompt).find(|&p| p > after)
    }

    /// The output of the last command that has output and whose prompt is at or above `at`:
    /// from its first cell to its last. A range that ends at column 0 ends on the line before,
    /// at `usize::MAX` for the caller to clamp.
    pub fn output_at(&self, at: u64) -> Option<(AbsPoint, AbsPoint)> {
        let command = self.commands.iter().rev().find(|c| c.output.is_some() && c.prompt <= at)?;
        let (start, end) = (command.output?, command.end?);
        let last = if end.col == 0 {
            AbsPoint { line: end.line.checked_sub(1)?, col: usize::MAX }
        } else {
            AbsPoint { line: end.line, col: end.col - 1 }
        };
        (last.line > start.line || (last.line == start.line && last.col >= start.col)).then_some((start, last))
    }

    /// The prompt lines of the commands that failed.
    pub fn failed(&self) -> impl Iterator<Item = u64> + '_ {
        self.commands.iter().filter(|c| c.exit.is_some_and(|code| code != 0)).map(|c| c.prompt)
    }
}

/// Keeps the marks and the history in step: counts the history lines about to be lost so the
/// marks can follow, and lets the grid hold `MARK_SLACK` lines more than it shows.
pub fn sync<T: EventListener>(marks: &mut Marks, term: &mut Term<T>) {
    if term.mode().contains(TermMode::ALT_SCREEN) {
        marks.note_alt_screen();
        return;
    }
    let excess = marks.observe(term.grid().history_size(), SCROLLBACK_LINES);
    if excess > 0 {
        term.grid_mut().update_history(SCROLLBACK_LINES);
        term.grid_mut().update_history(SCROLLBACK_LINES + MARK_SLACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn at(line: u64) -> AbsPoint {
        AbsPoint { line, col: 0 }
    }

    /// A command at `prompt`, output at `prompt + 1`, ending at `end` with `exit`.
    fn command(marks: &mut Marks, prompt: u64, end: u64, exit: Option<i32>) {
        marks.record(Mark::Prompt, at(prompt));
        marks.record(Mark::Output, at(prompt + 1));
        marks.record(Mark::End(exit), at(end));
    }

    #[test]
    fn record_builds_commands_and_replaces_repaints() {
        let mut m = Marks::default();
        command(&mut m, 1, 4, Some(0));
        m.record(Mark::Prompt, at(5));
        m.record(Mark::Prompt, at(5));
        m.record(Mark::End(Some(1)), at(6));
        assert_eq!(m.commands.len(), 2);
        assert_eq!(m.commands[1].end, None);
        m.record(Mark::Output, at(6));
        m.record(Mark::Output, at(7));
        assert_eq!(m.commands[1].output, Some(at(6)));
        m.record(Mark::Prompt, at(3));
        assert_eq!(m.commands.iter().map(|c| c.prompt).collect::<Vec<_>>(), [1, 3]);
    }

    #[test]
    fn record_caps_the_commands() {
        let mut m = Marks::default();
        for line in 0..MAX_COMMANDS as u64 + 10 {
            m.record(Mark::Prompt, at(line));
        }
        assert_eq!(m.commands.len(), MAX_COMMANDS);
        assert_eq!(m.commands[0].prompt, 10);
    }

    #[test]
    fn observe_trims_and_clears() {
        let mut m = Marks::default();
        assert_eq!(m.observe(10, 100), 0);
        command(&mut m, 5, 9, Some(0));
        command(&mut m, 50, 55, Some(0));
        assert_eq!(m.observe(120, 100), 20);
        assert_eq!(m.trimmed, 20);
        assert_eq!(m.commands.len(), 1);
        assert_eq!(m.last_history, 100);
        assert_eq!(m.observe(100, 100), 0);
        assert_eq!(m.observe(50, 100), 0);
        assert!(m.commands.is_empty());
        command(&mut m, 90, 95, None);
        assert_eq!(m.observe(100 + MARK_SLACK, 100), MARK_SLACK);
        assert!(m.commands.is_empty());
    }

    #[test]
    fn clearing_bumps_the_epoch() {
        let mut m = Marks::default();
        assert_eq!((m.epoch(), m.trimmed()), (0, 0));
        m.clear();
        assert_eq!(m.epoch(), 1);
        m.observe(10, 100);
        m.observe(5, 100);
        assert_eq!(m.epoch(), 2);
    }

    #[test]
    fn rebase_keeps_the_marks_when_the_history_shrinks() {
        let mut m = Marks::default();
        m.observe(50, 100);
        command(&mut m, 40, 45, Some(1));
        m.rebase(45);
        assert_eq!(m.observe(45, 100), 0);
        assert_eq!(m.commands.len(), 1);
    }
    #[test]
    fn converts_between_grid_and_absolute_lines() {
        let mut m = Marks::default();
        m.observe(120, 100);
        assert_eq!(m.abs(100, -100), 20);
        assert_eq!(m.abs(100, 5), 125);
        assert_eq!(m.grid_line(100, 125), Some(5));
        assert_eq!(m.grid_line(100, 20), Some(-100));
        assert_eq!(m.grid_line(100, 19), None);
    }

    #[test]
    fn finds_neighbouring_prompts() {
        let mut m = Marks::default();
        for line in [10, 20, 30] {
            m.record(Mark::Prompt, at(line));
        }
        assert_eq!(m.prev_prompt(20), Some(10));
        assert_eq!(m.prev_prompt(10), None);
        assert_eq!(m.prev_prompt(99), Some(30));
        assert_eq!(m.next_prompt(20), Some(30));
        assert_eq!(m.next_prompt(30), None);
        assert_eq!(m.next_prompt(0), Some(10));
    }

    #[test]
    fn output_runs_to_just_before_the_end() {
        let mut m = Marks::default();
        command(&mut m, 10, 15, Some(0));
        m.record(Mark::End(None), AbsPoint { line: 15, col: 0 });
        assert_eq!(m.output_at(12), Some((at(11), AbsPoint { line: 14, col: usize::MAX })));
        assert_eq!(m.output_at(9), None);
        m.record(Mark::Prompt, at(16));
        assert_eq!(m.output_at(16), Some((at(11), AbsPoint { line: 14, col: usize::MAX })));
        m.record(Mark::Output, at(17));
        assert_eq!(m.output_at(17), None);
        m.record(Mark::End(None), AbsPoint { line: 17, col: 4 });
        assert_eq!(m.output_at(20), Some((at(17), AbsPoint { line: 17, col: 3 })));
    }

    #[test]
    fn output_with_a_partial_last_line() {
        let mut m = Marks::default();
        m.record(Mark::Prompt, at(1));
        m.record(Mark::Output, at(2));
        m.record(Mark::End(Some(2)), AbsPoint { line: 3, col: 5 });
        assert_eq!(m.output_at(3), Some((at(2), AbsPoint { line: 3, col: 4 })));
        assert_eq!(m.failed().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn lists_failed_commands_only() {
        let mut m = Marks::default();
        command(&mut m, 1, 3, Some(0));
        command(&mut m, 4, 6, Some(130));
        command(&mut m, 7, 9, None);
        assert_eq!(m.failed().collect::<Vec<_>>(), [4]);
    }

    struct Size;
    impl Dimensions for Size {
        fn total_lines(&self) -> usize {
            5
        }
        fn screen_lines(&self) -> usize {
            5
        }
        fn columns(&self) -> usize {
            20
        }
    }

    fn feed(term: &mut Term<VoidListener>, parser: &mut Processor, bytes: &[u8]) {
        parser.advance(term, bytes);
    }

    #[test]
    fn sync_trims_the_history_it_counts() {
        let config = Config { scrolling_history: SCROLLBACK_LINES + MARK_SLACK, ..Config::default() };
        let mut term = Term::new(config, &Size, VoidListener);
        let mut parser = Processor::new();
        let mut marks = Marks::default();
        let lines = "x\r\n".repeat(SCROLLBACK_LINES + 50);
        feed(&mut term, &mut parser, lines.as_bytes());
        assert!(term.grid().history_size() > SCROLLBACK_LINES);
        sync(&mut marks, &mut term);
        assert_eq!(term.grid().history_size(), SCROLLBACK_LINES);
        assert_eq!(marks.trimmed, 46);
        feed(&mut term, &mut parser, b"x\r\nx\r\n");
        sync(&mut marks, &mut term);
        assert_eq!(term.grid().history_size(), SCROLLBACK_LINES);
        assert_eq!(marks.trimmed, 48);
    }

    #[test]
    fn sync_leaves_the_alt_screen_alone() {
        let config = Config { scrolling_history: SCROLLBACK_LINES + MARK_SLACK, ..Config::default() };
        let mut term = Term::new(config, &Size, VoidListener);
        let mut parser = Processor::new();
        let mut marks = Marks::default();
        feed(&mut term, &mut parser, b"\x1b[?1049h");
        sync(&mut marks, &mut term);
        assert_eq!((marks.trimmed, marks.last_history), (0, 0));
    }
}
