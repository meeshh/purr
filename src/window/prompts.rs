//! Prompt marks in the window: jumping between prompts, selecting a command's output, and the
//! red margin mark beside a failed command.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Term, TermMode};

use crate::bindings::Action;
use crate::layout::Rect;
use crate::marks::{AbsPoint, Marks};

use super::OsWindow;

/// Where the failed-command marks go: the pane's left edge and top, one cell's height, and the mark's width.
#[derive(Clone, Copy)]
pub(super) struct Margin {
    pub x: f32,
    pub y: f32,
    pub cell_h: f32,
    pub width: f32,
}

impl OsWindow {
    /// Jumps to a prompt or selects output, in the active pane, unless it shows a full-screen program.
    pub(super) fn prompt_action(&mut self, action: Action) {
        let Some(pane) = self.active_pane() else { return };
        let mut term = pane.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let marks = pane.marks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match action {
            Action::PrevPrompt => prev_prompt(&marks, &mut term),
            Action::NextPrompt => next_prompt(&marks, &mut term),
            _ => select_output(&marks, &mut term),
        }
        self.window.request_redraw();
    }
}

fn prev_prompt<T: EventListener>(marks: &Marks, term: &mut Term<T>) {
    let top = marks.abs(term.grid().history_size(), -(term.grid().display_offset() as i32));
    if let Some(prompt) = marks.prev_prompt(top) {
        show_at_top(marks, term, prompt);
    }
}

fn next_prompt<T: EventListener>(marks: &Marks, term: &mut Term<T>) {
    let top = marks.abs(term.grid().history_size(), -(term.grid().display_offset() as i32));
    match marks.next_prompt(top) {
        Some(prompt) => show_at_top(marks, term, prompt),
        None => term.scroll_display(Scroll::Bottom),
    }
}

/// Scrolls so that the absolute line `abs` is the top line of the view, as far as the history allows.
fn show_at_top<T: EventListener>(marks: &Marks, term: &mut Term<T>, abs: u64) {
    let history = term.grid().history_size();
    let Some(line) = marks.grid_line(history, abs) else { return };
    let target = line.saturating_neg().clamp(0, history as i32);
    let current = term.grid().display_offset() as i32;
    term.scroll_display(Scroll::Delta(target - current));
}

/// Selects the output of the last command at or above the bottom of the view; copying is up to cmd+c.
fn select_output<T: EventListener>(marks: &Marks, term: &mut Term<T>) {
    let history = term.grid().history_size();
    let bottom = term.screen_lines() as i32 - 1 - term.grid().display_offset() as i32;
    let Some((start, end)) = marks.output_at(marks.abs(history, bottom)) else { return };
    let last = term.last_column().0;
    let (Some(start), Some(end)) = (grid_point(marks, history, start, last), grid_point(marks, history, end, last)) else {
        return;
    };
    let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
    selection.update(end, Side::Right);
    term.selection = Some(selection);
    term.scroll_to_point(start);
}

fn grid_point(marks: &Marks, history: usize, at: AbsPoint, last_column: usize) -> Option<Point> {
    let line = marks.grid_line(history, at.line)?;
    Some(Point::new(Line(line), Column(at.col.min(last_column))))
}

/// The margin rectangles for the failed commands in view.
pub(super) fn failed_rects<T: EventListener>(term: &Term<T>, marks: &Marks, margin: Margin) -> Vec<Rect> {
    let history = term.grid().history_size();
    let offset = term.grid().display_offset() as i32;
    marks
        .failed()
        .filter_map(|prompt| marks.grid_line(history, prompt))
        .map(|line| line + offset)
        .filter(|row| (0..term.screen_lines() as i32).contains(row))
        .map(|row| Rect::new(margin.x, margin.y + row as f32 * margin.cell_h, margin.width, margin.cell_h))
        .collect()
}
