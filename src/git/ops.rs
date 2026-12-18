//! Everything the git view can change, as one `Op` each, and how each one runs.

use super::conflict::{self, Pick};
use super::status::{FileEntry, FileKind};
use super::todo::Edit;
use super::{Extra, Repo};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    StageAll,
    UnstageAll,
    Discard(FileEntry),
    /// A partial patch for `git apply --cached`, reversed to unstage.
    Apply {
        patch: String,
        reverse: bool,
    },
    Commit(String),
    /// Adds what's staged to the last commit, keeping its message.
    Amend,
    Stash(String),
    StashApply(String),
    StashPop(String),
    StashDrop(String),
    Checkout(String),
    NewBranch(String),
    DeleteBranch {
        name: String,
        force: bool,
    },
    RenameBranch {
        from: String,
        to: String,
    },
    Merge(String),
    Rebase(String),
    Fetch,
    Pull,
    Push {
        force: bool,
    },
    Continue,
    Abort,
    Skip,
    /// Reword, drop, squash, fixup or move a commit.
    History(Edit),
    /// Adds what's staged to an older commit.
    AmendInto(String),
    Revert(String),
    /// Settles one conflict (by its number in the file) and stages the file once none are left.
    Resolve {
        path: String,
        index: usize,
        pick: Pick,
    },
    /// Takes one side for the whole file and stages it.
    ResolveFile {
        path: String,
        pick: Pick,
    },
}

impl Op {
    /// What the status line says while it runs.
    pub fn label(&self) -> String {
        match self {
            Op::Fetch => "Fetching…".into(),
            Op::Pull => "Pulling…".into(),
            Op::Push { force: true } => "Force pushing…".into(),
            Op::Push { .. } => "Pushing…".into(),
            Op::Commit(_) | Op::Amend => "Committing…".into(),
            Op::Checkout(b) => format!("Checking out {b}…"),
            Op::Merge(b) => format!("Merging {b}…"),
            Op::Rebase(b) => format!("Rebasing onto {b}…"),
            Op::History(_) | Op::AmendInto(_) | Op::Continue | Op::Skip => "Rebasing…".into(),
            Op::Resolve { .. } | Op::ResolveFile { .. } => "Resolving…".into(),
            _ => "Working…".into(),
        }
    }

    /// Runs the op; a short note on success, git's message on failure.
    pub fn run(&self, repo: &Repo) -> Result<String, String> {
        match self {
            Op::Fetch | Op::Pull | Op::Push { .. } => remote_op(repo, self),
            Op::Continue | Op::Abort | Op::Skip => sequence_op(repo, self),
            Op::History(edit) => history(repo, edit),
            Op::AmendInto(hash) => amend_into(repo, hash),
            Op::Discard(file) => discard(repo, file),
            Op::Apply { patch, reverse } => apply(repo, patch, *reverse),
            Op::Resolve { path, index, pick } => resolve(repo, path, *index, *pick),
            Op::ResolveFile { path, pick } => resolve_file(repo, path, *pick),
            Op::Commit(message) => {
                repo.git_with(&["commit", "-F", "-"], &Extra { stdin: Some(message), ..Extra::default() })?;
                Ok("Committed".into())
            }
            _ => simple(repo, self),
        }
    }
}

