//! Keys: a dialog first, then the staging cursor, then the focused section's own keys, then the keys that work
//! everywhere. lazygit's keys where they make sense, so its users feel at home.

use crate::git::ops::Op;
use crate::git::status::{FileEntry, FileKind, Operation};
use crate::git::todo::Edit;

use super::modal::{Answer, Modal, Purpose};
use super::worker::Job;
use super::{GitView, Key, Outcome, Section};

/// How far `J`/`K` and page up/down scroll the [0] view.
const SCROLL_STEP: usize = 3;
const PAGE: usize = 20;

impl GitView {
    pub fn key(&mut self, key: Key) -> Outcome {
        if let Some(m) = self.modal.as_mut() {
            let answer = m.key(key);
            self.answer(answer);
            return Outcome::Nothing;
        }
        if self.repo.is_none() {
            return match key {
                Key::Char('q') | Key::Esc => Outcome::Close,
                _ => Outcome::Nothing,
            };
        }
        if self.in_main {
            self.staging_key(key);
            return Outcome::Nothing;
        }
        let handled = match self.section {
            Section::Files => self.files_key(key),
            Section::Branches => self.branches_key(key),
            Section::Commits => self.commits_key(key),
            Section::Stash => self.stash_key(key),
            Section::Status => false,
        };
        if handled { Outcome::Nothing } else { self.global_key(key) }
    }

    fn answer(&mut self, answer: Answer) {
        if matches!(answer, Answer::Open) {
            return;
        }
        // Ops finish on the worker, so a dialog their failure opens comes later and isn't closed here.
        self.modal = None;
        match answer {
            Answer::Run(op) => self.run(op),
            Answer::Submit(purpose, text) => self.submit(purpose, text),
            Answer::Open | Answer::Cancel => {}
        }
    }

    fn submit(&mut self, purpose: Purpose, text: String) {
        let op = match purpose {
            Purpose::Commit => Op::Commit(text),
            Purpose::Stash => Op::Stash(text),
            Purpose::NewBranch => Op::NewBranch(text),
            Purpose::RenameBranch(from) => Op::RenameBranch { from, to: text },
            Purpose::Reword { hash, body } => {
                let message = if body.trim().is_empty() { text } else { format!("{text}\n\n{}", body.trim_end()) };
                match write_message(&message) {
                    Ok(file) => Op::History(Edit::Reword(hash, file)),
                    Err(e) => return self.say(e, true),
                }
            }
        };
        self.run(op);
    }

    /// Keys that work in every section.
    fn global_key(&mut self, key: Key) -> Outcome {
        match key {
            Key::Char(c @ '1'..='5') => self.focus(Section::ALL[c as usize - '1' as usize]),
            Key::Left | Key::Char('h') | Key::BackTab => self.focus(self.section.step(-1)),
            Key::Right | Key::Char('l') | Key::Tab => self.focus(self.section.step(1)),
            Key::Down | Key::Char('j') => self.move_cursor(1),
            Key::Up | Key::Char('k') => self.move_cursor(-1),
            Key::Home => self.move_cursor(-(self.cursor() as isize)),
            Key::End => self.move_cursor(self.len(self.section) as isize),
            Key::Char('J') => self.main.scroll += SCROLL_STEP,
            Key::Char('K') => self.main.scroll = self.main.scroll.saturating_sub(SCROLL_STEP),
            Key::PageDown => self.main.scroll += PAGE,
            Key::PageUp => self.main.scroll = self.main.scroll.saturating_sub(PAGE),
            Key::Ctrl('r') => self.refresh(),
            Key::Char('f') => self.run(Op::Fetch),
            Key::Char('p') => self.run(Op::Pull),
            Key::Char('P') => self.run(Op::Push { force: false }),
            Key::Char('m') => self.operation_menu(),
            Key::Char('?') => self.modal = Some(super::render::help()),
            Key::Esc => self.note = None,
            Key::Char('L') => return Outcome::Lazygit,
            Key::Char('q') => return Outcome::Close,
            _ => {}
        }
        Outcome::Nothing
    }

    fn focus(&mut self, section: Section) {
        self.section = section;
        self.follow_selection();
    }

    fn move_cursor(&mut self, delta: isize) {
        let n = self.len(self.section);
        let c = &mut self.cursors[self.section.index()];
        *c = (*c as isize + delta).clamp(0, (n as isize - 1).max(0)) as usize;
        self.follow_selection();
    }

