//! `/` in a list: type to jump to the first row that contains the text, enter to keep the search and step
//! through the matches with `n` and `N`.

use crate::config::theme::{self, Rgb};

use super::{GitView, Key, Section};

pub struct Search {
    pub query: String,
    /// Still being typed; the keys go to the query.
    pub typing: bool,
    pub section: Section,
    /// Where the cursor was when the search began, for esc and for where the first match is looked for.
    pub origin: usize,
}

/// The rows whose text contains `query`, ignoring case.
pub fn find_matches(rows: &[String], query: &str) -> Vec<usize> {
    let needle = query.to_lowercase();
    rows.iter().enumerate().filter(|(_, r)| r.to_lowercase().contains(&needle)).map(|(i, _)| i).collect()
}

/// The first match at or after `from`, wrapping around to the first one.
pub fn first_from(matches: &[usize], from: usize) -> Option<usize> {
    matches.iter().copied().find(|m| *m >= from).or_else(|| matches.first().copied())
}

/// The match after `at`, wrapping around (or before it when `forward` is false).
fn step_from(matches: &[usize], at: usize, forward: bool) -> Option<usize> {
    if forward {
        matches.iter().copied().find(|m| *m > at).or_else(|| matches.first().copied())
    } else {
        matches.iter().copied().rev().find(|m| *m < at).or_else(|| matches.last().copied())
    }
}

impl GitView {
    /// The text of each row of a section, as drawn.
    fn row_texts(&self, section: Section) -> Vec<String> {
        self.section_content(section).1.iter().map(|item| item.0.iter().map(|(t, _)| t.as_str()).collect()).collect()
    }

    fn search_matches(&self) -> Vec<usize> {
        self.search.as_ref().map(|s| find_matches(&self.row_texts(s.section), &s.query)).unwrap_or_default()
    }

    pub(super) fn start_search(&mut self) {
        if self.section != Section::Status {
            self.search = Some(Search { query: String::new(), typing: true, section: self.section, origin: self.cursor() });
        }
    }

    /// Keys while the query is being typed.
    pub(super) fn search_key(&mut self, key: Key) {
        match key {
            Key::Char(c) => self.edit_query(|q| q.push(c)),
            Key::Backspace => self.edit_query(|q| {
                q.pop();
            }),
            Key::Enter => {
                if let Some(s) = &mut self.search {
                    s.typing = false;
                }
            }
            Key::Esc => self.cancel_search(),
            _ => {}
        }
    }

    fn edit_query(&mut self, edit: impl FnOnce(&mut String)) {
        let Some(s) = &mut self.search else { return };
        edit(&mut s.query);
        let (section, origin) = (s.section, s.origin);
        let target = first_from(&self.search_matches(), origin);
        self.move_to(section, target.unwrap_or(origin));
    }

    fn cancel_search(&mut self) {
        if let Some(s) = self.search.take() {
            self.move_to(s.section, s.origin);
        }
    }

    fn move_to(&mut self, section: Section, row: usize) {
        self.cursors[section.index()] = row;
        self.follow_selection();
    }

    /// Keys while a search is kept: `n`, `N` and esc. False when the key is not one of them.
    pub(super) fn kept_search_key(&mut self, key: Key) -> bool {
        let Some(s) = &self.search else { return false };
        let section = s.section;
        match key {
            Key::Char(c @ ('n' | 'N')) => {
                let next = step_from(&self.search_matches(), self.cursor(), c == 'n');
                if let Some(row) = next {
                    self.move_to(section, row);
                }
            }
            Key::Esc => self.search = None,
            _ => return false,
        }
        true
    }

    /// The bottom line while a search is on: what is typed, or how the matches stand. None with no search.
    pub(super) fn search_bar(&self) -> Option<(String, Rgb)> {
        let s = self.search.as_ref()?;
        let matches = self.search_matches();
        if s.typing {
            let color = if matches.is_empty() && !s.query.is_empty() { theme::ANSI[1] } else { theme::ACCENT };
            let tail = if color == theme::ANSI[1] { "  no match" } else { "" };
            return Some((format!("/{}{tail}", s.query), color));
        }
        if matches.is_empty() {
            return Some((format!("/{} · no match · esc clear", s.query), theme::ANSI[1]));
        }
        let at = matches.iter().position(|m| *m >= self.cursor()).map_or(1, |i| i + 1);
        Some((format!("/{} · {at} of {} · n next · N previous · esc clear", s.query, matches.len()), theme::ANSI[4]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn matches_ignore_case() {
        let r = rows(&["src/Main.rs", "README.md", "src/main_view.rs"]);
        assert_eq!(find_matches(&r, "MAIN"), vec![0, 2]);
        assert!(find_matches(&r, "zzz").is_empty());
        assert_eq!(find_matches(&r, "").len(), 3);
    }

    #[test]
    fn the_first_match_wraps_around() {
        let m = [1, 4, 6];
        assert_eq!(first_from(&m, 0), Some(1));
        assert_eq!(first_from(&m, 4), Some(4));
        assert_eq!(first_from(&m, 5), Some(6));
        assert_eq!(first_from(&m, 7), Some(1));
        assert_eq!(first_from(&[], 3), None);
    }

    #[test]
    fn stepping_wraps_both_ways() {
        let m = [1, 4, 6];
        assert_eq!(step_from(&m, 4, true), Some(6));
        assert_eq!(step_from(&m, 6, true), Some(1));
        assert_eq!(step_from(&m, 4, false), Some(1));
        assert_eq!(step_from(&m, 1, false), Some(6));
    }
}
