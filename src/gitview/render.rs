//! Laying the git view out in cells: the sections down the left with hairlines between them, a hairline down
//! to the [0] view, and a line of key hints at the bottom.

use crate::config::theme::{self, Rgb};
use crate::git::refs::initials;
use crate::git::status::{FileEntry, FileKind, Operation};

use super::frame::{Frame, Layer, Rule, clip};
use super::modal::Modal;
use super::{GitView, Section};

/// The selection bar in a section that doesn't have the keyboard: Catppuccin's surface0.
const DIM_BAR: Rgb = [0x31, 0x32, 0x44];
/// Lines picked for staging: surface1.
const PICKED: Rgb = [0x45, 0x47, 0x5A];

/// One list row: coloured runs, side by side.
pub struct Item(pub Vec<(String, Rgb)>);

/// Where a section sits: its first row, how many rows, and the left column's width.
#[derive(Clone, Copy)]
struct Area {
    row: usize,
    rows: usize,
    col: usize,
    cols: usize,
}

impl GitView {
    pub fn frame(&mut self, cols: usize, rows: usize) -> Frame {
        let mut frame = Frame::new(cols, rows);
        if rows < 4 || cols < 20 {
            return frame;
        }
        if self.repo.is_none() {
            let layer = frame.base();
            layer.bold((0, 1), "Not a git repository", theme::ACCENT);
            layer.text((2, 1), "Open the git view from a pane whose folder is inside one.", theme::FOREGROUND);
            layer.text((rows - 1, 1), "q back", theme::dim(theme::FOREGROUND));
            return frame;
        }
        let left = (cols * 34 / 100).clamp(24, 64).min(cols - 12);
        self.draw_sections(frame.base(), left, rows - 1);
        frame.base().rules.push(Rule::Down { col: left, row: 0, len: rows - 1 });
        self.draw_main(frame.base(), Area { row: 0, rows: rows - 1, col: left + 2, cols: cols - left - 3 });
        self.draw_bottom(frame.base(), rows - 1, cols);
        if let Some(m) = &self.modal {
            m.draw(&mut frame);
        }
        frame
    }

    /// Status gets two rows, stash three unless focused, and the rest share what's left; a hairline row
    /// separates each from the next.
    fn section_rows(&self, total: usize) -> [usize; 5] {
        let stash = if self.section == Section::Stash { 0 } else { 3 };
        let rest = total.saturating_sub(2 + 4 + stash);
        let parts = if stash == 0 { 4 } else { 3 };
        let share = (rest / parts).max(2);
        let mut sizes = [2, share, share, share, if stash == 0 { share } else { stash }];
        let used: usize = sizes.iter().sum::<usize>() + 4;
        sizes[3] += total.saturating_sub(used);
        sizes
    }

    fn draw_sections(&self, layer: &mut Layer, cols: usize, total: usize) {
        let sizes = self.section_rows(total);
        let mut row = 0;
        for (i, section) in Section::ALL.into_iter().enumerate() {
            let rows = sizes[i].min(total.saturating_sub(row));
            if rows == 0 {
                break;
            }
            let area = Area { row, rows, col: 1, cols: cols - 2 };
            self.draw_list(layer, area, section);
            row += rows;
            if i < 4 && row < total {
                layer.rules.push(Rule::Across { row, col: 0, len: cols });
                row += 1;
            }
        }
    }

    fn section_content(&self, section: Section) -> (String, Vec<Item>) {
        match section {
            Section::Status => ("[1] Status".into(), vec![self.status_item()]),
            Section::Files => ("[2] Files".into(), self.snap.status.files.iter().map(file_item).collect()),
            Section::Branches if self.remotes => (
                "[3] Local branches - Remotes".into(),
                self.snap.remotes.iter().map(|r| Item(vec![(r.clone(), theme::FOREGROUND)])).collect(),
            ),
            Section::Branches => ("[3] Local branches - Remotes".into(), self.snap.branches.iter().map(branch_item).collect()),
            Section::Commits => ("[4] Commits".into(), self.snap.commits.iter().map(commit_item).collect()),
            Section::Stash => (
                "[5] Stash".into(),
                self.snap
                    .stashes
                    .iter()
                    .map(|s| Item(vec![(s.name.clone(), theme::dim(theme::FOREGROUND)), (format!(" {}", s.subject), theme::FOREGROUND)]))
                    .collect(),
            ),
        }
    }

    fn status_item(&self) -> Item {
        let s = &self.snap.status;
        let mut segs = vec![(self.repo.as_ref().map(crate::git::Repo::name).unwrap_or_default(), theme::FOREGROUND)];
        let head = s.branch.clone().unwrap_or_else(|| format!("detached at {}", s.head));
        segs.push((format!(" → {head}"), theme::ACCENT));
        if s.ahead > 0 {
            segs.push((format!(" ↑{}", s.ahead), theme::ANSI[4]));
        }
        if s.behind > 0 {
            segs.push((format!(" ↓{}", s.behind), theme::ANSI[1]));
        }
        if s.operation != Operation::None {
            segs.push((format!(" ({}, m for options)", s.operation.label()), theme::ANSI[3]));
        } else if s.files.is_empty() {
            segs.push((" ✓".into(), theme::ACCENT));
        }
        if let Some(e) = &self.error {
            segs = vec![(e.lines().next().unwrap_or_default().to_string(), theme::ANSI[1])];
        }
        Item(segs)
    }

