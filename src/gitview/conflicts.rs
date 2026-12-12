//! Resolving a merge conflict in the [0] view: the file as it is on disk, with the conflict under the cursor
//! picked out, and keys that keep ours, theirs or both for it.

use crate::config::theme;
use crate::git::conflict::{Conflict, Pick, find};
use crate::git::ops::Op;

use super::main_view::{MainView, Row, Side};
use super::model::Target;
use super::{GitView, Key};

const MARKERS: [&str; 4] = ["<<<<<<<", "=======", ">>>>>>>", "|||||||"];

impl MainView {
    pub fn conflicts(&self) -> Vec<Conflict> {
        find(self.text(Side::Unstaged))
    }

    /// Enters conflict mode if the file still has conflicts.
    pub fn start_conflicts(&mut self) -> bool {
        let any = !self.conflicts().is_empty();
        if any {
            self.conflict = Some(0);
        }
        any
    }

    /// After new content: the cursor kept in range, or conflict mode left when nothing is left to resolve.
    pub(super) fn reconcile_conflict(&mut self) {
        if let Some(c) = self.conflict {
            let n = self.conflicts().len();
            self.conflict = (n > 0).then(|| c.min(n - 1));
        }
    }

    pub fn step_conflict(&mut self, delta: isize) {
        let n = self.conflicts().len() as isize;
        if let Some(c) = &mut self.conflict {
            *c = (*c as isize + delta).clamp(0, (n - 1).max(0)) as usize;
        }
    }

    /// Puts the cursor on the conflict that covers line `line`, if one does.
    pub fn select_conflict_at(&mut self, line: usize) {
        if let Some(i) = self.conflicts().iter().position(|c| (c.start..=c.end).contains(&line)) {
            self.conflict = Some(i);
        }
    }

    /// The file's lines, the conflicts coloured and the one at `selected` marked.
    pub(super) fn conflict_rows(&self, selected: usize) -> Vec<Row> {
        let found = find(self.text(Side::Unstaged));
        self.text(Side::Unstaged)
            .lines()
            .enumerate()
            .map(|(i, line)| {
                let mut row = Row::plain(line, theme::FOREGROUND, false);
                if let Some(n) = found.iter().position(|c| (c.start..=c.end).contains(&i)) {
                    (row.color, row.bold) = conflict_color(&found[n], i, line);
                    row.selected = n == selected;
                }
                row
            })
            .collect()
    }

    fn conflict_path(&self) -> Option<String> {
        match &self.target {
            Some(Target::File { path, .. }) => Some(path.clone()),
            _ => None,
        }
    }
}

/// Markers bold yellow, ours green, theirs blue, the diff3 base dimmed.
fn conflict_color(c: &Conflict, line_no: usize, line: &str) -> (theme::Rgb, bool) {
    if MARKERS.iter().any(|m| line.starts_with(m)) {
        (theme::ANSI[3], true)
    } else if c.ours.contains(&line_no) {
        (theme::ANSI[2], false)
    } else if c.theirs.contains(&line_no) {
        (theme::ANSI[4], false)
    } else {
        (theme::dim(theme::FOREGROUND), false)
    }
}

impl GitView {
    /// Enter on a conflicted file: resolve its conflicts one by one, if the markers are still there.
    pub(super) fn start_resolving(&mut self) {
        if self.main.content.is_none() {
            return;
        }
        if self.main.start_conflicts() {
            self.in_main = true;
        } else {
            self.say("No conflict markers left: space stages the file", false);
        }
    }

    pub(super) fn conflict_key(&mut self, key: Key) {
        match key {
            Key::Esc | Key::Left | Key::Char('h' | 'q') => self.leave_main(),
            Key::Down | Key::Char('j') => self.main.step_conflict(1),
            Key::Up | Key::Char('k') => self.main.step_conflict(-1),
            Key::Char('o') => self.resolve(Pick::Ours),
            Key::Char('t') => self.resolve(Pick::Theirs),
            Key::Char('b') => self.resolve(Pick::Both),
            Key::Char('O') => self.resolve_file(Pick::Ours),
            Key::Char('T') => self.resolve_file(Pick::Theirs),
            _ => {}
        }
    }

    fn resolve(&mut self, pick: Pick) {
        if let (Some(path), Some(index)) = (self.main.conflict_path(), self.main.conflict) {
            self.run(Op::Resolve { path, index, pick });
        }
    }

    /// `O` and `T` take one side for the whole file, after asking.
    fn resolve_file(&mut self, pick: Pick) {
        let Some(path) = self.main.conflict_path() else { return };
        let side = if pick == Pick::Ours { "ours" } else { "theirs" };
        let title = format!("Take {side} for all of {path}?");
        self.confirm(&title, "Every conflict in it is resolved that way, and the file is staged.", Op::ResolveFile { path, pick });
    }
}
