//! purr's own git view: lazygit's sections (status, files, branches, commits, stash, and the big [0] view),
//! drawn the way purr draws its panels, with headings and hairline dividers instead of frames. It renders into a
//! cell-grid `Frame` the window turns into pixels; git itself runs on a worker thread.

mod conflicts;
mod files;
pub mod frame;
mod items;
mod keys;
mod main_view;
mod message;
mod modal;
mod model;
mod mouse;
mod render;
mod search;
mod tree;
mod worker;

use std::collections::HashSet;
use std::path::Path;

use crate::git::Repo;
use crate::git::ops::Op;

use main_view::MainView;
use modal::Modal;
use model::{Snapshot, Target};
use search::Search;
use tree::Node;
pub use worker::Wake;
use worker::{Job, Reply, Worker};

/// The left-hand sections, in order; their number is their index plus one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Status,
    Files,
    Branches,
    Commits,
    Stash,
}

impl Section {
    const ALL: [Section; 5] = [Section::Status, Section::Files, Section::Branches, Section::Commits, Section::Stash];

    fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    fn step(self, delta: isize) -> Section {
        Self::ALL[(self.index() as isize + delta).rem_euclid(5) as usize]
    }
}

/// A key, as the view cares about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Enter,
    Esc,
    Backspace,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

/// What the window should do after a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// Leave the git view (it stays open in its tab).
    Close,
    /// Open `git commit` in a pane, so the user's editor writes the message.
    CommitInEditor,
}

/// A line for the status bar: what just happened.
struct Note {
    text: String,
    error: bool,
}

pub struct GitView {
    repo: Option<Repo>,
    worker: Option<Worker>,
    snap: Snapshot,
    /// Why the last snapshot couldn't be read.
    error: Option<String>,
    section: Section,
    /// Whether the keyboard is in the [0] view, staging lines.
    in_main: bool,
    cursors: [usize; 5],
    /// The branches section lists remote branches instead of local ones.
    remotes: bool,
    main: MainView,
    modal: Option<Modal>,
    busy: Vec<String>,
    note: Option<Note>,
    /// Where the last frame drew the sections and the [0] view, for the mouse.
    hits: Vec<mouse::Hit>,
    /// [2] lists files as a tree rather than flat.
    tree: bool,
    /// The folders of the tree that are collapsed, by path.
    closed: HashSet<String>,
    nodes: Vec<Node>,
    search: Option<Search>,
    /// What a key asked of the window, handed back by `key`.
    pending: Option<Outcome>,
    /// Review mode: only what changed since this commit.
    base: Option<String>,
}

impl GitView {
    /// A view of the repository `dir` is in, or one saying there is none.
    pub fn open(dir: &Path, wake: Wake) -> GitView {
        let repo = Repo::discover(dir);
        let worker = repo.clone().map(|r| Worker::start(r, wake));
        let view = GitView {
            repo,
            worker,
            snap: Snapshot::default(),
            error: None,
            section: Section::Files,
            in_main: false,
            cursors: [0; 5],
            remotes: false,
            main: MainView::default(),
            modal: None,
            busy: Vec::new(),
            note: None,
            hits: Vec::new(),
            tree: true,
            closed: HashSet::new(),
            nodes: Vec::new(),
            search: None,
            pending: None,
            base: None,
        };
        view.send(Job::Refresh);
        view
    }

    /// The repository's folder, if it is one.
    pub fn root(&self) -> Option<&Path> {
        self.repo.as_ref().map(|r| r.root.as_path())
    }

    /// Shows only what changed since `base` (a full commit hash), or everything again with None. A value that
    /// isn't a commit hash is ignored.
    pub fn set_base(&mut self, base: Option<String>) {
        if base.as_deref().is_some_and(|b| !crate::git::is_commit_hash(b)) {
            return;
        }
        if base.is_some() {
            self.section = Section::Commits;
        }
        self.base = base.clone();
        self.cursors[Section::Commits.index()] = 0;
        self.main.target = None;
        self.send(Job::Base(base));
        self.follow_selection();
    }

