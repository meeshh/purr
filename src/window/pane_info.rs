//! Panes as the `purr pane` command sees them: listed, read and typed into from outside.

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::Term;

use crate::input;
use crate::pane::{Pane, PaneId};

use super::OsWindow;

/// The most lines `purr pane read` returns, the scrollback's size.
const MAX_READ_LINES: usize = crate::config::SCROLLBACK_LINES;

/// One pane in `purr pane list`.
pub struct PaneInfo {
    pub id: PaneId,
    pub workspace: String,
    /// The tab's number in its workspace, from 1.
    pub tab: usize,
    pub state: &'static str,
    pub agent: &'static str,
    pub title: String,
    pub cwd: String,
}

impl PaneInfo {
    /// One line of `purr pane list`: tab-separated, with tabs and line breaks in titles replaced.
    pub fn line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.id,
            clean(&self.workspace),
            self.tab,
            self.state,
            self.agent,
            clean(&self.title),
            clean(&self.cwd)
        )
    }
}

impl OsWindow {
    /// Every pane of the window, workspace by workspace and tab by tab.
    pub fn pane_infos(&self) -> Vec<PaneInfo> {
        let placed = self
            .workspaces
            .iter()
            .flat_map(|ws| ws.tabs.iter().enumerate().flat_map(move |(t, tab)| tab.panes.iter().map(move |&id| (ws, t, id))));
        placed
            .filter_map(|(ws, t, id)| {
                let p = self.panes.get(&id)?;
                Some(PaneInfo {
                    id,
                    workspace: ws.name.clone(),
                    tab: t + 1,
                    state: p.agent.state.name(),
                    agent: p.agent.kind.map_or("-", |k| k.key),
                    title: p.title.clone(),
                    cwd: p.cwd().map(|c| c.display().to_string()).unwrap_or_default(),
                })
            })
            .collect()
    }

    /// The last `lines` lines of a pane's text, or what it shows on screen when `None`.
    pub fn read_pane(&self, id: PaneId, lines: Option<usize>) -> Option<String> {
        let pane = self.panes.get(&id)?;
        Some(last_lines(&pane.term.lock(), lines))
    }

    /// Types `text` into a pane as a paste (bracketed when the program asked), then Return when `enter`.
    pub fn send_to_pane(&mut self, id: PaneId, text: &str, enter: bool) -> bool {
        let Some(pane) = self.panes.get_mut(&id) else { return false };
        type_into(pane, text, enter);
        pane.agent.on(crate::agents::Signal::Input, std::time::Instant::now());
        self.window.request_redraw();
        true
    }
}

fn type_into(pane: &Pane, text: &str, enter: bool) {
    let mode = {
        let mut term = pane.term.lock();
        term.scroll_display(Scroll::Bottom);
        *term.mode()
    };
    if !text.is_empty() {
        pane.write(input::paste_bytes(text, mode));
    }
    if enter {
        pane.write(&b"\r"[..]);
    }
}

/// The text of the last `lines` lines up to the bottom of the screen (the screen when `None`), without the
/// blank lines below the last text.
fn last_lines<T>(term: &Term<T>, lines: Option<usize>) -> String {
    let bottom = term.bottommost_line();
    let want = lines.unwrap_or_else(|| term.screen_lines()).clamp(1, MAX_READ_LINES);
    let top = Line((bottom.0 + 1 - want as i32).max(term.topmost_line().0));
    let text = term.bounds_to_string(Point::new(top, Column(0)), Point::new(bottom, term.last_column()));
    let trimmed: Vec<&str> = text.lines().map(str::trim_end).collect();
    let last = trimmed.iter().rposition(|l| !l.is_empty()).map_or(0, |i| i + 1);
    trimmed[..last].join("\n")
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    fn term(text: &str) -> Term<VoidListener> {
        let config = Config { scrolling_history: 100, ..Default::default() };
        let mut term = Term::new(config, &TermSize::new(20, 3), VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, text.as_bytes());
        term
    }

    #[test]
    fn reads_the_screen_or_the_last_lines() {
        let t = term("one\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_eq!(last_lines(&t, None), "three\nfour\nfive");
        assert_eq!(last_lines(&t, Some(2)), "four\nfive");
        assert_eq!(last_lines(&t, Some(100)), "one\ntwo\nthree\nfour\nfive");
        assert_eq!(last_lines(&t, Some(0)), "five");
    }

    #[test]
    fn blank_lines_below_the_text_are_dropped() {
        let t = term("$ ls");
        assert_eq!(last_lines(&t, None), "$ ls");
    }

    #[test]
    fn list_lines_keep_their_columns() {
        let info = PaneInfo {
            id: 4,
            workspace: "api".into(),
            tab: 2,
            state: "done",
            agent: "claude",
            title: "a\ttitle\n".into(),
            cwd: "/tmp".into(),
        };
        assert_eq!(info.line(), "4\tapi\t2\tdone\tclaude\ta title \t/tmp");
    }
}
