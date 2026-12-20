//! The git view driven by keys against real throwaway repositories: what you'd do by hand, checked with git.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::{GitView, Key, Section};

/// A repository in a fresh temporary folder, removed afterwards.
struct TempRepo(PathBuf);

/// What git exports to hooks (`git rev-parse --local-env-vars`). Run from a hook, the tests' `git -C <temp>`
/// would follow these to the real repository: its `git init` set `core.bare`, and commits landed on its branch.
const REPOSITORY_VARS: [&str; 16] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// Keeps the user's global git config (hooks, signing, templates) and any repository git points at through
/// the environment out of the test repositories, for the git these tests run and the git the view runs.
fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: set once, before this test starts any thread or process of its own, to values every test
        // wants; the only concurrent readers are other tests' git processes, which want the same.
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
            for var in REPOSITORY_VARS {
                std::env::remove_var(var);
            }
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
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Whether git succeeded; for a merge that is meant to stop on a conflict.
    fn git_ok(&self, args: &[&str]) -> bool {
        Command::new("git").arg("-C").arg(&self.0).args(args).output().unwrap().status.success()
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

#[test]
fn commits_with_a_body() {
    let repo = TempRepo::new("body");
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the file", |v| v.snap.status.files.len() == 1);
    view.key(Key::Char(' '));
    wait(&mut view, "staging", |v| idle(v) && v.snap.status.files[0].has_staged());
    view.key(Key::Char('c'));
    typed(&mut view, "feat: two");
    view.key(Key::Tab);
    typed(&mut view, "line one");
    keys(&mut view, &[Key::Enter]);
    typed(&mut view, "line two");
    view.key(Key::Ctrl('s'));
    wait(&mut view, "the commit", |v| idle(v) && v.snap.commits.len() == 2);
    assert_eq!(repo.git(&["log", "-1", "--format=%B"]).trim_end(), "feat: two\n\nline one\nline two");
}

#[test]
fn space_on_a_folder_stages_all_of_it() {
    let repo = TempRepo::new("folder");
    repo.write("sub/x.txt", "x\n");
    repo.write("sub/y.txt", "y\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "sub"]);
    repo.write("sub/x.txt", "x2\n");
    repo.write("sub/y.txt", "y2\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the files", |v| v.snap.status.files.len() == 2 && v.nodes.len() == 3);
    assert_eq!(view.selected_dir().as_deref(), Some("sub"));
    view.key(Key::Char(' '));
    wait(&mut view, "staging", |v| idle(v) && v.snap.status.files.iter().all(crate::git::status::FileEntry::has_staged));
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).lines().count(), 2);
    // Enter closes the folder: only its row is left.
    view.key(Key::Enter);
    assert_eq!(view.nodes.len(), 1);
}

#[test]
fn resolves_conflicts_one_by_one() {
    let repo = TempRepo::new("conflict");
    let base: String = (1..=20).map(|i| format!("l{i}\n")).collect();
    let with = |a: &str, b: &str| base.replace("l2\n", &format!("{a}\n")).replace("l18\n", &format!("{b}\n"));
    repo.write("c.txt", &base);
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "base"]);
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("c.txt", &with("F2", "F18"));
    repo.git(&["commit", "-q", "-am", "feature"]);
    repo.git(&["checkout", "-q", "main"]);
    repo.write("c.txt", &with("M2", "M18"));
    repo.git(&["commit", "-q", "-am", "main"]);
    assert!(!repo.git_ok(&["merge", "feature"]), "the merge should stop on a conflict");

    let mut view = open(&repo.0);
    wait(&mut view, "the conflict", |v| matches!(v.main.content, Some(Ok(_))) && v.main.conflicts().len() == 2);
    view.key(Key::Enter);
    assert!(view.in_main && view.main.conflict == Some(0));
    view.key(Key::Char('o'));
    wait(&mut view, "the first", |v| idle(v) && v.main.conflicts().len() == 1);
    view.key(Key::Char('t'));
    wait(&mut view, "the second", |v| idle(v) && v.snap.status.files.iter().all(|f| f.kind != crate::git::status::FileKind::Conflict));
    assert_eq!(std::fs::read_to_string(repo.0.join("c.txt")).unwrap(), with("M2", "F18"));
    assert!(repo.git(&["ls-files", "-u"]).is_empty());
    assert!(view.snap.status.files[0].has_staged());
}

#[test]
fn clicks_select_and_the_wheel_scrolls() {
    let repo = TempRepo::new("mouse");
    repo.git(&["branch", "feature"]);
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the snapshot", |v| v.snap.branches.len() == 2 && v.snap.status.files.len() == 1);
    wait(&mut view, "the diff", |v| matches!(v.main.content, Some(Ok(_))));
    let rows = view.frame(100, 30).dump();
    let list =
        view.hits.iter().find(|h| matches!(h.kind, super::mouse::HitKind::List { section: Section::Branches, .. })).copied().unwrap();
    view.click(list.row + 2, list.col + 3);
    assert_eq!(view.section, Section::Branches);
    assert_eq!(view.cursors[Section::Branches.index()], 1);

    // Back on the file, a click on a changed line starts staging there.
    view.key(Key::Char('2'));
    wait(&mut view, "the diff", |v| matches!(v.main.content, Some(Ok(_))));
    let line = rows.iter().position(|l| l.contains("+TWO")).unwrap();
    view.frame(100, 30);
    view.click(line, 60);
    assert!(view.in_main);
    assert_eq!(view.main.staging.as_ref().map(|s| s.cursor), Some(1));

    view.wheel(line, 60, -3);
    assert_eq!(view.main.scroll, 3);
    view.wheel(line, 60, 2);
    assert_eq!(view.main.scroll, 1);
}

#[test]
fn a_click_lands_on_the_right_side_when_some_changes_are_staged() {
    let repo = TempRepo::new("sides");
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the file", |v| v.snap.status.files.len() == 1);
    view.key(Key::Char(' '));
    wait(&mut view, "staging", |v| idle(v) && v.snap.status.files[0].has_staged());
    repo.write("a.txt", "one\nTWO\nthree\nFOUR\nfive\n");
    let both = |v: &GitView| matches!(&v.main.content, Some(Ok(c)) if c.unstaged.contains("FOUR") && c.staged.contains("TWO"));
    wait(&mut view, "both diffs", both);
    let rows = view.frame(100, 30).dump();
    let line = rows.iter().position(|l| l.contains("+FOUR")).unwrap();
    view.click(line, 60);
    let st = view.main.staging.as_ref().unwrap();
    assert_eq!((st.side, st.cursor), (super::main_view::Side::Unstaged, 1));
}

#[test]
fn reviews_only_what_changed_since_a_base() {
    let repo = TempRepo::new("since");
    let base = repo.git(&["rev-parse", "HEAD"]).trim().to_string();
    for (n, text) in [("b.txt", "b\n"), ("c.txt", "c\n")] {
        repo.write(n, text);
        repo.git(&["add", "."]);
        repo.git(&["commit", "-q", "-m", n]);
    }
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    let mut view = open(&repo.0);
    wait(&mut view, "the snapshot", |v| v.snap.commits.len() == 3);
    view.set_base(Some(base));
    wait(&mut view, "the filtered snapshot", |v| v.snap.commits.len() == 2 && v.snap.status.files.len() == 1);
    assert!(view.frame(100, 30).dump().iter().any(|l| l.contains("since")));
    view.key(Key::Char('F'));
    wait(&mut view, "everything again", |v| v.snap.commits.len() == 3);
    view.set_base(Some("--output=x".into()));
    assert_eq!(view.base, None);
}