    /// Whether the view is on screen; it only polls git while it is.
    pub fn set_visible(&mut self, on: bool) {
        if let Some(w) = &self.worker {
            w.set_visible(on);
        }
        if on {
            self.send(Job::Refresh);
        }
    }

    fn send(&self, job: Job) {
        if let Some(w) = &self.worker {
            w.send(job);
        }
    }

    fn run(&mut self, op: Op) {
        self.busy.push(op.label());
        self.note = None;
        self.send(Job::Run(op));
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        self.note = Some(Note { text: text.into(), error });
    }

    /// Takes in what the worker sent. True if anything changed.
    pub fn poll(&mut self) -> bool {
        let replies: Vec<Reply> = self.worker.as_ref().map(|w| w.replies().collect()).unwrap_or_default();
        let changed = !replies.is_empty();
        for reply in replies {
            match reply {
                Reply::Snapshot(Ok(snap)) => self.take_snapshot(snap),
                Reply::Snapshot(Err(e)) => self.error = Some(e),
                Reply::Loaded(target, content) => {
                    self.main.loaded(target, content);
                    if self.main.staging.is_none() && self.main.conflict.is_none() {
                        self.in_main = false;
                    }
                }
                Reply::Done(op, result) => self.finished(op, result),
            }
        }
        changed
    }

    /// A new snapshot: the tree rebuilt, the cursor staying on the same file when it can.
    fn take_snapshot(&mut self, snap: Snapshot) {
        let keep = self.selected_path();
        self.snap = snap;
        self.error = None;
        self.rebuild_nodes(keep);
        self.clamp_cursors();
        self.follow_selection();
    }

    /// An op came back: say how it went, and offer the obvious next step when git refused.
    fn finished(&mut self, op: Op, result: Result<String, String>) {
        if !self.busy.is_empty() {
            self.busy.remove(0);
        }
        match result {
            Ok(note) => {
                if !note.is_empty() {
                    self.say(note, false);
                }
            }
            Err(e) => {
                self.modal = modal::after_failure(&op, &e);
                self.say(first_line(&e), true);
            }
        }
    }

    fn len(&self, section: Section) -> usize {
        match section {
            Section::Status => 1,
            Section::Files if self.tree => self.nodes.len(),
            Section::Files => self.snap.status.files.len(),
            Section::Branches if self.remotes => self.snap.remotes.len(),
            Section::Branches => self.snap.branches.len(),
            Section::Commits => self.snap.commits.len(),
            Section::Stash => self.snap.stashes.len(),
        }
    }

    fn cursor(&self) -> usize {
        self.cursors[self.section.index()]
    }

    fn clamp_cursors(&mut self) {
        for s in Section::ALL {
            let n = self.len(s);
            let c = &mut self.cursors[s.index()];
            *c = (*c).min(n.saturating_sub(1));
        }
    }

    /// What the [0] view should show for the selected row.
    fn selected_target(&self) -> Option<Target> {
        let i = self.cursor();
        match self.section {
            Section::Status => Some(self.base.clone().map_or(Target::Graph, Target::Since)),
            Section::Files => match self.selected_dir() {
                Some(dir) => Some(Target::Dir(dir)),
                None => self.selected_file().map(|f| Target::File { path: f.path, kind: f.kind }),
            },
            Section::Branches if self.remotes => self.snap.remotes.get(i).map(|b| Target::Branch(b.clone())),
            Section::Branches => self.snap.branches.get(i).map(|b| Target::Branch(b.name.clone())),
            Section::Commits => self.snap.commits.get(i).map(|c| Target::Commit(c.hash.clone())),
            Section::Stash => self.snap.stashes.get(i).map(|s| Target::Stash(s.name.clone())),
        }
    }

    /// Points the [0] view at the selection, loading it if it changed.
    fn follow_selection(&mut self) {
        let target = self.selected_target();
        if target != self.main.target {
            self.in_main = false;
            self.main.show(target.clone());
            if let Some(t) = target {
                self.send(Job::Load(t));
            }
        }
    }
}

#[cfg(test)]
mod tests;

fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or(s).trim().to_string()
}
