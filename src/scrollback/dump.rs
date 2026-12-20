//! Turning a terminal's history and screen into text with SGR colours, for saving.

use std::fmt::Write;

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};

/// The flags that are written out, with their SGR codes.
const STYLES: [(Flags, u8); 6] =
    [(Flags::BOLD, 1), (Flags::DIM, 2), (Flags::ITALIC, 3), (Flags::UNDERLINE, 4), (Flags::INVERSE, 7), (Flags::STRIKEOUT, 9)];

#[derive(Clone, Copy, PartialEq)]
struct Style {
    fg: Color,
    bg: Color,
    flags: Flags,
}

impl Style {
    const DEFAULT: Style =
        Style { fg: Color::Named(NamedColor::Foreground), bg: Color::Named(NamedColor::Background), flags: Flags::empty() };

    fn of(cell: &Cell) -> Style {
        let mut flags = Flags::empty();
        for (flag, _) in STYLES {
            flags |= cell.flags & flag;
        }
        Style { fg: cell.fg, bg: cell.bg, flags }
    }

    /// `\e[0;…m`, or `\e[0m` for the default style.
    fn sgr(&self) -> String {
        let mut out = String::from("\x1b[0");
        for (flag, code) in STYLES {
            if self.flags.contains(flag) {
                let _ = write!(out, ";{code}");
            }
        }
        color(&mut out, self.fg, (30, 90, 38));
        color(&mut out, self.bg, (40, 100, 48));
        out.push('m');
        out
    }
}

/// Appends the SGR parameter for one colour; `codes` is (`base`, `bright`, `ext`): the named-colour ranges and the
/// 38/48 prefix.
fn color(out: &mut String, c: Color, codes: (u16, u16, u16)) {
    let (base, bright, ext) = codes;
    let _ = match c {
        Color::Named(n) => match n as u16 {
            i @ 0..=7 => write!(out, ";{}", base + i),
            i @ 8..=15 => write!(out, ";{}", bright + i - 8),
            _ => Ok(()),
        },
        Color::Indexed(n) => write!(out, ";{ext};5;{n}"),
        Color::Spec(rgb) => write!(out, ";{ext};2;{};{};{}", rgb.r, rgb.g, rgb.b),
    };
}

/// One row as text; `blank` when it holds nothing visible.
struct Row {
    text: String,
    blank: bool,
}

/// The history plus screen as text, at most the last `max_lines` rows. None for full-screen apps or no text.
pub fn dump<T: EventListener>(term: &Term<T>, max_lines: usize) -> Option<String> {
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return None;
    }
    let first = -(term.history_size() as i32);
    let last = term.screen_lines() as i32 - 1;
    let mut rows = Vec::new();
    let mut style = Style::DEFAULT;
    for line in first..=last {
        rows.push(row(term, line, &mut style));
    }
    while rows.last().is_some_and(|r| r.blank) {
        rows.pop();
    }
    let skip = rows.len().saturating_sub(max_lines);
    let text: String = rows.iter().skip(skip).map(|r| r.text.as_str()).collect();
    (!text.trim().is_empty()).then_some(text)
}

/// Renders one grid line, updating `style` (the style the output is currently in).
fn row<T: EventListener>(term: &Term<T>, line: i32, style: &mut Style) -> Row {
    let cells = &term.grid()[Line(line)];
    let columns = term.columns();
    let wrapped = columns > 0 && cells[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
    let end = if wrapped { columns } else { visible_end(cells, columns) };
    let mut text = String::new();
    for col in 0..end {
        cell(&cells[Column(col)], style, &mut text);
    }
    let blank = !wrapped && end == 0;
    if !wrapped {
        text.push_str("\x1b[0m\r\n");
        *style = Style::DEFAULT;
    }
    Row { text, blank }
}

/// Columns up to the last one with text or a non-default look.
fn visible_end(cells: &alacritty_terminal::grid::Row<Cell>, columns: usize) -> usize {
    (0..columns)
        .rev()
        .find(|&col| {
            let c = &cells[Column(col)];
            !c.flags.contains(Flags::WIDE_CHAR_SPACER) && !(c.c == ' ' && Style::of(c) == Style::DEFAULT)
        })
        .map_or(0, |col| col + 1)
}

fn cell(cell: &Cell, style: &mut Style, out: &mut String) {
    if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
        return;
    }
    let now = Style::of(cell);
    if now != *style {
        out.push_str(&now.sgr());
        *style = now;
    }
    out.push(cell.c);
    for &z in cell.zerowidth().unwrap_or(&[]) {
        out.push(z);
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    fn term_with(cols: usize, input: &str) -> Term<VoidListener> {
        let config = Config { scrolling_history: 1000, ..Default::default() };
        let mut term = Term::new(config, &TermSize::new(cols, 5), VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, input.as_bytes());
        term
    }

    #[test]
    fn caps_at_max_lines() {
        let input: Vec<String> = (0..30).map(|i| format!("line {i}")).collect();
        let term = term_with(40, &input.join("\r\n"));
        let text = dump(&term, 4).unwrap();
        assert_eq!(text, "line 26\x1b[0m\r\nline 27\x1b[0m\r\nline 28\x1b[0m\r\nline 29\x1b[0m\r\n");
    }

    #[test]
    fn keeps_colour_and_joins_wrapped_lines() {
        let term = term_with(10, "\x1b[31mred\x1b[0m\r\n0123456789abc");
        let text = dump(&term, 100).unwrap();
        assert_eq!(text, "\x1b[0;31mred\x1b[0m\r\n0123456789abc\x1b[0m\r\n");
    }

    #[test]
    fn skips_alt_screen_and_empty() {
        assert!(dump(&term_with(10, "\x1b[?1049hvim"), 100).is_none());
        assert!(dump(&term_with(10, ""), 100).is_none());
    }
}
