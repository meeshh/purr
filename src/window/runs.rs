//! Ligatures: runs of punctuation cells that look alike are shaped together, so the font can join `->` or `!=`
//! into one glyph. Only cells that could be part of one are shaped, so ordinary text costs a flag check.

use std::ops::Range;

use alacritty_terminal::term::cell::Flags;

use crate::gpu::{Gpu, Instance};

use super::OsWindow;
use super::cells::{CellPaint, font_style};

/// The most cells shaped together. Longer stretches are cut into chunks this long.
pub(super) const MAX_RUN: usize = 16;

/// Whether `cell` can be part of a run: plain ASCII punctuation, drawn normally, and not under the cursor (which
/// shows its own character).
fn joinable(cell: &CellPaint) -> bool {
    cell.c.is_ascii_punctuation() && cell.marks.is_none() && !cell.flags.intersects(Flags::WIDE_CHAR | Flags::HIDDEN) && !cell.cursor
}

/// Whether `next` follows `prev` on the same line and looks like it: same style, colours and highlight.
fn continues(prev: &CellPaint, next: &CellPaint) -> bool {
    prev.line == next.line
        && prev.col + 1 == next.col
        && font_style(prev.flags) == font_style(next.flags)
        && prev.fg == next.fg
        && prev.bg == next.bg
        && prev.highlight == next.highlight
}

/// The runs of at least two cells to shape together, as ranges of indices into `cells`, in order.
pub(super) fn runs(cells: &[CellPaint]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = 0;
    while start < cells.len() {
        let mut end = start;
        if joinable(&cells[start]) {
            end += 1;
            while end < cells.len() && joinable(&cells[end]) && continues(&cells[end - 1], &cells[end]) {
                end += 1;
            }
            push_chunks(start..end, &mut found);
        }
        start = end.max(start + 1);
    }
    found
}

/// Cuts a stretch of joinable cells into runs of at most `MAX_RUN`; a last chunk of one cell isn't a run.
fn push_chunks(stretch: Range<usize>, found: &mut Vec<Range<usize>>) {
    for from in stretch.clone().step_by(MAX_RUN) {
        let chunk = from..(from + MAX_RUN).min(stretch.end);
        if chunk.len() >= 2 {
            found.push(chunk);
        }
    }
}

impl OsWindow {
    /// The cells' glyphs, underlines and strikeouts. A run the font joins is one glyph over its cells.
    pub(super) fn paint_texts(&mut self, gpu: &Gpu, cells: &[CellPaint], out: &mut Vec<Instance>) {
        let found = if self.ligatures.0 { runs(cells) } else { Vec::new() };
        let mut found = found.into_iter().peekable();
        let mut i = 0;
        while i < cells.len() {
            let run = found.next_if(|r| r.start == i);
            let joined = run.as_ref().is_some_and(|r| self.paint_run(gpu, &cells[r.clone()], out));
            let end = run.map_or(i + 1, |r| r.end);
            for cell in &cells[i..end] {
                if !joined {
                    self.paint_glyph(gpu, cell, out);
                }
                self.paint_decorations(cell, out);
            }
            i = end;
        }
    }

    /// Draws `run` as one glyph, if the font has a ligature for it.
    fn paint_run(&mut self, gpu: &Gpu, run: &[CellPaint], out: &mut Vec<Instance>) -> bool {
        let text: String = run.iter().map(|cell| cell.c).collect();
        let first = &run[0];
        let Some(glyph) = self.glyphs.get_run(&gpu.queue, &self.canvas.atlas, (&text, font_style(first.flags))) else { return false };
        self.push_placed(&glyph, first, out);
        true
    }
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
