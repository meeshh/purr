//! One git worktree per agent workspace: where it goes, creating it from the default branch, telling when its
//! branch has been merged, and removing it. Everything runs through git with prompts off; none of it belongs on
//! the UI thread.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Extra, Repo, run_git};

/// A worktree a workspace owns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
    /// The main repository's root.
    pub repo: PathBuf,
    /// The commit it was created from.
    pub base: String,
}

/// Where the worktree for `branch` goes: `<parent of main root>/worktrees/<repo folder>/<last segment of branch>`.
pub fn worktree_path(main_root: &Path, branch: &str) -> Result<PathBuf, String> {
    let topic = branch.rsplit('/').next().unwrap_or_default();
    if topic.is_empty() || topic == "." || topic == ".." {
        return Err(format!("invalid branch name {branch}"));
    }
    let parent = main_root.parent().ok_or("the repository has no parent folder")?;
    let name = main_root.file_name().ok_or("the repository has no folder name")?;
    let path = parent.join("worktrees").join(name).join(topic);
    if path.starts_with(main_root) {
        return Err("the worktree would be inside the repository".into());
    }
    Ok(path)
}

/// The root of the main checkout, also when `repo` is itself a linked worktree.
pub fn main_root(repo: &Repo) -> Result<PathBuf, String> {
    let out = repo.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let common = PathBuf::from(out.trim());
    if common.file_name().is_some_and(|n| n == ".git") {
        if let Some(parent) = common.parent() {
            return Ok(parent.to_path_buf());
        }
    }
    Err("bare repositories aren't supported".into())
}

/// The branch `origin` considers default: its HEAD, else `main`, else `master`.
pub fn default_branch(repo: &Repo) -> Result<String, String> {
    if let Ok(out) = repo.git(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
        let name = out.trim();
        let name = name.strip_prefix("origin/").unwrap_or(name);
        if !name.is_empty() {
            return Ok(name.to_string());
        }
    }
    ["main", "master"]
        .iter()
        .find(|b| repo.git(&["rev-parse", "--verify", "-q", &format!("refs/remotes/origin/{b}")]).is_ok())
        .map(|b| (*b).to_string())
        .ok_or_else(|| "could not find origin's default branch".into())
}