    /// A heading (in the accent when focused), the rows that fit, scrolled to keep the cursor in view, and
    /// "n of m" against the right edge.
    fn draw_list(&self, layer: &mut Layer, a: Area, section: Section) {
        let (title, items) = self.section_content(section);
        let focused = self.section == section && !self.in_main;
        let title_color = if focused { theme::ACCENT } else { theme::dim(theme::FOREGROUND) };
        if section == Section::Branches {
            self.branch_title(layer, a, title_color);
        } else {
            layer.bold((a.row, a.col), clip(&title, a.cols), title_color);
        }
        let cursor = self.cursors[section.index()];
        if items.len() > 1 {
            let count = format!("{} of {}", cursor + 1, items.len());
            let at = (a.col + a.cols).saturating_sub(count.chars().count());
            layer.text((a.row, at), count, theme::dim(theme::FOREGROUND));
        }
        let fit = a.rows.saturating_sub(1).max(1);
        let first = if cursor >= fit { cursor + 1 - fit } else { 0 };
        for (n, item) in items.iter().enumerate().skip(first).take(fit) {
            let row = a.row + 1 + n - first;
            let selected = n == cursor && section != Section::Status;
            if selected {
                layer.fill((row, a.col - 1), a.cols + 2, if focused { theme::ACCENT } else { DIM_BAR });
            }
            draw_item(layer, Area { row, ..a }, item, selected && focused);
        }
    }

    /// "[3] Local branches - Remotes", the shown list in the heading's colour and the other dimmed.
    fn branch_title(&self, layer: &mut Layer, a: Area, color: Rgb) {
        let dim = theme::dim(theme::dim(theme::FOREGROUND));
        let (local, remote) = if self.remotes { (dim, color) } else { (color, dim) };
        let mut col = layer.bold((a.row, a.col), "[3] ", color);
        col = layer.bold((a.row, col), "Local branches", local);
        col = layer.text((a.row, col), " - ", dim);
        layer.bold((a.row, col), "Remotes", remote);
    }

    fn draw_main(&mut self, layer: &mut Layer, a: Area) {
        let focused = self.in_main;
        layer.bold((a.row, a.col), clip(&self.main.title(), a.cols), if focused { theme::ACCENT } else { theme::dim(theme::FOREGROUND) });
        let rows = self.main.rows();
        let fit = a.rows.saturating_sub(1);
        let picked = self.main.picked();
        // In staging, the view follows the cursor; otherwise it scrolls freely, but not past the end.
        if let Some(cursor_row) = rows.iter().position(|r| r.spot.is_some() && r.spot == picked.last().copied()) {
            if cursor_row < self.main.scroll {
                self.main.scroll = cursor_row.saturating_sub(2);
            } else if cursor_row >= self.main.scroll + fit {
                self.main.scroll = cursor_row + 3 - fit.min(cursor_row + 3);
            }
        }
        self.main.scroll = self.main.scroll.min(rows.len().saturating_sub(fit));
        for (n, r) in rows.iter().skip(self.main.scroll).take(fit).enumerate() {
            let row = a.row + 1 + n;
            if r.spot.is_some_and(|s| picked.contains(&s)) {
                layer.fill((row, a.col - 1), a.cols + 1, PICKED);
            }
            let text = clip(&r.text.replace('\t', "    "), a.cols);
            if r.bold {
                layer.bold((row, a.col), text, r.color)
            } else {
                layer.text((row, a.col), text, r.color)
            };
        }
    }

    fn draw_bottom(&self, layer: &mut Layer, row: usize, cols: usize) {
        let (text, color) = if let Some(label) = self.busy.first() {
            (label.clone(), theme::ANSI[3])
        } else if let Some(note) = &self.note {
            (note.text.clone(), if note.error { theme::ANSI[1] } else { theme::ACCENT })
        } else {
            (self.hints().to_string(), theme::ANSI[4])
        };
        let right = "? keys · L lazygit";
        let room = cols.saturating_sub(right.len() + 3);
        layer.text((row, 1), clip(&text, room), color);
        layer.text((row, cols.saturating_sub(right.chars().count() + 1)), right, theme::dim(theme::FOREGROUND));
    }

