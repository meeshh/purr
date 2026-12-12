//! The big [0] view: a diff, a commit or a branch's history, and the staging cursor for picking hunks and lines.

use crate::config::theme::{self, Rgb};
use crate::git::ops::Op;
use crate::git::patch::{Direction, FileDiff, Spot};
use crate::git::status::FileKind;

use super::model::{Content, Target};

/// Which of a file's two diffs the staging cursor is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Unstaged,
    Staged,
}

pub struct Staging {
    pub side: Side,
    pub diff: FileDiff,
    /// Index into `diff.changes()`.
    pub cursor: usize,
    /// Where a `v` range started.
    pub anchor: Option<usize>,
}

#[derive(Default)]
pub struct MainView {
    pub target: Option<Target>,
    /// None while loading.
    pub content: Option<Result<Content, String>>,
    pub scroll: usize,
    pub staging: Option<Staging>,
    /// The conflict the cursor is on, while resolving a conflicted file.
    pub conflict: Option<usize>,
    /// The row the view last scrolled to follow, so the wheel can scroll away from it.
    pub last_focus: Option<usize>,
}

/// One row of the [0] view.
pub struct Row {
    pub text: String,
    pub color: Rgb,
    pub bold: bool,
    /// Where it sits in the staged diff, for the staging cursor.
    pub spot: Option<Spot>,
    /// Part of the conflict being resolved.
    pub selected: bool,
}

impl Row {
    pub(super) fn plain(text: impl Into<String>, color: Rgb, bold: bool) -> Row {
        Row { text: text.into(), color, bold, spot: None, selected: false }
    }
}

impl MainView {
    pub fn show(&mut self, target: Option<Target>) {
        *self = MainView { target, ..MainView::default() };
    }

    pub fn loaded(&mut self, target: Target, content: Result<Content, String>) {
        if self.target.as_ref() != Some(&target) {
            return;
        }
        self.content = Some(content);
        self.restage();
        self.reconcile_conflict();
    }

    pub(super) fn text(&self, side: Side) -> &str {
        match &self.content {
            Some(Ok(c)) if side == Side::Unstaged => &c.unstaged,
            Some(Ok(c)) => &c.staged,
            _ => "",
        }
    }

    fn diff(&self, side: Side) -> FileDiff {
        FileDiff::parse(self.text(side))
    }

    /// Enters line staging on the side that has changes; false if neither has hunks (an untracked file).
    pub fn start_staging(&mut self) -> bool {
        [Side::Unstaged, Side::Staged].into_iter().any(|side| self.start_staging_on(side))
    }

    /// Enters line staging on `side`; false if that side has no hunks.
    fn start_staging_on(&mut self, side: Side) -> bool {
        if !matches!(self.target, Some(Target::File { .. })) {
            return false;
        }
        let diff = self.diff(side);
        if diff.changes().is_empty() {
            return false;
        }
        self.staging = Some(Staging { side, diff, cursor: 0, anchor: None });
        true
    }

    /// Which diff the row `line` of the plain file view is in, and which row of that diff's hunks it is: the
    /// layout `file_rows` draws, with its blank and heading rows.
    fn side_at(&self, line: usize) -> Option<(Side, usize)> {
        let Some(Ok(c)) = &self.content else { return None };
        let headed = !c.staged.trim().is_empty();
        let mut at = 0;
        for (side, text) in [(Side::Unstaged, &c.unstaged), (Side::Staged, &c.staged)] {
            if text.trim().is_empty() {
                continue;
            }
            if headed {
                at += if at > 0 { 2 } else { 1 };
            }
            let n = text.lines().filter(|l| !is_file_header(l)).count();
            if line < at + n {
                return line.checked_sub(at).map(|offset| (side, offset));
            }
            at += n;
        }
        None
    }

