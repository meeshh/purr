//! Searching a pane's scrollback: the query, its matches and which one is current.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// Escapes regex metacharacters, so the query is searched for as plain text.
pub fn escape(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for c in query.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The most matches a search collects. A pattern that matches everywhere (`.`, or an empty match) stops here.
const MAX_MATCHES: usize = 10_000;

/// How a search treats letter case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    /// Case-insensitive unless the query has a capital letter (alacritty's smart case).
    #[default]
    Smart,
    Match,
    Ignore,
}

impl Case {
    fn next(self) -> Self {
        match self {
            Case::Smart => Case::Match,
            Case::Match => Case::Ignore,
            Case::Ignore => Case::Smart,
        }
    }
}

/// How the query is read: plain text or a regular expression, and how it treats case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub regex: bool,
    pub case: Case,
}

/// The pattern alacritty's search is built from: the query escaped unless it is a regex, with a flag that
/// overrides smart case when the case is forced.
fn pattern(query: &str, options: Options) -> String {
    let body = if options.regex { query.to_string() } else { escape(query) };
    match options.case {
        Case::Smart => body,
        Case::Match => format!("(?-i:{body})"),
        Case::Ignore => format!("(?i:{body})"),
    }
}

/// A search: the typed query, every match of it in the scrollback and the one the view is on.
#[derive(Default)]
pub struct Search {
    query: String,
    options: Options,
    regex: Option<RegexSearch>,
    matches: Vec<Match>,
    current: Option<usize>,
}

impl Search {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// Whether the query is a regex that doesn't compile.
    pub fn is_invalid(&self) -> bool {
        !self.query.is_empty() && self.regex.is_none()
    }

    /// Switches between plain text and a regex, and searches again.
    pub fn toggle_regex<T: EventListener>(&mut self, term: &mut Term<T>) {
        self.options.regex = !self.options.regex;
        let q = self.query.clone();
        self.set_query(term, &q);
    }

    /// Goes from smart case to matching case to ignoring it, and searches again.
    pub fn cycle_case<T: EventListener>(&mut self, term: &mut Term<T>) {
        self.options.case = self.options.case.next();
        let q = self.query.clone();
        self.set_query(term, &q);
    }

    pub fn push(&mut self, s: &str) {
        self.query.push_str(s);
    }

    pub fn backspace(&mut self) {
        self.query.pop();
    }

    /// Searches for `q`, makes the match nearest above the cursor current and scrolls to it.
    pub fn set_query<T: EventListener>(&mut self, term: &mut Term<T>, q: &str) {
        self.query = q.to_string();
        self.regex = if q.is_empty() { None } else { RegexSearch::new(&pattern(q, self.options)).ok() };
        self.matches.clear();
        self.current = None;
        let Some(regex) = self.regex.as_mut() else { return };
        self.matches = all_matches(term, regex);
        self.current = nearest_at_or_before(&self.matches, term.grid().cursor.point).or(self.matches.len().checked_sub(1));
        self.scroll_to_current(term);
    }

    /// Moves to the previous (`back`, higher up) or next match, wrapping round.
    pub fn step<T: EventListener>(&mut self, term: &mut Term<T>, back: bool) {
        let from = self.current_match().map_or(term.grid().cursor.point, |m| *m.start());
        let Some(regex) = self.regex.as_mut() else { return };
        self.matches = all_matches(term, regex);
        self.current = step_from(&self.matches, from, back);
        self.scroll_to_current(term);
    }

    fn scroll_to_current<T: EventListener>(&self, term: &mut Term<T>) {
        if let Some(m) = self.current_match() {
            term.scroll_to_point(*m.start());
        }
    }

    /// The current match's place among all: `(number, total)`, counting from 1.
    pub fn position(&self) -> Option<(usize, usize)> {
        self.current.map(|i| (i + 1, self.matches.len()))
    }

    /// The matches within what the pane shows now.
    pub fn visible<T>(&mut self, term: &Term<T>) -> Vec<Match> {
        let Some(regex) = self.regex.as_mut() else { return Vec::new() };
        let offset = term.grid().display_offset() as i32;
        let start = Point::new(Line(-offset), Column(0));
        let end = Point::new(Line(term.screen_lines() as i32 - 1 - offset), term.last_column());
        RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_MATCHES).collect()
    }

    pub fn current_match(&self) -> Option<&Match> {
        self.current.and_then(|i| self.matches.get(i))
    }

    pub fn is_current(&self, m: &Match) -> bool {
        self.current_match().is_some_and(|c| c.start() == m.start() && c.end() == m.end())
    }
}

/// Every match from the top of the scrollback to the bottom of the screen.
fn all_matches<T>(term: &Term<T>, regex: &mut RegexSearch) -> Vec<Match> {
    let start = Point::new(term.topmost_line(), Column(0));
    let end = Point::new(term.bottommost_line(), term.last_column());
    RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_MATCHES).collect()
}

/// The last match starting at or before `p`.
fn nearest_at_or_before(matches: &[Match], p: Point) -> Option<usize> {
    matches.iter().rposition(|m| *m.start() <= p)
}