    fn hints(&self) -> &'static str {
        if self.in_main {
            return "space stage line · a stage hunk · v range · tab other side · esc back";
        }
        match self.section {
            Section::Status => "f fetch · p pull · P push · m continue/abort",
            Section::Files => "space stage · a all · enter lines · c commit · A amend · d discard · s stash · P push",
            Section::Branches => "space checkout · n new · d delete · R rename · M merge · r rebase · [ ] local/remote",
            Section::Commits => "r reword · s squash · f fixup · d drop · ctrl+j/k move · A amend into · t revert",
            Section::Stash => "space apply · g pop · d drop",
        }
    }
}

/// An item's runs, clipped to the section; on the keyboard's selection bar, all in the bar's text colour.
/// `a.row` is the item's row.
fn draw_item(layer: &mut Layer, a: Area, item: &Item, on_bar: bool) {
    let row = a.row;
    let mut col = a.col;
    for (text, color) in &item.0 {
        let room = (a.col + a.cols).saturating_sub(col);
        if room == 0 {
            break;
        }
        let shown = clip(text, room);
        col = if on_bar { layer.bold((row, col), shown, theme::ACTIVE_TAB_FG) } else { layer.text((row, col), shown, *color) };
    }
}

fn file_item(f: &FileEntry) -> Item {
    let red = theme::ANSI[1];
    let green = theme::ANSI[2];
    let code: Vec<char> = f.code().chars().collect();
    let (xc, yc) = match f.kind {
        FileKind::Tracked => (green, red),
        _ => (red, red),
    };
    let name = match &f.orig {
        Some(orig) => format!(" {orig} → {}", f.path),
        None => format!(" {}", f.path),
    };
    let name_color = if f.has_unstaged() { red } else { green };
    Item(vec![(code[0].to_string(), xc), (code[1].to_string(), yc), (name, name_color)])
}

fn branch_item(b: &crate::git::refs::Branch) -> Item {
    let mut segs = vec![(format!("{:<4}", short_when(&b.when)), theme::dim(theme::FOREGROUND))];
    if b.current {
        segs.push((format!("* {}", b.name), theme::ACCENT));
    } else {
        segs.push((format!("  {}", b.name), theme::FOREGROUND));
    }
    segs.push((track(&b.track, b.upstream.is_some()), theme::ANSI[4]));
    Item(segs)
}

/// git's "ahead 2, behind 1" as " ↑2↓1", a tick when in step, "gone" when the upstream was deleted.
fn track(track: &str, has_upstream: bool) -> String {
    if track == "gone" {
        return " (upstream gone)".into();
    }
    let mut out = String::new();
    for part in track.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            out += &format!("↑{n}");
        } else if let Some(n) = part.strip_prefix("behind ") {
            out += &format!("↓{n}");
        }
    }
    if out.is_empty() && has_upstream {
        " ✓".into()
    } else if out.is_empty() {
        String::new()
    } else {
        format!(" {out}")
    }
}

/// "2 hours ago" as "2h", "3 weeks ago" as "3w".
fn short_when(when: &str) -> String {
    let mut words = when.split_whitespace();
    let (Some(n), Some(unit)) = (words.next(), words.next()) else { return String::new() };
    let u = match unit.trim_end_matches('s') {
        "second" => "s",
        "minute" => "m",
        "hour" => "h",
        "day" => "d",
        "week" => "w",
        "month" => "mo",
        "year" => "y",
        _ => "",
    };
    format!("{n}{u}")
}

fn commit_item(c: &crate::git::refs::Commit) -> Item {
    let hash_color = if c.unpushed { theme::ANSI[3] } else { theme::ANSI[4] };
    Item(vec![
        (c.short.clone(), hash_color),
        (format!(" {:<2}", initials(&c.author)), theme::ANSI[5]),
        (format!(" {}", c.subject), theme::FOREGROUND),
    ])
}

/// The `?` list.
pub fn help() -> Modal {
    let lines = [
        "everywhere   1-5 sections · h/l or tab switch · j/k move · J/K scroll [0]",
        "             f fetch · p pull · P push · ctrl+r refresh · m continue/abort",
        "             L lazygit · q back · cmd+g back and forth",
        "files        space stage/unstage · a all · c commit · A amend · d discard",
        "             s stash · enter stage lines",
        "lines        j/k move · space stage line · v range · a hunk · tab side · esc",
        "branches     space checkout · n new · d delete · R rename · M merge",
        "             r rebase onto · [ ] local / remote",
        "commits      r reword · d drop · s squash · f fixup · ctrl+j/k move",
        "             A add staged to it · t revert",
        "stash        space apply · g pop · d drop",
    ];
    Modal::Info { title: "Keys".into(), lines: lines.iter().map(ToString::to_string).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_times_and_tracking() {
        assert_eq!(short_when("2 hours ago"), "2h");
        assert_eq!(short_when("3 months ago"), "3mo");
        assert_eq!(track("ahead 2, behind 1", true), " ↑2↓1");
        assert_eq!(track("", true), " ✓");
        assert_eq!(track("", false), "");
        assert_eq!(track("gone", true), " (upstream gone)");
    }
}
