//! History edits without an editor: purr runs `git rebase -i` with itself as the sequence editor
//! (`purr rebase-todo <edit> <hash> <todo file>`), and this rewrites the todo list git hands it.

/// One change to a rebase todo list. Commits are named by full or short hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Drop(String),
    /// Melt into the commit before it (older), keeping that commit's message.
    Fixup(String),
    /// Melt into the commit before it, joining both messages.
    Squash(String),
    /// A new message, read from a file by the `exec` line added after the commit.
    Reword(String, String),
    /// Newer: later in the todo, which runs oldest first.
    MoveNewer(String),
    MoveOlder(String),
}

impl Edit {
    /// The words `purr rebase-todo` takes for this edit, without the todo file.
    pub fn args(&self) -> Vec<String> {
        match self {
            Edit::Drop(h) => vec!["drop".into(), h.clone()],
            Edit::Fixup(h) => vec!["fixup".into(), h.clone()],
            Edit::Squash(h) => vec!["squash".into(), h.clone()],
            Edit::Reword(h, file) => vec!["reword".into(), h.clone(), file.clone()],
            Edit::MoveNewer(h) => vec!["newer".into(), h.clone()],
            Edit::MoveOlder(h) => vec!["older".into(), h.clone()],
        }
    }

    pub fn from_args(args: &[&str]) -> Option<Edit> {
        let h = |s: &str| s.to_string();
        Some(match args {
            ["drop", x] => Edit::Drop(h(x)),
            ["fixup", x] => Edit::Fixup(h(x)),
            ["squash", x] => Edit::Squash(h(x)),
            ["reword", x, file] => Edit::Reword(h(x), h(file)),
            ["newer", x] => Edit::MoveNewer(h(x)),
            ["older", x] => Edit::MoveOlder(h(x)),
            _ => return None,
        })
    }

    fn hash(&self) -> &str {
        match self {
            Edit::Drop(h) | Edit::Fixup(h) | Edit::Squash(h) | Edit::Reword(h, _) | Edit::MoveNewer(h) | Edit::MoveOlder(h) => h,
        }
    }
}

/// Whether todo line `line` picks the commit `hash` (either may be the abbreviated one).
fn picks(line: &str, hash: &str) -> bool {
    let mut words = line.split_whitespace();
    let (Some(cmd), Some(h)) = (words.next(), words.next()) else { return false };
    matches!(cmd, "pick" | "p") && (hash.starts_with(h) || h.starts_with(hash)) && h.len() >= 4
}

/// The todo list with `edit` made, or why it can't be.
pub fn rewrite(todo: &str, edit: &Edit) -> Result<String, String> {
    let mut lines: Vec<String> = todo.lines().map(str::to_string).collect();
    let i = lines.iter().position(|l| picks(l, edit.hash())).ok_or_else(|| format!("commit {} isn't in the rebase", edit.hash()))?;
    let rest = |l: &str| l.split_once(' ').map_or(String::new(), |(_, r)| r.to_string());
    match edit {
        Edit::Drop(_) => lines[i] = format!("drop {}", rest(&lines[i])),
        Edit::Fixup(_) | Edit::Squash(_) => {
            if !lines[..i].iter().any(|l| picks_anything(l)) {
                return Err("there is no older commit to melt it into".into());
            }
            let word = if matches!(edit, Edit::Fixup(_)) { "fixup" } else { "squash" };
            lines[i] = format!("{word} {}", rest(&lines[i]));
        }
        Edit::Reword(_, file) => lines.insert(i + 1, format!("exec git commit --amend --only --allow-empty -F {}", shell_quote(file))),
        Edit::MoveNewer(_) | Edit::MoveOlder(_) => {
            let newer = matches!(edit, Edit::MoveNewer(_));
            let j = neighbour(&lines, i, newer).ok_or("it can't move further")?;
            lines.swap(i, j);
        }
    }
    Ok(lines.join("\n") + "\n")
}

fn picks_anything(line: &str) -> bool {
    matches!(line.split_whitespace().next(), Some("pick" | "p"))
}

/// The next picked commit after (newer) or before (older) line `i`.
fn neighbour(lines: &[String], i: usize, newer: bool) -> Option<usize> {
    if newer { (i + 1..lines.len()).find(|&j| picks_anything(&lines[j])) } else { (0..i).rev().find(|&j| picks_anything(&lines[j])) }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// `purr rebase-todo <edit…> <todo file>`: rewrites the file in place.
pub fn cli(args: &[&str]) -> Result<(), String> {
    let (file, words) = args.split_last().ok_or("usage: purr rebase-todo <edit> <hash> <todo file>")?;
    let edit = Edit::from_args(words).ok_or("usage: purr rebase-todo drop|fixup|squash|newer|older <hash> <todo file>")?;
    let todo = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let new = rewrite(&todo, &edit)?;
    std::fs::write(file, new).map_err(|e| format!("{file}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODO: &str = "pick 1111aaa first\npick 2222bbb second\npick 3333ccc third\n\n# Rebase 0000..3333 onto 0000\n";

    #[test]
    fn drops_and_melts() {
        let out = rewrite(TODO, &Edit::Drop("2222bbbffff".into())).unwrap();
        assert!(out.starts_with("pick 1111aaa first\ndrop 2222bbb second\npick 3333ccc"));
        let out = rewrite(TODO, &Edit::Fixup("3333ccc".into())).unwrap();
        assert!(out.contains("fixup 3333ccc third"));
        assert!(rewrite(TODO, &Edit::Squash("1111aaa".into())).is_err());
    }

    #[test]
    fn rewords_with_an_exec_line() {
        let out = rewrite(TODO, &Edit::Reword("1111aaa".into(), "/tmp/it's msg".into())).unwrap();
        assert!(out.starts_with("pick 1111aaa first\nexec git commit --amend --only --allow-empty -F '/tmp/it'\\''s msg'\npick 2222bbb"));
    }

    #[test]
    fn moves_commits() {
        let out = rewrite(TODO, &Edit::MoveNewer("1111aaa".into())).unwrap();
        assert!(out.starts_with("pick 2222bbb second\npick 1111aaa first\n"));
        let out = rewrite(TODO, &Edit::MoveOlder("1111aaa".into()));
        assert!(out.is_err());
        assert!(rewrite(TODO, &Edit::MoveNewer("3333ccc".into())).is_err());
    }

    #[test]
    fn args_round_trip() {
        for e in [Edit::Drop("a".into()), Edit::Reword("b".into(), "/f".into()), Edit::MoveOlder("c".into())] {
            let words = e.args();
            let refs: Vec<&str> = words.iter().map(String::as_str).collect();
            assert_eq!(Edit::from_args(&refs), Some(e));
        }
    }
}
