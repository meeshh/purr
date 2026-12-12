//! One file's diff, split into hunks and lines, and partial patches built from the lines you pick: what
//! staging a hunk or a few lines hands to `git apply --cached`.

/// A line of a hunk: its marker (`+`, `-`, ` ` or `\` for "no newline") and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: char,
    pub text: String,
}

impl Line {
    pub fn is_change(&self) -> bool {
        self.kind == '+' || self.kind == '-'
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: usize,
    pub new_start: usize,
    /// What follows the second `@@`: usually the enclosing function.
    pub context: String,
    pub lines: Vec<Line>,
}

/// A file's diff: the header lines before the first hunk, then the hunks.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FileDiff {
    pub header: Vec<String>,
    pub hunks: Vec<Hunk>,
}

/// Which way a partial patch goes: from the work tree into the index, or back out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Stage,
    Unstage,
}

/// A spot in a diff: hunk `h`, line `l` of it.
pub type Spot = (usize, usize);

impl FileDiff {
    pub fn parse(text: &str) -> FileDiff {
        let mut diff = FileDiff::default();
        for raw in text.lines() {
            if let Some(h) = parse_hunk_header(raw) {
                diff.hunks.push(h);
            } else if let Some(hunk) = diff.hunks.last_mut() {
                let mut chars = raw.chars();
                let kind = chars.next().unwrap_or(' ');
                hunk.lines.push(Line { kind, text: chars.as_str().to_string() });
            } else {
                diff.header.push(raw.to_string());
            }
        }
        diff
    }

    /// Every changed line, in order, as spots: what the staging view's cursor steps through.
    pub fn changes(&self) -> Vec<Spot> {
        let mut out = Vec::new();
        for (h, hunk) in self.hunks.iter().enumerate() {
            out.extend(hunk.lines.iter().enumerate().filter(|(_, l)| l.is_change()).map(|(l, _)| (h, l)));
        }
        out
    }

    /// A patch with only the `selected` changed lines, for `git apply --cached` (`--reverse` to unstage).
    /// None when nothing selected is a change.
    pub fn partial(&self, selected: &[Spot], direction: Direction) -> Option<String> {
        let mut out = String::new();
        for (h, hunk) in self.hunks.iter().enumerate() {
            let picked = |l: usize| selected.contains(&(h, l));
            if !hunk.lines.iter().enumerate().any(|(l, line)| line.is_change() && picked(l)) {
                continue;
            }
            out.push_str(&partial_hunk(hunk, &picked, direction));
        }
        if out.is_empty() {
            return None;
        }
        Some(self.header.iter().map(|l| format!("{l}\n")).collect::<String>() + &out)
    }

    /// Every changed line of hunk `h`.
    pub fn hunk_changes(&self, h: usize) -> Vec<Spot> {
        self.changes().into_iter().filter(|s| s.0 == h).collect()
    }
}

/// One hunk with only the picked changes. A change left out becomes context when its line is in the target
/// (a removal when staging, an addition when unstaging) and goes away otherwise. That is git-gui's rule.
fn partial_hunk(hunk: &Hunk, picked: &dyn Fn(usize) -> bool, direction: Direction) -> String {
    let mut body = Vec::new();
    let (mut old, mut new) = (0, 0);
    let mut kept_last = true;
    for (l, line) in hunk.lines.iter().enumerate() {
        let kind = match (line.kind, picked(l), direction) {
            ('\\', ..) => {
                if kept_last {
                    body.push(format!("\\{}", line.text));
                }
                continue;
            }
            ('+' | '-', true, _) => line.kind,
            ('-', false, Direction::Stage) | ('+', false, Direction::Unstage) => ' ',
            ('+' | '-', false, _) => {
                kept_last = false;
                continue;
            }
            _ => ' ',
        };
        kept_last = true;
        if kind != '+' {
            old += 1;
        }
        if kind != '-' {
            new += 1;
        }
        body.push(format!("{kind}{}", line.text));
    }
    let header = format!("@@ -{},{old} +{},{new} @@{}\n", hunk.old_start, hunk.new_start, hunk.context);
    header + &body.iter().map(|l| format!("{l}\n")).collect::<String>()
}

/// `@@ -12,7 +12,8 @@ fn main()`, or None for any other line.
fn parse_hunk_header(line: &str) -> Option<Hunk> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, context) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let start = |r: &str| r.split(',').next().and_then(|n| n.parse().ok());
    Some(Hunk { old_start: start(old)?, new_start: start(new)?, context: context.to_string(), lines: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,4 +1,4 @@ top\n a\n-b\n+B\n c\n-d\n+D\n@@ -10,2 +10,3 @@\n x\n+y\n z\n";

    #[test]
    fn parses_hunks_and_changes() {
        let d = FileDiff::parse(DIFF);
        assert_eq!(d.header.len(), 4);
        assert_eq!(d.hunks.len(), 2);
        assert_eq!(d.hunks[0].context, " top");
        assert_eq!(d.hunks[1].old_start, 10);
        assert_eq!(d.changes(), [(0, 1), (0, 2), (0, 4), (0, 5), (1, 1)]);
    }

    #[test]
    fn stages_single_lines() {
        let d = FileDiff::parse(DIFF);
        // Only "+B": the unpicked "-b" stays as context, the other changes go.
        let p = d.partial(&[(0, 2)], Direction::Stage).unwrap();
        assert!(p.starts_with("diff --git a/f b/f\n"));
        assert!(p.ends_with("@@ -1,4 +1,5 @@ top\n a\n b\n+B\n c\n d\n"), "{p}");
    }

    #[test]
    fn unstages_single_lines() {
        let d = FileDiff::parse(DIFF);
        // Only "-d": the unpicked "+B" and "+D" stay as context, "-b" goes.
        let p = d.partial(&[(0, 4)], Direction::Unstage).unwrap();
        assert!(p.ends_with("@@ -1,5 +1,4 @@ top\n a\n B\n c\n-d\n D\n"), "{p}");
    }

    #[test]
    fn whole_hunks_and_nothing() {
        let d = FileDiff::parse(DIFF);
        let p = d.partial(&d.hunk_changes(1), Direction::Stage).unwrap();
        assert!(p.ends_with("@@ -10,2 +10,3 @@\n x\n+y\n z\n"));
        assert!(!p.contains("@@ -1,"));
        assert_eq!(d.partial(&[(0, 0)], Direction::Stage), None);
    }

    #[test]
    fn keeps_no_newline_markers_with_their_line() {
        let d = FileDiff::parse("--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n");
        let p = d.partial(&d.changes(), Direction::Stage).unwrap();
        assert!(p.ends_with("@@ -1,1 +1,1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n"), "{p}");
        // Leaving out the addition drops its marker with it.
        let p = d.partial(&[(0, 0)], Direction::Stage).unwrap();
        assert!(p.ends_with("@@ -1,1 +1,0 @@\n-a\n\\ No newline at end of file\n"), "{p}");
    }
}