/// Ops that are a single git command.
fn simple(repo: &Repo, op: &Op) -> Result<String, String> {
    let s = String::as_str;
    let with_paths = |cmd: &[&str], paths: &[String]| {
        let mut args: Vec<&str> = cmd.to_vec();
        args.push("--");
        args.extend(paths.iter().map(s));
        repo.git(&args)
    };
    match op {
        Op::Stage(paths) => with_paths(&["add", "--all"], paths),
        Op::Unstage(paths) => with_paths(&["reset", "-q"], paths).or_else(|_| with_paths(&["rm", "--cached", "-r", "-q"], paths)),
        Op::StageAll => repo.git(&["add", "--all"]),
        Op::UnstageAll => repo.git(&["reset", "-q"]).or_else(|_| repo.git(&["rm", "--cached", "-r", "-q", "."])),
        Op::Amend => repo.git(&["commit", "--amend", "--no-edit"]),
        Op::Stash(msg) if msg.is_empty() => repo.git(&["stash", "push", "--include-untracked"]),
        Op::Stash(msg) => repo.git(&["stash", "push", "--include-untracked", "-m", msg]),
        Op::StashApply(name) => repo.git(&["stash", "apply", name]),
        Op::StashPop(name) => repo.git(&["stash", "pop", name]),
        Op::StashDrop(name) => repo.git(&["stash", "drop", name]),
        Op::Checkout(name) => repo.git(&["switch", name]).or_else(|_| repo.git(&["checkout", name])),
        Op::NewBranch(name) => repo.git(&["switch", "-c", name]),
        Op::DeleteBranch { name, force } => repo.git(&["branch", if *force { "-D" } else { "-d" }, name]),
        Op::RenameBranch { from, to } => repo.git(&["branch", "-m", from, to]),
        Op::Merge(name) => repo.git(&["merge", "--no-edit", name]),
        Op::Rebase(name) => repo.git(&["rebase", "--autostash", name]),
        Op::Revert(hash) => repo.git(&["revert", "--no-edit", hash]),
        _ => Err("not a simple op".into()),
    }
    .map(|out| out.lines().last().unwrap_or_default().trim().to_string())
}

fn apply(repo: &Repo, patch: &str, reverse: bool) -> Result<String, String> {
    let mut args = vec!["apply", "--cached", "--recount", "--whitespace=nowarn"];
    if reverse {
        args.push("--reverse");
    }
    args.push("-");
    repo.git_with(&args, &Extra { stdin: Some(patch), ..Extra::default() })?;
    Ok(String::new())
}

/// Throws away a file's changes: untracked files are deleted, new ones removed, others go back to HEAD.
fn discard(repo: &Repo, file: &FileEntry) -> Result<String, String> {
    let path = file.path.as_str();
    match (file.kind, file.x) {
        (FileKind::Untracked, _) => repo.git(&["clean", "-fdq", "--", path]),
        (_, 'A') => repo.git(&["rm", "-fq", "--", path]),
        (_, 'R' | 'C') => Err("unstage the rename first (space), then discard each side".into()),
        _ => repo.git(&["restore", "--source=HEAD", "--staged", "--worktree", "--", path]),
    }
    .map(|_| format!("Discarded {path}"))
}

/// Settles conflict `index` in the working-tree file; once none are left the file is staged.
fn resolve(repo: &Repo, path: &str, index: usize, pick: Pick) -> Result<String, String> {
    let file = repo.root.join(path);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("could not read {path}: {e}"))?;
    let resolved = conflict::resolve(&text, index, pick).ok_or_else(|| format!("no such conflict in {path}"))?;
    std::fs::write(&file, &resolved).map_err(|e| format!("could not write {path}: {e}"))?;
    let left = conflict::find(&resolved).len();
    if left > 0 {
        return Ok(format!("{left} {} left", if left == 1 { "conflict" } else { "conflicts" }));
    }
    repo.git(&["add", "--", path])?;
    Ok(format!("Resolved {path}"))
}

/// Takes our or their version of the whole file, and stages it.
fn resolve_file(repo: &Repo, path: &str, pick: Pick) -> Result<String, String> {
    let side = match pick {
        Pick::Ours => "--ours",
        Pick::Theirs => "--theirs",
        Pick::Both => return Err("pick ours or theirs for a whole file".into()),
    };
    repo.git(&["checkout", side, "--", path])?;
    repo.git(&["add", "--", path])?;
    Ok(format!("Resolved {path}"))
}