/// Checks the branch name and the target before anything is created.
fn validate(repo: &Repo, branch: &str, path: &Path) -> Result<(), String> {
    if branch.is_empty() {
        return Err("the branch name is empty".into());
    }
    if branch.starts_with('-') || repo.git(&["check-ref-format", "--branch", branch]).is_err() {
        return Err(format!("invalid branch name {branch}"));
    }
    if repo.git(&["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok() {
        return Err(format!("branch {branch} already exists"));
    }
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    Ok(())
}

/// Creates a worktree on a new `branch` from `origin`'s default branch, for the repository `from` is in.
pub fn create(from: &Path, branch: &str) -> Result<Worktree, String> {
    let here = Repo::discover(from).ok_or("not in a git repository")?;
    let root = main_root(&here)?;
    let repo = Repo::discover(&root).ok_or("not in a git repository")?;
    let default = default_branch(&repo)?;
    let path = worktree_path(&root, branch)?;
    validate(&repo, branch, &path)?;
    fetch_branch(&repo, &default);
    let upstream = format!("origin/{default}");
    let base = repo.git(&["rev-parse", &upstream])?.trim().to_string();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let target = path.to_string_lossy();
    repo.git(&["worktree", "add", "--no-track", "-b", branch, &target, &upstream])?;
    Ok(Worktree { path, branch: branch.to_string(), repo: root, base })
}

fn fetch_branch(repo: &Repo, default: &str) {
    let _ = repo.git(&["fetch", "origin", default]);
}

/// Whether the branch's work is in `origin`'s default branch (or its upstream is gone, as after a squash merge
/// that deleted the branch). Looks at what is fetched; never fetches.
pub fn is_merged(wt: &Worktree) -> bool {
    let Some(repo) = Repo::discover(&wt.repo) else { return false };
    let Ok(default) = default_branch(&repo) else { return false };
    let upstream = format!("origin/{default}");
    let Ok(tip) = repo.git(&["rev-parse", &format!("refs/heads/{}", wt.branch)]) else { return false };
    if tip.trim() == wt.base {
        return false;
    }
    if repo.git(&["merge-base", "--is-ancestor", tip.trim(), &upstream]).is_ok() {
        return true;
    }
    let refname = format!("refs/heads/{}", wt.branch);
    repo.git(&["for-each-ref", "--format=%(upstream:track)", &refname]).is_ok_and(|out| out.trim() == "[gone]")
}

/// What removing the worktree would lose.
pub fn blockers(wt: &Worktree) -> Vec<String> {
    let mut out = Vec::new();
    if wt.path.exists() {
        let status = run_git(&wt.path, &["status", "--porcelain"], &Extra::default());
        if status.is_ok_and(|s| !s.trim().is_empty()) {
            out.push("uncommitted changes".to_string());
        }
    }
    if !is_merged(wt) {
        out.push("branch not merged".to_string());
    }
    out
}

/// Fetches `origin` for the repository at `repo_root`, dropping branches deleted there. Best effort.
pub fn fetch(repo_root: &Path) {
    if let Some(repo) = Repo::discover(repo_root) {
        let _ = repo.git(&["fetch", "--prune", "origin"]);
    }
}

/// Removes the worktree folder and its branch. Without `force`, git refuses a dirty worktree and an unmerged
/// branch.
pub fn remove(wt: &Worktree, force: bool) -> Result<String, String> {
    let repo = Repo::discover(&wt.repo).ok_or("not in a git repository")?;
    let merged = is_merged(wt);
    if wt.path.exists() {
        let target = wt.path.to_string_lossy();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&target);
        repo.git(&args)?;
    } else {
        repo.git(&["worktree", "prune"])?;
    }
    let flag = if force || merged { "-D" } else { "-d" };
    repo.git(&["branch", flag, &wt.branch])?;
    Ok(format!("Removed {} and {}", wt.path.display(), wt.branch))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// A bare `origin.git`, a clone of it at `projects/demo`, all in a fresh temporary folder, removed afterwards.
    struct Fixture {
        dir: PathBuf,
        clone: PathBuf,
    }

    /// Keeps the user's global git config and any repository git points at through the environment out of the
    /// test repositories.
    fn isolate() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // SAFETY: set once, before this test starts any thread or process of its own, to values every test
            // wants; the only concurrent readers are other tests' git processes, which want the same.
            unsafe {
                std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
                std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
                for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX"] {
                    std::env::remove_var(var);
                }
            }
        });
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn configure(dir: &Path) {
        git(dir, &["config", "user.name", "Test User"]);
        git(dir, &["config", "user.email", "test@example.com"]);
        git(dir, &["config", "commit.gpgsign", "false"]);
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            isolate();
            let dir = std::env::temp_dir().join(format!("purr-wt-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            let origin = dir.join("origin.git");
            git(&dir, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
            let seed = dir.join("seed");
            git(&dir, &["clone", "-q", origin.to_str().unwrap(), "seed"]);
            configure(&seed);
            git(&seed, &["symbolic-ref", "HEAD", "refs/heads/main"]);
            std::fs::write(seed.join("a.txt"), "one\n").unwrap();
            git(&seed, &["add", "."]);
            git(&seed, &["commit", "-q", "-m", "first"]);
            git(&seed, &["push", "-q", "origin", "main"]);
            let projects = dir.join("projects");
            std::fs::create_dir_all(&projects).unwrap();
            git(&dir, &["clone", "-q", origin.to_str().unwrap(), projects.join("demo").to_str().unwrap()]);
            let clone = projects.join("demo");
            configure(&clone);
            Fixture { dir, clone }
        }

        fn commit(&self, dir: &Path, file: &str) {
            std::fs::write(dir.join(file), "x\n").unwrap();
            git(dir, &["add", file]);
            git(dir, &["commit", "-q", "-m", file]);
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn create_puts_the_worktree_beside_the_repo() {
        let f = Fixture::new("create");
        let wt = create(&f.clone, "feat/search").unwrap();
        assert_eq!(wt.path, f.dir.join("projects/worktrees/demo/search"));
        assert_eq!(wt.repo, f.clone);
        assert_eq!(git(&wt.path, &["branch", "--show-current"]).trim(), "feat/search");
        let repo = Repo::discover(&f.clone).unwrap();
        assert!(repo.git(&["rev-parse", "--abbrev-ref", "feat/search@{upstream}"]).is_err());
        assert_eq!(wt.base, git(&f.clone, &["rev-parse", "origin/main"]).trim());
        let other = create(&wt.path, "feat/other").unwrap();
        assert_eq!(other.path, f.dir.join("projects/worktrees/demo/other"));
        assert_eq!(other.repo, f.clone);
    }

    #[test]
    fn create_rejects_bad_requests() {
        let f = Fixture::new("reject");
        for bad in ["", "-x", "a..b", "main"] {
            assert!(create(&f.clone, bad).is_err(), "{bad:?}");
        }
        std::fs::create_dir_all(f.dir.join("projects/worktrees/demo/taken")).unwrap();
        assert!(create(&f.clone, "feat/taken").is_err());
        assert!(create(&f.dir, "feat/x").unwrap_err().contains("not in a git repository"));
    }

    #[test]
    fn default_branch_uses_head_then_falls_back() {
        let f = Fixture::new("default");
        let repo = Repo::discover(&f.clone).unwrap();
        assert_eq!(default_branch(&repo).unwrap(), "main");
        git(&f.clone, &["remote", "set-head", "origin", "-d"]);
        assert_eq!(default_branch(&repo).unwrap(), "main");
    }

    #[test]
    fn merged_follows_origin() {
        let f = Fixture::new("merged");
        let wt = create(&f.clone, "feat/m").unwrap();
        assert!(!is_merged(&wt));
        f.commit(&wt.path, "b.txt");
        assert!(!is_merged(&wt));
        git(&f.clone, &["merge", "-q", "--no-edit", "feat/m"]);
        git(&f.clone, &["push", "-q", "origin", "main"]);
        fetch(&f.clone);
        assert!(is_merged(&wt));
    }

    #[test]
    fn blockers_report_a_dirty_file() {
        let f = Fixture::new("blockers");
        let wt = create(&f.clone, "feat/b").unwrap();
        assert_eq!(blockers(&wt), vec!["branch not merged".to_string()]);
        std::fs::write(wt.path.join("dirty.txt"), "x").unwrap();
        assert!(blockers(&wt).contains(&"uncommitted changes".to_string()));
    }

    #[test]
    fn remove_deletes_folder_and_branch() {
        let f = Fixture::new("remove");
        let wt = create(&f.clone, "feat/r").unwrap();
        f.commit(&wt.path, "b.txt");
        git(&f.clone, &["merge", "-q", "--no-edit", "feat/r"]);
        git(&f.clone, &["push", "-q", "origin", "main"]);
        fetch(&f.clone);
        remove(&wt, false).unwrap();
        assert!(!wt.path.exists());
        assert!(git(&f.clone, &["branch", "--list", "feat/r"]).trim().is_empty());
    }

    #[test]
    fn force_remove_takes_dirty_unmerged_work() {
        let f = Fixture::new("force");
        let wt = create(&f.clone, "feat/f").unwrap();
        f.commit(&wt.path, "b.txt");
        std::fs::write(wt.path.join("dirty.txt"), "x").unwrap();
        assert!(remove(&wt, false).is_err());
        remove(&wt, true).unwrap();
        assert!(!wt.path.exists());
        assert!(git(&f.clone, &["branch", "--list", "feat/f"]).trim().is_empty());
    }
}
