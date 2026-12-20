//! What the git view shows: a snapshot of the repository, and what the big [0] section is showing.

use crate::git::Repo;
use crate::git::refs::{self, Branch, Commit, Stash};
use crate::git::status::{FileKind, Status};

/// Everything the left-hand sections list, read in one go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub status: Status,
    pub branches: Vec<Branch>,
    pub remotes: Vec<String>,
    pub commits: Vec<Commit>,
    pub stashes: Vec<Stash>,
}

impl Snapshot {
    pub fn read(repo: &Repo, base: Option<&str>) -> Result<Snapshot, String> {
        let status = Status::read(repo)?;
        let commits = refs::commits(repo, status.upstream.is_some(), base)?;
        Ok(Snapshot {
            branches: refs::branches(repo)?,
            remotes: refs::remote_branches(repo)?,
            stashes: refs::stashes(repo)?,
            commits,
            status,
        })
    }
}

/// What the [0] section shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A changed file: its unstaged and staged diffs, or its contents when untracked.
    File {
        path: String,
        kind: FileKind,
    },
    /// A folder in the file tree: the diffs of everything under it.
    Dir(String),
    Branch(String),
    Commit(String),
    Stash(String),
    /// The recent history as a graph, for the status section.
    Graph,
    /// Everything changed since a commit, for the status section while reviewing a session.
    Since(String),
}

/// What the worker read for a target. For a file, `unstaged` and `staged` are its two diffs; for anything else
/// `unstaged` holds the text and `staged` is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Content {
    pub unstaged: String,
    pub staged: String,
}

/// The most of an untracked file the view reads, so a huge file can't stall it.
const UNTRACKED_MAX_BYTES: usize = 256 * 1024;

impl Target {
    pub fn load(&self, repo: &Repo) -> Result<Content, String> {
        let text = |args: &[&str]| repo.git(args).map(|t| Content { unstaged: t, staged: String::new() });
        match self {
            Target::File { path, kind: FileKind::Untracked } => Ok(Content { unstaged: untracked(repo, path), staged: String::new() }),
            Target::File { path, kind: FileKind::Conflict } => Ok(Content { unstaged: conflicted(repo, path), staged: String::new() }),
            Target::File { path, .. } | Target::Dir(path) => Ok(Content {
                unstaged: repo.git(&["diff", "--no-ext-diff", "--", path])?,
                staged: repo.git(&["diff", "--no-ext-diff", "--cached", "--", path])?,
            }),
            Target::Branch(name) => text(&["log", "--graph", "--oneline", "--decorate", "-n200", name, "--"]),
            Target::Commit(hash) => text(&["show", "--no-ext-diff", "--stat", "--patch", "--format=fuller", hash]),
            Target::Stash(name) => text(&["stash", "show", "--no-ext-diff", "--include-untracked", "--stat", "--patch", name]),
            Target::Graph => text(&["log", "--graph", "--oneline", "--decorate", "--all", "-n200"]),
            Target::Since(hash) => text(&["diff", "--no-ext-diff", "--stat", "--patch", hash]),
        }
    }
}

/// An untracked file as one big addition, or a folder's listing.
fn untracked(repo: &Repo, path: &str) -> String {
    let full = repo.root.join(path);
    if full.is_dir() {
        return repo.git(&["ls-files", "--others", "--exclude-standard", "--", path]).unwrap_or_default();
    }
    let Some(bytes) = read_capped(&full) else { return String::new() };
    if bytes.contains(&0) {
        return "(binary file)".to_string();
    }
    String::from_utf8_lossy(&bytes).lines().map(|l| format!("+{l}\n")).collect()
}

/// A conflicted file as it is on disk, markers and all.
fn conflicted(repo: &Repo, path: &str) -> String {
    match read_capped(&repo.root.join(path)) {
        Some(bytes) if bytes.contains(&0) => "(binary file)".to_string(),
        Some(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        None => String::new(),
    }
}

/// The start of a file, no more than the view reads.
fn read_capped(path: &std::path::Path) -> Option<Vec<u8>> {
    let mut bytes = std::fs::read(path).ok()?;
    bytes.truncate(UNTRACKED_MAX_BYTES);
    Some(bytes)
}