fn remote_op(repo: &Repo, op: &Op) -> Result<String, String> {
    match op {
        Op::Fetch => repo.git(&["fetch", "--all", "--prune"]).map(|_| "Fetched".into()),
        Op::Pull => repo.git(&["pull"]).map(|out| out.lines().last().unwrap_or("Pulled").trim().to_string()),
        Op::Push { force } => {
            let mut args = vec!["push"];
            if *force {
                args.push("--force-with-lease");
            }
            let has_upstream = repo.git(&["rev-parse", "--abbrev-ref", "@{upstream}"]).is_ok();
            let remote = if has_upstream { String::new() } else { default_remote(repo)? };
            if !has_upstream {
                args.extend(["--set-upstream", remote.as_str(), "HEAD"]);
            }
            repo.git(&args).map(|_| "Pushed".into())
        }
        _ => Err("not a remote op".into()),
    }
}

/// `origin` if there is one, else the first remote.
fn default_remote(repo: &Repo) -> Result<String, String> {
    let out = repo.git(&["remote"])?;
    let remotes: Vec<&str> = out.lines().collect();
    remotes
        .iter()
        .find(|r| **r == "origin")
        .or(remotes.first())
        .map(ToString::to_string)
        .ok_or_else(|| "this repository has no remote to push to".into())
}

/// Continue, abort or skip whatever the repository is in the middle of.
fn sequence_op(repo: &Repo, op: &Op) -> Result<String, String> {
    let word = match op {
        Op::Continue => "--continue",
        Op::Abort => "--abort",
        _ => "--skip",
    };
    let git_dir = &repo.git_dir;
    let cmd = if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        "rebase"
    } else if git_dir.join("MERGE_HEAD").exists() {
        "merge"
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        "cherry-pick"
    } else if git_dir.join("REVERT_HEAD").exists() {
        "revert"
    } else {
        return Err("nothing is in progress".into());
    };
    if cmd == "merge" && word == "--skip" {
        return Err("a merge can't be skipped".into());
    }
    repo.git_with(&[cmd, word], &Extra { env: &[("GIT_EDITOR", "true")], ..Extra::default() }).map(|_| String::new())
}

/// Runs `git rebase -i` from far enough back for `edit`, with purr rewriting the todo list.
fn history(repo: &Repo, edit: &Edit) -> Result<String, String> {
    let words = edit.args();
    // Fixup, squash and moving older touch the commit before this one too, so start one further back.
    let back = if matches!(edit, Edit::Fixup(_) | Edit::Squash(_) | Edit::MoveOlder(_)) { "~2" } else { "~1" };
    let base = repo.git(&["rev-parse", "--verify", "-q", &format!("{}{back}", words[1])]).map(|s| s.trim().to_string()).ok();
    if let Some(base) = &base
        && !repo.git(&["rev-list", "--merges", &format!("{base}..HEAD")])?.trim().is_empty()
    {
        return Err("merges in the way: purr only rewrites straight history (use git rebase -i for this one)".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut editor = quote(&exe.to_string_lossy()) + " rebase-todo";
    for w in &words {
        editor = editor + " " + &quote(w);
    }
    let mut args = vec!["rebase", "-i", "--autostash"];
    args.push(base.as_deref().unwrap_or("--root"));
    let env = [("GIT_SEQUENCE_EDITOR", editor.as_str()), ("GIT_EDITOR", "true")];
    repo.git_with(&args, &Extra { env: &env, ..Extra::default() }).map(|_| "History rewritten".into())
}

fn amend_into(repo: &Repo, hash: &str) -> Result<String, String> {
    let head = repo.git(&["rev-parse", "HEAD"])?;
    if head.trim().starts_with(hash) || hash.starts_with(head.trim()) {
        return repo.git(&["commit", "--amend", "--no-edit"]).map(|_| "Amended".into());
    }
    repo.git(&["commit", "--fixup", hash])?;
    // The root commit has no parent to start from.
    let parent = repo.git(&["rev-parse", "--verify", "-q", &format!("{hash}~1")]).map(|s| s.trim().to_string());
    let base = parent.as_deref().unwrap_or("--root");
    let env = [("GIT_SEQUENCE_EDITOR", "true"), ("GIT_EDITOR", "true")];
    repo.git_with(&["rebase", "-i", "--autosquash", "--autostash", base], &Extra { env: &env, ..Extra::default() })
        .map(|_| "Amended".into())
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}
