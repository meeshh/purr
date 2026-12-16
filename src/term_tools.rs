//! Things done to a pane's terminal on request: putting stuck modes back, and its text as one string.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

/// What a program that crashed or was killed may leave on: mouse reporting, focus events, bracketed paste,
/// application cursor and keypad keys, the alternate screen, the kitty keyboard protocol, a hidden cursor, a
/// scroll region, colours and the line-drawing charset. The scroll region is reset between a cursor save and
/// restore, since resetting it moves the cursor home. The screen's text stays as it is.
const RESET_MODES: &[u8] = b"\x1b[?1049l\
\x1b[?9l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1015l\
\x1b[?1004l\x1b[?2004l\x1b[?1l\x1b>\
\x1b[=0;1u\
\x1b[?25h\x1b[?7h\
\x1b7\x1b[r\x1b8\
\x1b[0m\x1b(B";

/// Turns off the modes a program left on, as if it had cleaned up after itself. The shell keeps running.
pub fn reset_modes<T: EventListener>(term: &mut Term<T>) {
    Processor::<StdSyncHandler>::new().advance(term, RESET_MODES);
}

/// Everything the pane holds, from the top of the scrollback to the bottom of the screen, without the
/// blank lines below the last text.
pub fn all_text<T>(term: &Term<T>) -> String {
    let start = Point::new(term.topmost_line(), Column(0));
    let end = Point::new(term.bottommost_line(), term.last_column());
    let text = term.bounds_to_string(start, end);
    let trimmed: Vec<&str> = text.lines().map(str::trim_end).collect();
    let last = trimmed.iter().rposition(|l| !l.is_empty()).map_or(0, |i| i + 1);
    trimmed[..last].join("\n")
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::term::{Config, TermMode};

    use super::*;

    fn term() -> Term<VoidListener> {
        let config = Config { scrolling_history: 100, kitty_keyboard: true, ..Default::default() };
        Term::new(config, &TermSize::new(20, 4), VoidListener)
    }

    fn feed(term: &mut Term<VoidListener>, bytes: &[u8]) {
        Processor::<StdSyncHandler>::new().advance(term, bytes);
    }

    #[test]
    fn reset_turns_stuck_modes_off_and_keeps_the_text() {
        let mut t = term();
        feed(&mut t, b"$ vim\r\n\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?1h\x1b[?25l\x1b[>1u\x1b[?1004h");
        let stuck = TermMode::MOUSE_REPORT_CLICK
            | TermMode::SGR_MOUSE
            | TermMode::BRACKETED_PASTE
            | TermMode::APP_CURSOR
            | TermMode::FOCUS_IN_OUT
            | TermMode::DISAMBIGUATE_ESC_CODES;
        assert!(t.mode().contains(stuck));
        let cursor = t.grid().cursor.point;
        reset_modes(&mut t);
        assert!(!t.mode().intersects(stuck));
        assert!(t.mode().contains(TermMode::SHOW_CURSOR));
        assert_eq!(t.grid().cursor.point, cursor);
        assert_eq!(all_text(&t), "$ vim");
    }

    #[test]
    fn reset_leaves_the_alternate_screen() {
        let mut t = term();
        feed(&mut t, b"$ top\r\n\x1b[?1049hTOP");
        assert!(t.mode().contains(TermMode::ALT_SCREEN));
        reset_modes(&mut t);
        assert!(!t.mode().contains(TermMode::ALT_SCREEN));
        assert_eq!(all_text(&t), "$ top");
    }

    #[test]
    fn all_text_covers_the_scrollback() {
        let mut t = term();
        feed(&mut t, b"one\r\ntwo  \r\nthree\r\nfour\r\nfive\r\nsix");
        assert_eq!(all_text(&t), "one\ntwo\nthree\nfour\nfive\nsix");
        assert_eq!(all_text(&term()), "");
    }
}
