//! Talking to git for purr's git view: running it, and reading its machine-readable output. Nothing here
//! draws or knows about windows; `gitview` builds the screen from what this module reads.

pub mod conflict;
pub mod ops;
pub mod patch;
pub mod refs;
pub mod status;
pub mod todo;
pub mod worktree;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A repository: its top folder and its `.git` folder.
#[derive(Clone, Debug)]
pub struct Repo {
    pub root: PathBuf,
    pub git_dir: PathBuf,
}

/// Extra input for one git run: environment variables and text for its stdin.
#[derive(Default)]
pub struct Extra<'a> {
    pub env: &'a [(&'a str, &'a str)],
    pub stdin: Option<&'a str>,
}

impl Repo {
    /// The repository `dir` is in, if any.
    pub fn discover(dir: &Path) -> Option<Repo> {
        let out = run_git(dir, &["rev-parse", "--show-toplevel", "--absolute-git-dir"], &Extra::default()).ok()?;
        let mut lines = out.lines();
        let root = PathBuf::from(lines.next()?);
        let git_dir = PathBuf::from(lines.next()?);
        Some(Repo { root, git_dir })
    }

    /// Runs git in the repository; its stdout on success, its error message otherwise.
    pub fn git(&self, args: &[&str]) -> Result<String, String> {
        run_git(&self.root, args, &Extra::default())
    }

    pub fn git_with(&self, args: &[&str], extra: &Extra) -> Result<String, String> {
        run_git(&self.root, args, extra)
    }

    /// The name of the folder, for the status section.
    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(|| self.root.display().to_string(), |n| n.to_string_lossy().into_owned())
    }
}

/// A full commit hash: 40 hex digits (SHA-1) or 64 (SHA-256). Anything else, notably a value starting with
/// '-', must never reach git as a revision.
pub fn is_commit_hash(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The full hash of HEAD in `dir`; None outside a repository or before the first commit.
pub fn head_commit(dir: &Path) -> Option<String> {
    let out = run_git(dir, &["rev-parse", "--verify", "-q", "HEAD"], &Extra::default()).ok()?;
    Some(out.trim().to_string()).filter(|h| is_commit_hash(h))
}

fn run_git(dir: &Path, args: &[&str], extra: &Extra) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(["-c", "core.quotepath=false", "-c", "color.ui=false", "-c", "advice.statusHints=false"]);
    cmd.args(args);
    // Never wait on a prompt nobody can see; fail with git's message instead.
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C");
    for (k, v) in extra.env {
        cmd.env(k, v);
    }
    cmd.stdin(if extra.stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("could not run git: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (extra.stdin, child.stdin.take()) {
        stdin.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let message = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
    Err(if message.is_empty() { format!("git {} failed", args.first().unwrap_or(&"")) } else { message.to_string() })
}
