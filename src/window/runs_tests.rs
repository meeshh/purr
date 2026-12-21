use alacritty_terminal::term::cell::Flags;

use super::super::cells::{CellPaint, Highlight};
use super::{MAX_RUN, runs};

const WHITE: [f32; 4] = [1.0; 4];

fn cell(c: char, col: usize) -> CellPaint {
    CellPaint {
        at: [col as f32 * 8.0, 0.0],
        width: 8.0,
        c,
        marks: None,
        flags: Flags::empty(),
        fg: WHITE,
        bg: None,
        underline: false,
        line: 0,
        col,
        cursor: false,
        highlight: Highlight::None,
    }
}

/// Cells for `text` on line 0, from column 0.
fn row(text: &str) -> Vec<CellPaint> {
    text.chars().enumerate().map(|(col, c)| cell(c, col)).collect()
}

#[test]
fn arrow_is_one_run() {
    assert_eq!(only(runs(&row("->"))), 0..2);
}

#[test]
fn letters_break_runs() {
    assert_eq!(runs(&row("a->b=>c")), [1..3, 4..6]);
}

#[test]
fn style_change_splits() {
    let mut cells = row("=>=>");
    cells[2].flags = Flags::BOLD;
    cells[3].flags = Flags::BOLD;
    assert_eq!(runs(&cells), [0..2, 2..4]);
}

#[test]
fn colour_change_splits() {
    let mut cells = row("==>>");
    cells[2].fg = [1.0, 0.0, 0.0, 1.0];
    cells[3].fg = [1.0, 0.0, 0.0, 1.0];
    assert_eq!(runs(&cells), [0..2, 2..4]);
}

#[test]
fn background_change_splits() {
    let mut cells = row("===");
    cells[2].bg = Some([1, 2, 3]);
    assert_eq!(only(runs(&cells)), 0..2);
}

#[test]
fn cursor_cell_is_left_out() {
    let mut cells = row("=>=");
    cells[1].cursor = true;
    assert!(runs(&cells).is_empty());
    let mut cells = row("==>=>");
    cells[2].cursor = true;
    assert_eq!(runs(&cells), [0..2, 3..5]);
}

#[test]
fn selection_edge_splits() {
    let mut cells = row("!===");
    cells[2].highlight = Highlight::Selected;
    cells[3].highlight = Highlight::Selected;
    assert_eq!(runs(&cells), [0..2, 2..4]);
}

#[test]
fn line_change_splits() {
    let mut cells = row("->->");
    cells[2].line = 1;
    cells[2].col = 0;
    cells[3].line = 1;
    cells[3].col = 1;
    assert_eq!(runs(&cells), [0..2, 2..4]);
}

#[test]
fn a_gap_in_columns_splits() {
    let mut cells = row("->->");
    cells[2].col = 5;
    cells[3].col = 6;
    assert_eq!(runs(&cells), [0..2, 2..4]);
}

#[test]
fn wide_hidden_and_marked_cells_are_left_out() {
    let mut cells = row("====");
    cells[0].flags = Flags::WIDE_CHAR;
    cells[1].flags = Flags::HIDDEN;
    cells[2].marks = Some(Box::from(['\u{301}']));
    assert!(runs(&cells).is_empty());
}

#[test]
fn long_stretches_are_cut_into_chunks() {
    let cells = row(&"=".repeat(20));
    assert_eq!(runs(&cells), [0..MAX_RUN, MAX_RUN..20]);
    // A last chunk of one cell is no run.
    assert_eq!(only(runs(&row(&"=".repeat(MAX_RUN + 1)))), 0..MAX_RUN);
}

#[test]
fn one_punctuation_cell_is_no_run() {
    assert!(runs(&row("a-b")).is_empty());
}

/// The one run in `found`.
fn only(found: Vec<std::ops::Range<usize>>) -> std::ops::Range<usize> {
    assert_eq!(found.len(), 1);
    found[0].clone()
}
