//! The scrollback search as the window shows it: the bar at the bottom of the pane, its keys and the matches' colours.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::Match;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::FontStyle;
use crate::gpu::Instance;
use crate::layout::Rect;
use crate::pane::{EventProxy, PaneId};
use crate::search::{Case, Search};

use super::draw::{Painter, Text};
use super::{AppRequest, OsWindow, clip, rgba};

/// The open search: which pane it looks in, and its query and matches.
pub(super) struct PaneSearch {
    pub pane: PaneId,
    pub s: Search,
}

/// The matches on screen, for colouring cells.
pub(super) struct Tints {
    visible: Vec<Match>,
    current: Option<Match>,
}

impl Tints {
    /// What to draw the cell at `p` with if it is in a match: its text colour (`None` keeps the cell's own) and
    /// its background.
    pub fn at(&self, p: Point) -> Option<(Option<Rgb>, Rgb)> {
        if self.current.as_ref().is_some_and(|m| m.contains(&p)) {
            Some((Some(theme::CURSOR_TEXT), config::SEARCH_CURRENT_BG))
        } else if self.visible.iter().any(|m| m.contains(&p)) {
            Some((None, config::SEARCH_MATCH_BG))
        } else {
            None
        }
    }
}

/// The right end of the search bar: the options that aren't the default, then where you are among the matches.
fn status(s: &Search) -> String {
    let options = s.options();
    let mut parts: Vec<String> = Vec::new();
    if options.regex {
        parts.push("regex".into());
    }
    match options.case {
        Case::Smart => {}
        Case::Match => parts.push("match case".into()),
        Case::Ignore => parts.push("ignore case".into()),
    }
    let count = match (s.position(), s.query().is_empty()) {
        _ if s.is_invalid() => Some("bad pattern".to_string()),
        (Some((n, total)), _) => Some(format!("{n}/{total}")),
        (None, false) => Some("no matches".to_string()),
        (None, true) => None,
    };
    parts.extend(count);
    parts.join(" · ")
}

/// Searches again after the query changed.
fn requery(s: &mut Search, term: &mut Term<EventProxy>) {
    let q = s.query().to_string();
    s.set_query(term, &q);
}

impl OsWindow {
    /// Opens the search bar on the active pane; if it is already open there, its query stays.
    pub(super) fn open_search(&mut self) {
        let Some(pane) = self.active_pane_id() else { return };
        if self.in_git_tab() || self.search.as_ref().is_some_and(|ps| ps.pane == pane) {
            return;
        }
        self.search = Some(PaneSearch { pane, s: Search::default() });
    }

    /// Closes the search and takes its pane back to the bottom.
    pub(super) fn close_search(&mut self) {
        if let Some(ps) = self.search.take()
            && let Some(pane) = self.panes.get(&ps.pane)
        {
            pane.term.lock().scroll_display(Scroll::Bottom);
        }
        self.window.request_redraw();
    }

    /// Whether the keys go to a search bar: it is open on the pane you are in.
    pub(super) fn search_active(&self) -> bool {
        self.search.as_ref().is_some_and(|ps| self.active_pane_id() == Some(ps.pane))
    }

    pub(super) fn search_key(&mut self, event: &KeyEvent) -> Option<AppRequest> {
        let shift = self.modifiers.shift_key();
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.close_search(),
            Key::Named(NamedKey::Enter) => self.with_search(|s, term| s.step(term, !shift)),
            Key::Named(NamedKey::Backspace) => self.with_search(|s, term| {
                s.backspace();
                requery(s, term);
            }),
            Key::Character(c)
                if crate::bindings::primary_held(self.modifiers) && !(self.modifiers.super_key() && self.modifiers.control_key()) =>
            {
                match c.to_lowercase().as_str() {
                    "r" => self.with_search(Search::toggle_regex),
                    "i" => self.with_search(Search::cycle_case),
                    _ => {}
                }
            }
            _ => {
                let mods = self.modifiers;
                if !mods.super_key()
                    && !mods.control_key()
                    && let Some(text) = event.text.as_ref()
                {
                    self.search_text(text);
                }
            }
        }
        None
    }

    /// Types `text` into the search bar, as the keyboard or an input method does.
    pub(super) fn search_text(&mut self, text: &str) {
        if text.is_empty() || text.chars().any(char::is_control) {
            return;
        }
        self.with_search(|s, term| {
            s.push(text);
            requery(s, term);
        });
    }

    /// Runs `f` on the search and its pane's terminal, then redraws.
    fn with_search(&mut self, f: impl FnOnce(&mut Search, &mut Term<EventProxy>)) {
        if let Some(ps) = self.search.as_mut()
            && let Some(pane) = self.panes.get(&ps.pane)
        {
            let mut term = pane.term.lock();
            f(&mut ps.s, &mut term);
        }
        self.window.request_redraw();
    }

    /// The matches on screen in pane `id`, if the search is on it.
    pub(super) fn search_tints(&mut self, id: PaneId, term: &Term<EventProxy>) -> Option<Tints> {
        let ps = self.search.as_mut().filter(|ps| ps.pane == id)?;
        let visible = ps.s.visible(term);
        let current = visible.iter().find(|m| ps.s.is_current(m)).cloned();
        Some(Tints { visible, current })
    }

    /// The search bar over the bottom row of its pane: the query on the left, the match count on the right.
    pub(super) fn draw_search_bar(&mut self, p: &mut Painter) {
        let Some(ps) = &self.search else { return };
        let query = ps.s.query().to_string();
        let status = status(&ps.s);
        let Some(g) = self.geometry.get(&ps.pane).copied() else { return };
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let area = Rect::new(g.text.x, g.text.y + g.text.h - ch, g.text.w, ch);
        let cols = (area.w / cw) as usize;
        let status_cols = status.chars().count();
        let query_cols = cols.saturating_sub(status_cols + 3);
        let used = clip(&query, query_cols).chars().count();
        p.back.push(Instance::rect(area, rgba(config::PALETTE_BG, 1.0)));
        p.back.push(Instance::rect(Rect::new(area.x, area.y, area.w, 1.0), rgba(config::PALETTE_BORDER, 1.0)));
        p.back.push(Instance::rect(Rect::new(area.x + cw + used as f32 * cw, area.y, 2.0, ch), rgba(theme::CURSOR, 1.0)));
        let dim = theme::dim(theme::FOREGROUND);
        let text = if query.is_empty() {
            Text {
                at: [area.x + cw * 1.5, area.y],
                text: "Search the scrollback (cmd+r regex, cmd+i case)",
                color: dim,
                style: FontStyle::Regular,
                max_cols: query_cols,
            }
        } else {
            Text { at: [area.x + cw, area.y], text: &query, color: theme::FOREGROUND, style: FontStyle::Regular, max_cols: query_cols }
        };
        self.draw_text(p, &text);
        let at = [area.x + area.w - (status_cols + 1) as f32 * cw, area.y];
        self.draw_text(p, &Text { at, text: &status, color: dim, style: FontStyle::Regular, max_cols: status_cols });
    }
}