    fn refresh(&mut self) {
        self.send(Job::Refresh);
        if let Some(t) = self.main.target.clone() {
            self.send(Job::Load(t));
        }
    }

    /// `m`: continue, abort or skip a rebase, merge, cherry-pick or revert that stopped.
    fn operation_menu(&mut self) {
        let op = self.snap.status.operation;
        if op == Operation::None {
            return self.say("Nothing is in progress", false);
        }
        let mut items = vec![('c', "continue".to_string(), Op::Continue), ('a', "abort".to_string(), Op::Abort)];
        if op != Operation::Merging {
            items.push(('s', "skip this commit".to_string(), Op::Skip));
        }
        self.modal = Some(Modal::Menu { title: format!("The repository is {}", op.label()), items });
    }

    fn selected_file(&self) -> Option<FileEntry> {
        self.snap.status.files.get(self.cursors[Section::Files.index()]).cloned()
    }

    fn files_key(&mut self, key: Key) -> bool {
        let file = self.selected_file();
        match (key, file) {
            (Key::Char(' '), Some(f)) => self.run(if f.has_unstaged() { Op::Stage(vec![f.path]) } else { Op::Unstage(vec![f.path]) }),
            (Key::Char('a'), _) if !self.snap.status.files.is_empty() => {
                let any_unstaged = self.snap.status.files.iter().any(FileEntry::has_unstaged);
                self.run(if any_unstaged { Op::StageAll } else { Op::UnstageAll });
            }
            (Key::Enter, Some(f)) => {
                if self.main.content.is_some() && self.main.start_staging() {
                    self.in_main = true;
                } else if f.kind == FileKind::Untracked {
                    self.say("A new file is staged whole: press space", false);
                }
            }
            (Key::Char('c'), _) => self.start_commit(),
            (Key::Char('A'), _) => self.confirm("Amend the last commit?", "What's staged joins it; its message stays.", Op::Amend),
            (Key::Char('d'), Some(f)) => {
                let body =
                    if f.kind == FileKind::Untracked { "The file will be deleted." } else { "Its changes, staged and not, will be lost." };
                self.confirm(&format!("Discard {}?", f.path), body, Op::Discard(f));
            }
            (Key::Char('s'), _) if !self.snap.status.files.is_empty() => {
                self.modal = Some(Modal::input("Stash everything, with a message (optional)", "", Purpose::Stash));
            }
            _ => return false,
        }
        true
    }

    fn start_commit(&mut self) {
        if self.snap.status.files.iter().any(FileEntry::has_staged) {
            self.modal = Some(Modal::input("Commit message", "", Purpose::Commit));
        } else {
            self.say("Nothing is staged: space stages a file, a stages all", true);
        }
    }

    fn confirm(&mut self, title: &str, body: &str, op: Op) {
        self.modal = Some(Modal::confirm(title, body, op));
    }

    fn branches_key(&mut self, key: Key) -> bool {
        match key {
            Key::Char('[') | Key::Char(']') => {
                self.remotes = key == Key::Char(']');
                self.clamp_cursors();
                self.follow_selection();
            }
            Key::Char('n') => self.modal = Some(Modal::input("New branch, from here", "", Purpose::NewBranch)),
            _ if self.remotes => return self.remote_branch_key(key),
            _ => return self.local_branch_key(key),
        }
        true
    }

    fn remote_branch_key(&mut self, key: Key) -> bool {
        let Some(name) = self.snap.remotes.get(self.cursor()).cloned() else { return false };
        match key {
            // `git switch x` makes a local x tracking origin/x.
            Key::Char(' ') => self.run(Op::Checkout(name.split_once('/').map_or(name.clone(), |(_, b)| b.to_string()))),
            Key::Char('M') => self.confirm(&format!("Merge {name} into the current branch?"), "", Op::Merge(name)),
            Key::Char('r') => self.confirm(&format!("Rebase the current branch onto {name}?"), "", Op::Rebase(name)),
            _ => return false,
        }
        true
    }