    /// The change a click on row `line` of the [0] view landed on. When not yet staging, that starts staging on
    /// the diff the row belongs to.
    pub fn click_spot(&mut self, line: usize) -> Option<Spot> {
        if self.staging.is_some() {
            return self.rows().get(line).and_then(|r| r.spot);
        }
        let (side, offset) = self.side_at(line)?;
        if !self.start_staging_on(side) {
            return None;
        }
        let spot = self.rows().get(offset).and_then(|r| r.spot);
        if spot.is_none() {
            self.staging = None;
        }
        spot
    }

    /// After new content: the staging diff again, on the other side if this one has run dry.
    fn restage(&mut self) {
        let Some(st) = &self.staging else { return };
        let (side, cursor) = (st.side, st.cursor);
        let other = if side == Side::Unstaged { Side::Staged } else { Side::Unstaged };
        for s in [side, other] {
            let diff = self.diff(s);
            let n = diff.changes().len();
            if n > 0 {
                let cursor = if s == side { cursor.min(n - 1) } else { 0 };
                self.staging = Some(Staging { side: s, diff, cursor, anchor: None });
                return;
            }
        }
        self.staging = None;
    }

    /// Moves the staging cursor to the other diff, if it has changes.
    pub fn switch_side(&mut self) {
        let Some(st) = &self.staging else { return };
        let side = if st.side == Side::Unstaged { Side::Staged } else { Side::Unstaged };
        let diff = self.diff(side);
        if !diff.changes().is_empty() {
            self.staging = Some(Staging { side, diff, cursor: 0, anchor: None });
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if let Some(st) = &mut self.staging {
            let n = st.diff.changes().len() as isize;
            st.cursor = (st.cursor as isize + delta).clamp(0, (n - 1).max(0)) as usize;
        }
    }

    /// Puts the staging cursor on the change at `spot`.
    pub fn set_cursor_to(&mut self, spot: Spot) {
        if let Some(st) = &mut self.staging {
            if let Some(i) = st.diff.changes().iter().position(|s| *s == spot) {
                st.cursor = i;
                st.anchor = None;
            }
        }
    }

    /// The row the view should keep in sight: the staging cursor's or the selected conflict's.
    pub fn focus_row(&self, rows: &[Row]) -> Option<usize> {
        if self.conflict.is_some() {
            return rows.iter().position(|r| r.selected);
        }
        let cursor = self.picked().last().copied()?;
        rows.iter().position(|r| r.spot == Some(cursor))
    }

    pub fn toggle_anchor(&mut self) {
        if let Some(st) = &mut self.staging {
            st.anchor = if st.anchor.is_some() { None } else { Some(st.cursor) };
        }
    }

    /// The picked lines: the `v` range, or the line under the cursor.
    pub fn picked(&self) -> Vec<Spot> {
        let Some(st) = &self.staging else { return Vec::new() };
        let changes = st.diff.changes();
        let (a, b) = st.anchor.map_or((st.cursor, st.cursor), |a| (a.min(st.cursor), a.max(st.cursor)));
        changes.get(a..=b.min(changes.len().saturating_sub(1))).map(<[Spot]>::to_vec).unwrap_or_default()
    }

    /// The op that stages (or unstages) the picked lines, or the whole hunk under the cursor.
    pub fn stage_op(&self, whole_hunk: bool) -> Option<Op> {
        let st = self.staging.as_ref()?;
        let spots = if whole_hunk {
            let hunk = st.diff.changes().get(st.cursor)?.0;
            st.diff.hunk_changes(hunk)
        } else {
            self.picked()
        };
        let direction = if st.side == Side::Unstaged { Direction::Stage } else { Direction::Unstage };
        let patch = st.diff.partial(&spots, direction)?;
        Some(Op::Apply { patch, reverse: direction == Direction::Unstage })
    }

    /// The heading of the [0] view.
    pub fn title(&self) -> String {
        match (&self.staging, &self.target) {
            _ if self.conflict.is_some() => "[0] Conflicts · o ours · t theirs · b both".into(),
            (None, Some(Target::Dir(d))) => format!("[0] {d}/"),
            (Some(st), _) if st.side == Side::Unstaged => "[0] Unstaged changes · staging lines".into(),
            (Some(_), _) => "[0] Staged changes · unstaging lines".into(),
            (None, Some(Target::Commit(h))) => format!("[0] Commit {}", h.chars().take(8).collect::<String>()),
            (None, Some(Target::Branch(b))) => format!("[0] {b}"),
            (None, Some(Target::Stash(s))) => format!("[0] {s}"),
            (None, Some(Target::Graph)) => "[0] History".into(),
            (None, Some(Target::File { path, .. })) => format!("[0] {path}"),
            (None, _) => "[0] Diff".into(),
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let content = match &self.content {
            None if self.target.is_some() => return vec![Row::plain("Loading…", theme::dim(theme::FOREGROUND), false)],
            None => return Vec::new(),
            Some(Err(e)) => return e.lines().map(|l| Row::plain(l, theme::ANSI[1], false)).collect(),
            Some(Ok(c)) => c,
        };
        if let Some(selected) = self.conflict {
            return self.conflict_rows(selected);
        }
        if let Some(st) = &self.staging {
            return staging_rows(&st.diff);
        }
        match self.target {
            Some(Target::File { kind: FileKind::Conflict, .. }) => self.conflict_rows(usize::MAX),
            Some(Target::File { .. }) => file_rows(content, false),
            Some(Target::Dir(_)) => file_rows(content, true),
            _ => content.unstaged.lines().map(text_row).collect(),
        }
    }
}

/// Both of a file's diffs, each under a heading when it has one. A folder's keep each file's own header line.
fn file_rows(content: &Content, keep_names: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for (label, text) in [("Unstaged changes", &content.unstaged), ("Staged changes", &content.staged)] {
        if text.trim().is_empty() {
            continue;
        }
        if !content.staged.trim().is_empty() {
            if !rows.is_empty() {
                rows.push(Row::plain("", theme::FOREGROUND, false));
            }
            rows.push(Row::plain(label, theme::FOREGROUND, true));
        }
        rows.extend(text.lines().filter(|l| !is_file_header(l) || (keep_names && l.starts_with("diff --git"))).map(text_row));
    }
    if rows.is_empty() {
        rows.push(Row::plain("No changes", theme::dim(theme::FOREGROUND), false));
    }
    rows
}

fn is_file_header(line: &str) -> bool {
    ["diff --git", "index ", "--- ", "+++ ", "new file mode", "deleted file mode", "similarity index"].iter().any(|p| line.starts_with(p))
}

/// The diff being staged: each hunk's header, then its lines, which carry their spot.
fn staging_rows(diff: &FileDiff) -> Vec<Row> {
    let mut rows = Vec::new();
    for (h, hunk) in diff.hunks.iter().enumerate() {
        rows.push(Row::plain(format!("@@ -{} +{} @@{}", hunk.old_start, hunk.new_start, hunk.context), theme::ANSI[6], false));
        for (l, line) in hunk.lines.iter().enumerate() {
            let text = format!("{}{}", line.kind, line.text);
            let (color, bold) = line_color(&text);
            rows.push(Row { text, color, bold, spot: line.is_change().then_some((h, l)), selected: false });
        }
    }
    rows
}

fn text_row(line: &str) -> Row {
    let (color, bold) = line_color(line);
    Row::plain(line, color, bold)
}

/// Diff colouring: additions green, removals red, hunk headers teal, commit and file headers bold.
pub fn line_color(line: &str) -> (Rgb, bool) {
    if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff --git") {
        (theme::FOREGROUND, true)
    } else if line.starts_with('+') {
        (theme::ANSI[2], false)
    } else if line.starts_with('-') {
        (theme::ANSI[1], false)
    } else if line.starts_with("@@") {
        (theme::ANSI[6], false)
    } else if line.starts_with("commit ") {
        (theme::ANSI[3], true)
    } else {
        (theme::FOREGROUND, false)
    }
}
