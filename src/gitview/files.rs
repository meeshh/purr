//! The keys of [2] Files, and the file tree's bookkeeping.

use crate::git::ops::Op;
use crate::git::status::{FileEntry, FileKind};

use super::message::Message;
use super::modal::{Modal, Purpose};
use super::tree::{self, Node};
use super::{GitView, Key, Outcome, Section};

impl GitView {
    pub(super) fn files_key(&mut self, key: Key) -> bool {
        match key {
            Key::Char('`') => self.toggle_tree(),
            Key::Char('a') if !self.snap.status.files.is_empty() => {
                let any_unstaged = self.snap.status.files.iter().any(FileEntry::has_unstaged);
                self.run(if any_unstaged { Op::StageAll } else { Op::UnstageAll });
            }
            Key::Char('c') => self.start_commit(),
            Key::Char('C') => self.commit_in_editor(),
            Key::Char('A') => self.confirm("Amend the last commit?", "What's staged joins it; its message stays.", Op::Amend),
            Key::Char('s') if !self.snap.status.files.is_empty() => {
                self.modal = Some(Modal::input("Stash everything, with a message (optional)", "", Purpose::Stash));
            }
            _ => {
                return match self.selected_dir() {
                    Some(dir) => self.dir_key(key, dir),
                    None => self.file_key(key),
                };
            }
        }
        true
    }

    /// Keys on a selected file.
    fn file_key(&mut self, key: Key) -> bool {
        let Some(f) = self.selected_file() else { return false };
        match key {
            Key::Char(' ') => self.run(if f.has_unstaged() { Op::Stage(vec![f.path]) } else { Op::Unstage(vec![f.path]) }),
            Key::Enter => self.open_file(&f),
            Key::Char('d') => {
                let body =
                    if f.kind == FileKind::Untracked { "The file will be deleted." } else { "Its changes, staged and not, will be lost." };
                self.confirm(&format!("Discard {}?", f.path), body, Op::Discard(f));
            }
            _ => return false,
        }
        true
    }

    /// Enter on a file: stage single lines, or resolve its conflicts.
    fn open_file(&mut self, f: &FileEntry) {
        if f.kind == FileKind::Conflict {
            self.start_resolving();
        } else if self.main.content.is_some() && self.main.start_staging() {
            self.in_main = true;
        } else if f.kind == FileKind::Untracked {
            self.say("A new file is staged whole: press space", false);
        }
    }

    /// Keys on a selected folder of the tree.
    fn dir_key(&mut self, key: Key, dir: String) -> bool {
        match key {
            Key::Char(' ') => {
                let op = if self.dir_unstaged(&dir) { Op::Stage(vec![dir]) } else { Op::Unstage(vec![dir]) };
                self.run(op);
            }
            Key::Enter => {
                if !self.closed.remove(&dir) {
                    self.closed.insert(dir);
                }
                self.rebuild_nodes(self.selected_path());
            }
            Key::Char('d') => self.say("Discard files one at a time", false),
            _ => return false,
        }
        true
    }

    /// `` ` ``: the tree and the flat list, on the same row.
    fn toggle_tree(&mut self) {
        let keep = self.selected_path();
        self.tree = !self.tree;
        self.rebuild_nodes(keep);
        self.clamp_cursors();
        self.follow_selection();
    }

    pub(super) fn start_commit(&mut self) {
        if self.snap.status.files.iter().any(FileEntry::has_staged) {
            self.modal = Some(Modal::message("Commit message", Message::default(), Purpose::Commit));
        } else {
            self.say("Nothing is staged: space stages a file, a stages all", true);
        }
    }

    /// `C`: the window opens `git commit` in a pane, with the user's editor.
    fn commit_in_editor(&mut self) {
        if self.snap.status.files.iter().any(FileEntry::has_staged) {
            self.pending = Some(Outcome::CommitInEditor);
        } else {
            self.say("Nothing is staged: space stages a file, a stages all", true);
        }
    }

    pub(super) fn confirm(&mut self, title: &str, body: &str, op: Op) {
        self.modal = Some(Modal::confirm(title, body, op));
    }

    /// The selected file, or in the tree the selected row if it is one.
    pub(super) fn selected_file(&self) -> Option<FileEntry> {
        let i = self.cursors[Section::Files.index()];
        let files = &self.snap.status.files;
        if !self.tree {
            return files.get(i).cloned();
        }
        match self.nodes.get(i)? {
            Node::File { index, .. } => files.get(*index).cloned(),
            Node::Dir { .. } => None,
        }
    }

    /// The selected folder, in the tree.
    pub(super) fn selected_dir(&self) -> Option<String> {
        match self.nodes.get(self.cursors[Section::Files.index()]) {
            Some(Node::Dir { path, .. }) if self.tree => Some(path.clone()),
            _ => None,
        }
    }

    /// The path of the selected row, a folder's or a file's.
    pub(super) fn selected_path(&self) -> Option<String> {
        self.selected_dir().or_else(|| self.selected_file().map(|f| f.path))
    }

    /// Builds the tree rows again, with the cursor on `keep` if it is still there.
    pub(super) fn rebuild_nodes(&mut self, keep: Option<String>) {
        self.nodes = tree::build(&self.snap.status.files, &self.closed);
        let Some(path) = keep else { return };
        let files = &self.snap.status.files;
        let row = if self.tree {
            self.nodes.iter().position(|n| match n {
                Node::Dir { path: p, .. } => *p == path,
                Node::File { index, .. } => files.get(*index).is_some_and(|f| f.path == path),
            })
        } else {
            files.iter().position(|f| f.path == path)
        };
        if let Some(row) = row {
            self.cursors[Section::Files.index()] = row;
        }
    }
}
