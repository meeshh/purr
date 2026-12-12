//! The mouse: every frame records where each section and the [0] view were drawn, and a click or a wheel turn
//! at a cell is looked up in them.

use super::{GitView, Section};

/// What an area of the frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitKind {
    /// A section's list, whose first visible row is item `first`.
    List { section: Section, first: usize },
    /// The [0] view.
    Main,
}

/// An area of the frame, in cells; the first row is the heading.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub row: usize,
    pub rows: usize,
    pub col: usize,
    pub cols: usize,
    pub kind: HitKind,
}

impl Hit {
    fn contains(&self, row: usize, col: usize) -> bool {
        (self.row..self.row + self.rows).contains(&row) && (self.col..self.col + self.cols).contains(&col)
    }
}

impl GitView {
    fn hit_at(&self, row: usize, col: usize) -> Option<Hit> {
        self.hits.iter().find(|h| h.contains(row, col)).copied()
    }

    /// Whether the mouse should be ignored: a dialog or the search line has the keyboard.
    fn mouse_blocked(&self) -> bool {
        self.repo.is_none() || self.modal.is_some() || self.search.as_ref().is_some_and(|s| s.typing)
    }

    /// A left click at a cell of the last frame.
    pub fn click(&mut self, row: usize, col: usize) {
        if self.mouse_blocked() {
            return;
        }
        let Some(hit) = self.hit_at(row, col) else { return };
        match hit.kind {
            // A click on a heading selects nothing.
            HitKind::List { .. } | HitKind::Main if row <= hit.row => {}
            HitKind::List { section, first } => self.click_list(section, first + row - hit.row - 1),
            HitKind::Main => self.click_main(hit, row),
        }
    }

    /// Selects item `item` of a section.
    fn click_list(&mut self, section: Section, item: usize) {
        self.leave_main();
        self.switch_to(section);
        self.cursors[section.index()] = item.min(self.len(section).saturating_sub(1));
        self.follow_selection();
    }

    /// A click in the [0] view: on a change it starts staging with the cursor there; among conflicts it picks one.
    fn click_main(&mut self, hit: Hit, row: usize) {
        let line = self.main.scroll + row - hit.row - 1;
        if self.main.conflict.is_some() {
            return self.main.select_conflict_at(line);
        }
        if let Some(spot) = self.main.click_spot(line) {
            self.in_main = true;
            self.main.set_cursor_to(spot);
        }
    }

    /// The wheel at a cell: `lines` is positive going up. Over [0] it scrolls; over a list it moves the cursor.
    pub fn wheel(&mut self, row: usize, col: usize, lines: isize) {
        if self.mouse_blocked() {
            return;
        }
        match self.hit_at(row, col).map(|h| h.kind) {
            Some(HitKind::Main) => self.main.scroll = self.main.scroll.saturating_add_signed(-lines),
            Some(HitKind::List { section, .. }) => {
                self.leave_main();
                self.switch_to(section);
                self.move_cursor(-lines);
            }
            None => {}
        }
    }
}
