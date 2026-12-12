//! `git status --porcelain=v2`: the branch, how far it is from its upstream, and the changed files.

use std::path::Path;

use super::Repo;

/// One changed file. `x` is the index (staged) side and `y` the work tree side, `.` meaning unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    /// Where a renamed or copied file came from.
    pub orig: Option<String>,
    pub x: char,
    pub y: char,
    pub kind: FileKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Tracked,
    Untracked,
    Conflict,
}

impl FileEntry {
    pub fn has_staged(&self) -> bool {
        self.kind == FileKind::Tracked && self.x != '.'
    }

    pub fn has_unstaged(&self) -> bool {
        self.kind != FileKind::Tracked || self.y != '.'
    }

    /// The two status letters as git's short format shows them: `??` untracked, a space for unchanged.
    pub fn code(&self) -> String {
        match self.kind {
            FileKind::Untracked => "??".to_string(),
            _ => [self.x, self.y].iter().map(|&c| if c == '.' { ' ' } else { c }).collect(),
        }
    }
}

/// What the repository is in the middle of, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Operation {
    #[default]
    None,
    Rebasing,
    Merging,
    CherryPicking,
    Reverting,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Operation::None => "",
            Operation::Rebasing => "rebasing",
            Operation::Merging => "merging",
            Operation::CherryPicking => "cherry-picking",
            Operation::Reverting => "reverting",
        }
    }

    fn of(git_dir: &Path) -> Self {
        let has = |name: &str| git_dir.join(name).exists();
        if has("rebase-merge") || has("rebase-apply") {
            Operation::Rebasing
        } else if has("MERGE_HEAD") {
            Operation::Merging
        } else if has("CHERRY_PICK_HEAD") {
            Operation::CherryPicking
        } else if has("REVERT_HEAD") {
            Operation::Reverting
        } else {
            Operation::None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Status {
    /// The branch, or None when HEAD is detached.
    pub branch: Option<String>,
    /// The short commit HEAD is on (empty in a repository with no commits yet).
    pub head: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub files: Vec<FileEntry>,
    pub operation: Operation,
}

impl Status {
    pub fn read(repo: &Repo) -> Result<Status, String> {
        let out = repo.git(&["status", "--porcelain=v2", "--branch", "-z"])?;
        let mut status = parse(&out);
        status.operation = Operation::of(&repo.git_dir);
        Ok(status)
    }
}

/// Parses `git status --porcelain=v2 --branch -z`.
pub fn parse(out: &str) -> Status {
    let mut status = Status::default();
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix("# ") {
            read_header(&mut status, header);
            continue;
        }
        let entry = match field.as_bytes().first() {
            Some(b'1') => tracked(field, 8, None),
            Some(b'2') => tracked(field, 9, fields.next()),
            Some(b'u') => tracked(field, 10, None).map(|e| FileEntry { kind: FileKind::Conflict, ..e }),
            Some(b'?') => Some(FileEntry { path: field[2..].to_string(), orig: None, x: '?', y: '?', kind: FileKind::Untracked }),
            _ => None,
        };
        status.files.extend(entry);
    }
    status.files.sort_by(|a, b| a.path.cmp(&b.path));
    status
}

fn read_header(status: &mut Status, header: &str) {
    let (key, value) = header.split_once(' ').unwrap_or((header, ""));
    match key {
        "branch.oid" if value != "(initial)" => status.head = value.chars().take(8).collect(),
        "branch.head" if value != "(detached)" => status.branch = Some(value.to_string()),
        "branch.upstream" => status.upstream = Some(value.to_string()),
        "branch.ab" => {
            for part in value.split(' ') {
                if let Some(n) = part.strip_prefix('+') {
                    status.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    status.behind = n.parse().unwrap_or(0);
                }
            }
        }
        _ => {}
    }
}

/// An ordinary (`1`), renamed (`2`) or unmerged (`u`) entry: `path` is the last of `parts` space-separated
/// fields, since only it may contain spaces.
fn tracked(field: &str, parts: usize, orig: Option<&str>) -> Option<FileEntry> {
    let mut it = field.splitn(parts + 1, ' ');
    let xy: Vec<char> = it.nth(1)?.chars().collect();
    let path = it.nth(parts - 2)?.to_string();
    Some(FileEntry { path, orig: orig.map(str::to_string), x: *xy.first()?, y: *xy.get(1)?, kind: FileKind::Tracked })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_branch_and_files() {
        let out = "# branch.oid 3496f67d1234\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
            1 .M N... 100644 100644 100644 aaa bbb src/a file.rs\0\
            1 A. N... 000000 100644 100644 000 ccc new.rs\0\
            2 R. N... 100644 100644 100644 ddd ddd R100 moved.rs\0old.rs\0\
            u UU N... 100644 100644 100644 100644 e1 e2 e3 both.rs\0\
            ? notes.txt\0";
        let s = parse(out);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.head, "3496f67d");
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        let paths: Vec<&str> = s.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["both.rs", "moved.rs", "new.rs", "notes.txt", "src/a file.rs"]);
        let moved = &s.files[1];
        assert_eq!(moved.orig.as_deref(), Some("old.rs"));
        assert_eq!(moved.code(), "R ");
        assert!(moved.has_staged() && !moved.has_unstaged());
        assert_eq!(s.files[0].kind, FileKind::Conflict);
        assert_eq!(s.files[3].code(), "??");
        assert!(s.files[3].has_unstaged() && !s.files[3].has_staged());
        assert_eq!(s.files[4].code(), " M");
    }

    #[test]
    fn detached_and_new_repositories() {
        let s = parse("# branch.oid (initial)\0# branch.head (detached)\0");
        assert_eq!(s.branch, None);
        assert_eq!(s.head, "");
        assert!(s.files.is_empty());
    }
}
