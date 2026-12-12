//! What the git view draws, in cells: text runs, filled bars, hairline dividers and boxes, in layers. The
//! window turns it into pixels; tests read it back as plain text.

use crate::config::theme::Rgb;

/// A run of text on one row.
#[derive(Clone, Debug)]
pub struct Span {
    pub row: usize,
    pub col: usize,
    pub text: String,
    pub fg: Rgb,
    pub bold: bool,
}

/// A filled rectangle of cells, under the text: selection bars and box backgrounds.
#[derive(Clone, Copy, Debug)]
pub struct Fill {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
    pub color: Rgb,
}

/// A hairline through the middle of a row (`Across`) or a column (`Down`), `len` cells long.
#[derive(Clone, Copy, Debug)]
pub enum Rule {
    Across { row: usize, col: usize, len: usize },
    Down { col: usize, row: usize, len: usize },
}

/// A framed box (a dialog), with rounded corners like purr's panels.
#[derive(Clone, Copy, Debug)]
pub struct Boxed {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
    pub border: Rgb,
}

/// Everything at one depth. Later layers draw over earlier ones.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub fills: Vec<Fill>,
    pub rules: Vec<Rule>,
    pub boxes: Vec<Boxed>,
    pub spans: Vec<Span>,
}

/// A cell: its row and column.
pub type At = (usize, usize);

impl Layer {
    pub fn text(&mut self, at: At, text: impl Into<String>, fg: Rgb) -> usize {
        self.styled(at, text.into(), (fg, false))
    }

    pub fn bold(&mut self, at: At, text: impl Into<String>, fg: Rgb) -> usize {
        self.styled(at, text.into(), (fg, true))
    }

    /// Adds a run and returns the column after it.
    fn styled(&mut self, (row, col): At, text: String, (fg, bold): (Rgb, bool)) -> usize {
        let end = col + text.chars().count();
        if !text.is_empty() {
            self.spans.push(Span { row, col, text, fg, bold });
        }
        end
    }

    pub fn fill(&mut self, (row, col): At, cols: usize, color: Rgb) {
        self.fills.push(Fill { row, col, rows: 1, cols, color });
    }
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub cols: usize,
    pub rows: usize,
    pub layers: Vec<Layer>,
}

impl Frame {
    pub fn new(cols: usize, rows: usize) -> Self {
        Frame { cols, rows, layers: vec![Layer::default()] }
    }

    pub fn base(&mut self) -> &mut Layer {
        &mut self.layers[0]
    }

    pub fn overlay(&mut self) -> &mut Layer {
        if self.layers.len() < 2 {
            self.layers.push(Layer::default());
        }
        &mut self.layers[1]
    }

    /// The frame as text, one string per row, for tests: rules as `─`/`│`, text clipped to the frame.
    #[cfg(test)]
    pub fn dump(&self) -> Vec<String> {
        let mut grid = vec![vec![' '; self.cols]; self.rows];
        let mut put = |r: usize, c: usize, ch: char| {
            if r < self.rows && c < self.cols {
                grid[r][c] = ch;
            }
        };
        for layer in &self.layers {
            for rule in &layer.rules {
                match *rule {
                    Rule::Across { row, col, len } => (col..col + len).for_each(|c| put(row, c, '─')),
                    Rule::Down { col, row, len } => (row..row + len).for_each(|r| put(r, col, '│')),
                }
            }
            for b in &layer.boxes {
                let cells = (b.row..b.row + b.rows).flat_map(|r| (b.col..b.col + b.cols).map(move |c| (r, c)));
                cells.for_each(|(r, c)| put(r, c, ' '));
            }
            for s in &layer.spans {
                s.text.chars().enumerate().for_each(|(i, ch)| put(s.row, s.col + i, ch));
            }
        }
        grid.into_iter().map(|r| r.into_iter().collect::<String>().trim_end().to_string()).collect()
    }
}

/// `text` cut to `cols` characters, with `…` when it was longer.
pub fn clip(text: &str, cols: usize) -> String {
    if text.chars().count() <= cols {
        text.to_string()
    } else if cols == 0 {
        String::new()
    } else {
        text.chars().take(cols - 1).collect::<String>() + "…"
    }
}
