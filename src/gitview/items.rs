//! What each list row says, as coloured runs, and the `?` list of keys.

use crate::config::theme;
use crate::git::refs::initials;
use crate::git::status::{FileEntry, FileKind};

use super::GitView;
use super::modal::Modal;
use super::render::Item;
use super::tree::Node;

impl GitView {
    /// The rows of [2]: the tree's, or one per file.
    pub(super) fn file_items(&self) -> Vec<Item> {
        let files = &self.snap.status.files;
        if !self.tree {
            return files.iter().map(|f| file_item(f, None)).collect();
        }
        self.nodes
            .iter()
            .filter_map(|n| match n {
                Node::Dir { path, name, depth, open } => Some(dir_item(name, *depth, *open, self.dir_unstaged(path))),
                Node::File { index, depth } => files.get(*index).map(|f| file_item(f, Some(*depth))),
            })
            .collect()
    }

    /// Whether any changed file under the folder has changes that aren't staged.
    pub(super) fn dir_unstaged(&self, dir: &str) -> bool {
        let prefix = format!("{dir}/");
        self.snap.status.files.iter().any(|f| f.path.starts_with(&prefix) && f.has_unstaged())
    }
}

/// A folder row: an arrow, its name and a slash, red while anything in it isn't staged.
fn dir_item(name: &str, depth: usize, open: bool, unstaged: bool) -> Item {
    let color = if unstaged { theme::ANSI[1] } else { theme::ANSI[2] };
    let arrow = if open { '▾' } else { '▸' };
    Item(vec![(format!("{}{arrow} {name}/", "  ".repeat(depth)), color)])
}

/// A file row: its status letters and its name; in the tree only the last part, indented under its folder.
pub(super) fn file_item(f: &FileEntry, depth: Option<usize>) -> Item {
    let red = theme::ANSI[1];
    let green = theme::ANSI[2];
    let code: Vec<char> = f.code().chars().collect();
    let (xc, yc) = match f.kind {
        FileKind::Tracked => (green, red),
        _ => (red, red),
    };
    let shown = if depth.is_some() { f.path.trim_end_matches('/').rsplit('/').next().unwrap_or(&f.path) } else { &f.path };
    let name = match &f.orig {
        Some(orig) => format!(" {orig} → {shown}"),
        None => format!(" {shown}"),
    };
    let name_color = if f.has_unstaged() { red } else { green };
    let indent = "  ".repeat(depth.unwrap_or(0));
    Item(vec![(indent, name_color), (code[0].to_string(), xc), (code[1].to_string(), yc), (name, name_color)])
}

pub(super) fn branch_item(b: &crate::git::refs::Branch) -> Item {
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

pub(super) fn commit_item(c: &crate::git::refs::Commit) -> Item {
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
        "             q back · cmd+g back and forth · cmd+shift+d close",
        "             F show everything again after a session review",
        "             click selects · wheel scrolls · / search (n/N next/previous)",
        "files        space stage/unstage · a all · c commit · C commit in $EDITOR",
        "             A amend · d discard · s stash · enter stage lines or open folder",
        "             ` tree / flat · enter on a conflicted file resolves it",
        "commit       enter commit · tab subject/body · ctrl+s commit · esc cancel",
        "lines        j/k move · space stage line · v range · a hunk · tab side · esc",
        "conflicts    j/k move · o ours · t theirs · b both · O/T whole file · esc",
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