/// The match before (`back`) or after `from`, wrapping round when there is none.
fn step_from(matches: &[Match], from: Point, back: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    if back {
        matches.iter().rposition(|m| *m.start() < from).or(Some(matches.len() - 1))
    } else {
        matches.iter().position(|m| *m.start() > from).or(Some(0))
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    fn term_with(lines: &[&str]) -> Term<VoidListener> {
        let config = Config { scrolling_history: 1000, ..Default::default() };
        let mut term = Term::new(config, &TermSize::new(40, 10), VoidListener);
        let mut parser = Processor::<StdSyncHandler>::new();
        parser.advance(&mut term, lines.join("\r\n").as_bytes());
        term
    }

    fn found(lines: &[&str], query: &str) -> usize {
        let term = term_with(lines);
        let mut regex = RegexSearch::new(&escape(query)).unwrap();
        all_matches(&term, &mut regex).len()
    }

    fn at(line: i32, col: usize) -> Match {
        Point::new(Line(line), Column(col))..=Point::new(Line(line), Column(col + 1))
    }

    #[test]
    fn finds_matches_in_the_scrollback() {
        let owned: Vec<String> = (0..50).map(|i| if i == 3 { "an error here".to_string() } else { format!("line {i}") }).collect();
        let lines: Vec<&str> = owned.iter().map(String::as_str).collect();
        let term = term_with(&lines);
        let mut regex = RegexSearch::new("error").unwrap();
        let matches = all_matches(&term, &mut regex);
        assert_eq!(matches.len(), 1);
        assert!(matches[0].start().line.0 < 0);
    }

    #[test]
    fn smart_case() {
        let lines = ["ERROR", "error", "Error"];
        assert_eq!(found(&lines, "error"), 3);
        assert_eq!(found(&lines, "Error"), 1);
    }

    #[test]
    fn query_is_plain_text() {
        assert_eq!(found(&["axb", "a.b"], "a.b"), 1);
        assert_eq!(found(&["x (x) x"], "(x)"), 1);
        assert_eq!(escape("a.b"), "a\\.b");
    }

    fn searched(lines: &[&str], query: &str, options: Options) -> Search {
        let mut term = term_with(lines);
        let mut s = Search { options, ..Search::default() };
        s.set_query(&mut term, query);
        s
    }

    fn total(s: &Search) -> usize {
        s.position().map_or(0, |(_, n)| n)
    }

    #[test]
    fn regex_queries() {
        let lines = ["error 42", "error x", "warning 7"];
        let regex = Options { regex: true, ..Options::default() };
        assert_eq!(total(&searched(&lines, r"\d+", regex)), 2);
        assert_eq!(total(&searched(&lines, "error|warning", regex)), 3);
        assert_eq!(total(&searched(&lines, "error|warning", Options::default())), 0);
        let bad = searched(&lines, "(unclosed", regex);
        assert!(bad.is_invalid());
        assert_eq!(bad.position(), None);
        assert!(!searched(&lines, "(unclosed", Options::default()).is_invalid());
    }

    #[test]
    fn forced_case() {
        let lines = ["ERROR", "error", "Error"];
        let with = |case| Options { case, ..Options::default() };
        assert_eq!(total(&searched(&lines, "error", with(Case::Match))), 1);
        assert_eq!(total(&searched(&lines, "Error", with(Case::Ignore))), 3);
        assert_eq!(total(&searched(&lines, "Error", with(Case::Smart))), 1);
        assert_eq!(Case::Ignore.next(), Case::Smart);
    }

    #[test]
    fn matches_everywhere_are_capped() {
        let owned: Vec<String> = (0..400).map(|_| "x".repeat(39)).collect();
        let lines: Vec<&str> = owned.iter().map(String::as_str).collect();
        let s = searched(&lines, ".", Options { regex: true, ..Options::default() });
        assert_eq!(total(&s), MAX_MATCHES);
    }

    #[test]
    fn empty_query_has_no_matches() {
        let mut term = term_with(&["error"]);
        let mut s = Search::default();
        s.set_query(&mut term, "");
        assert_eq!(s.position(), None);
        assert!(s.visible(&term).is_empty());
    }

    #[test]
    fn step_from_wraps_both_ways() {
        let m = [at(1, 0), at(2, 0), at(3, 0)];
        assert_eq!(step_from(&m, *m[1].start(), true), Some(0));
        assert_eq!(step_from(&m, *m[0].start(), true), Some(2));
        assert_eq!(step_from(&m, *m[1].start(), false), Some(2));
        assert_eq!(step_from(&m, *m[2].start(), false), Some(0));
        assert_eq!(step_from(&[], *m[0].start(), false), None);
    }

    #[test]
    fn nearest_picks_the_match_above() {
        let m = [at(1, 0), at(4, 0), at(8, 0)];
        assert_eq!(nearest_at_or_before(&m, Point::new(Line(5), Column(0))), Some(1));
        assert_eq!(nearest_at_or_before(&m, Point::new(Line(0), Column(0))), None);
    }

    #[test]
    fn position_counts() {
        let mut term = term_with(&["error one", "error two", "error three"]);
        let mut s = Search::default();
        s.set_query(&mut term, "error");
        assert_eq!(s.position(), Some((3, 3)));
        s.step(&mut term, true);
        assert_eq!(s.position(), Some((2, 3)));
        s.step(&mut term, false);
        s.step(&mut term, false);
        assert_eq!(s.position(), Some((1, 3)));
    }
}