    fn local_branch_key(&mut self, key: Key) -> bool {
        let Some(b) = self.snap.branches.get(self.cursor()).cloned() else { return false };
        let name = b.name;
        match key {
            Key::Char(' ') if !b.current => self.run(Op::Checkout(name)),
            Key::Char('d') if b.current => self.say("You can't delete the branch you're on", true),
            Key::Char('d') => self.confirm(&format!("Delete {name}?"), "", Op::DeleteBranch { name, force: false }),
            Key::Char('R') => self.modal = Some(Modal::input(&format!("Rename {name} to"), &name, Purpose::RenameBranch(name.clone()))),
            Key::Char('M') if !b.current => self.confirm(&format!("Merge {name} into the current branch?"), "", Op::Merge(name)),
            Key::Char('r') if !b.current => self.confirm(&format!("Rebase the current branch onto {name}?"), "", Op::Rebase(name)),
            _ => return false,
        }
        true
    }

    fn commits_key(&mut self, key: Key) -> bool {
        let Some(c) = self.snap.commits.get(self.cursor()).cloned() else { return false };
        let pushed = if c.unpushed { "" } else { "\nIt's already pushed: you'll need to force push." };
        let short = c.short.clone();
        match key {
            Key::Char('r') => self.start_reword(&c.hash, &c.subject),
            Key::Char('d') => {
                self.confirm(&format!("Drop {short}?"), &format!("Its changes go too.{pushed}"), Op::History(Edit::Drop(c.hash)));
            }
            Key::Char('s') => self.confirm(
                &format!("Squash {short} into the commit below?"),
                &format!("Both messages are kept.{pushed}"),
                Op::History(Edit::Squash(c.hash)),
            ),
            Key::Char('f') => self.confirm(
                &format!("Fixup {short} into the commit below?"),
                &format!("Its message is dropped.{pushed}"),
                Op::History(Edit::Fixup(c.hash)),
            ),
            Key::Ctrl('j') => self.move_commit(Edit::MoveOlder(c.hash), 1),
            Key::Ctrl('k') => self.move_commit(Edit::MoveNewer(c.hash), -1),
            Key::Char('A') if self.snap.status.files.iter().any(FileEntry::has_staged) => {
                self.confirm(&format!("Add what's staged to {short}?"), pushed.trim_start(), Op::AmendInto(c.hash));
            }
            Key::Char('A') => self.say("Nothing is staged to add", true),
            Key::Char('t') => self.confirm(&format!("Revert {short}?"), "A new commit undoes it.", Op::Revert(c.hash)),
            _ => return false,
        }
        true
    }

    fn move_commit(&mut self, edit: Edit, delta: isize) {
        self.run(Op::History(edit));
        // Follow the commit to where it is going.
        self.move_cursor(delta);
    }

    fn start_reword(&mut self, hash: &str, subject: &str) {
        let body = self.repo.as_ref().and_then(|r| r.git(&["log", "-1", "--format=%b", hash]).ok()).unwrap_or_default();
        self.modal = Some(Modal::input("New subject (the body stays)", subject, Purpose::Reword { hash: hash.to_string(), body }));
    }

    fn stash_key(&mut self, key: Key) -> bool {
        let Some(s) = self.snap.stashes.get(self.cursor()).cloned() else { return false };
        match key {
            Key::Char(' ') => self.run(Op::StashApply(s.name)),
            Key::Char('g') => self.run(Op::StashPop(s.name)),
            Key::Char('d') => self.confirm(&format!("Drop {}?", s.name), &s.subject, Op::StashDrop(s.name)),
            _ => return false,
        }
        true
    }

    fn staging_key(&mut self, key: Key) {
        match key {
            Key::Esc | Key::Left | Key::Char('h' | 'q') => {
                self.in_main = false;
                self.main.staging = None;
            }
            Key::Down | Key::Char('j') => self.main.move_cursor(1),
            Key::Up | Key::Char('k') => self.main.move_cursor(-1),
            Key::PageDown => self.main.move_cursor(PAGE as isize),
            Key::PageUp => self.main.move_cursor(-(PAGE as isize)),
            Key::Char('v') => self.main.toggle_anchor(),
            Key::Tab => self.main.switch_side(),
            Key::Char(' ') | Key::Char('a') => {
                if let Some(op) = self.main.stage_op(key == Key::Char('a')) {
                    if let Some(st) = &mut self.main.staging {
                        st.anchor = None;
                    }
                    self.run(op);
                }
            }
            _ => {}
        }
        if self.main.staging.is_none() {
            self.in_main = false;
        }
    }
}

/// Writes a commit message to a file `git commit -F` can read during the rebase.
fn write_message(message: &str) -> Result<String, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("purr-reword-{}-{n}.txt", std::process::id()));
    std::fs::write(&path, format!("{message}\n")).map_err(|e| format!("could not write the message: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}
