//! The git view driven by keys against real throwaway repositories: what you'd do by hand, checked with git.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::{GitView, Key, Section};

/// A repository in a fresh temporary folder, removed afterwards.
struct TempRepo(PathBuf);

/// Keeps the user's global git config (hooks, signing, templates) out of the test repositories, for the git
/// these tests run and the git the view runs.
fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: set once, before this test starts any thread or process of its own, to values every test
        // wants; the only concurrent readers are other tests' git processes, which want the same.
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        }
    });
}

impl TempRepo {
    fn new(name: &str) -> TempRepo {
        isolate();
        let dir = std::env::temp_dir().join(format!("purr-gitview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let r = TempRepo(dir);
        r.git(&["init", "-q", "-b", "main"]);
        r.git(&["config", "user.name", "Test User"]);
        r.git(&["config", "user.email", "test@example.com"]);
        r.git(&["config", "commit.gpgsign", "false"]);
        r.write("a.txt", "one\ntwo\nthree\nfour\nfive\n");
        r.git(&["add", "."]);
        r.git(&["commit", "-q", "-m", "first"]);
        r
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(&self.0).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(dir: &Path) -> GitView {
    GitView::open(dir, Box::new(|| {}))
}

/// Polls the view until `done` holds, failing after a few seconds.
fn wait(view: &mut GitView, what: &str, done: impl Fn(&GitView) -> bool) {
    let start = Instant::now();
    loop {
        view.poll();
        if done(view) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn idle(view: &GitView) -> bool {
    view.busy.is_empty()
}

fn keys(view: &mut GitView, keys: &[Key]) {
    for k in keys {
        view.key(*k);
    }
}

fn typed(view: &mut GitView, text: &str) {
    for c in text.chars() {
        view.key(Key::Char(c));
    }
}

#[test]
fn lists_the_repository_and_draws_its_sections() {
    let repo = TempRepo::new("lists");
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    repo.write("new.txt", "hello\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the snapshot", |v| v.snap.status.files.len() == 2 && !v.snap.commits.is_empty());
    wait(&mut view, "the diff", |v| matches!(v.main.content, Some(Ok(_))));
    let rows = view.frame(100, 30).dump();
    let text = rows.join("\n");
    assert!(rows[0].starts_with(" [1] Status"), "{text}");
    assert!(text.contains("[2] Files") && text.contains("[4] Commits") && text.contains("[5] Stash"), "{text}");
    assert!(text.contains(" M a.txt") && text.contains("?? new.txt"), "{text}");
    assert!(text.contains("-two") && text.contains("+TWO"), "{text}");
    assert!(text.contains("first"), "{text}");
    // A hairline under the status section and one down to the [0] view.
    assert!(rows[2].contains("────"), "{text}");
    assert!(rows[5].contains('│'), "{text}");
}

#[test]
fn stages_and_commits() {
    let repo = TempRepo::new("commit");
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the file", |v| v.snap.status.files.len() == 1);
    // Nothing staged yet: c refuses.
    view.key(Key::Char('c'));
    assert!(view.modal.is_none());
    view.key(Key::Char(' '));
    wait(&mut view, "staging", |v| idle(v) && v.snap.status.files[0].has_staged());
    view.key(Key::Char('c'));
    typed(&mut view, "second commit");
    view.key(Key::Enter);
    wait(&mut view, "the commit", |v| idle(v) && v.snap.commits.len() == 2);
    assert_eq!(view.snap.commits[0].subject, "second commit");
    assert!(view.snap.status.files.is_empty());
}

#[test]
fn stages_a_single_line() {
    let repo = TempRepo::new("lines");
    repo.write("a.txt", "one\nTWO\nthree\nFOUR\nfive\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the diff", |v| matches!(v.main.content, Some(Ok(_))));
    view.key(Key::Enter);
    assert!(view.in_main, "enter starts line staging");
    // The cursor starts on "-two"; stage it and "+TWO" with a range, leaving "four" alone.
    keys(&mut view, &[Key::Char('v'), Key::Char('j'), Key::Char(' ')]);
    wait(&mut view, "the line", |v| idle(v) && v.snap.status.files.first().is_some_and(crate::git::status::FileEntry::has_staged));
    let staged = repo.git(&["diff", "--cached"]);
    assert!(staged.contains("-two\n+TWO\n"), "{staged}");
    assert!(!staged.contains("FOUR"), "{staged}");
    let unstaged = repo.git(&["diff"]);
    assert!(unstaged.contains("-four\n+FOUR") && !unstaged.contains("+TWO"), "{unstaged}");
}

#[test]
fn makes_branches_and_stashes() {
    let repo = TempRepo::new("branches");
    let mut view = open(&repo.0);
    wait(&mut view, "the snapshot", |v| v.snap.branches.len() == 1);
    keys(&mut view, &[Key::Char('3'), Key::Char('n')]);
    typed(&mut view, "feature");
    view.key(Key::Enter);
    wait(&mut view, "the branch", |v| idle(v) && v.snap.status.branch.as_deref() == Some("feature"));
    assert_eq!(view.snap.branches.len(), 2);

    repo.write("a.txt", "changed\n");
    keys(&mut view, &[Key::Char('2')]);
    wait(&mut view, "the change", |v| v.snap.status.files.len() == 1);
    view.key(Key::Char('s'));
    typed(&mut view, "wip");
    view.key(Key::Enter);
    wait(&mut view, "the stash", |v| idle(v) && v.snap.stashes.len() == 1 && v.snap.status.files.is_empty());
    keys(&mut view, &[Key::Char('5'), Key::Char('g')]);
    wait(&mut view, "the pop", |v| idle(v) && v.snap.stashes.is_empty() && v.snap.status.files.len() == 1);
    assert_eq!(view.section, Section::Stash);
}

#[test]
fn says_when_there_is_no_repository() {
    isolate();
    let dir = std::env::temp_dir().join(format!("purr-gitview-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut view = open(&dir);
    let text = view.frame(80, 10).dump().join("\n");
    assert!(text.contains("Not a git repository"), "{text}");
    assert_eq!(view.key(Key::Char('q')), super::Outcome::Close);
    let _ = std::fs::remove_dir_all(&dir);
}
