//! The git view's dialogs: a line of input (a commit message, a branch name), a yes/no question, a short
//! menu, or a block of text (the key list, an error).

use crate::config::theme;
use crate::git::ops::Op;

use super::Key;
use super::frame::{Boxed, Frame, clip};
use super::message::{Message, MessageAnswer};

/// What a line of input is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    Commit,
    Stash,
    NewBranch,
    RenameBranch(String),
    /// A new message for a commit.
    Reword {
        hash: String,
    },
}

pub enum Modal {
    Input {
        title: String,
        text: String,
        purpose: Purpose,
    },
    /// A subject and a body.
    Message {
        title: String,
        msg: Message,
        purpose: Purpose,
    },
    Confirm {
        title: String,
        body: String,
        op: Op,
    },
    Menu {
        title: String,
        items: Vec<(char, String, Op)>,
    },
    Info {
        title: String,
        lines: Vec<String>,
    },
}

/// What a key in a dialog led to.
pub enum Answer {
    /// Still open.
    Open,
    Cancel,
    Run(Op),
    Submit(Purpose, String),
}

impl Modal {
    pub fn input(title: &str, text: &str, purpose: Purpose) -> Modal {
        Modal::Input { title: title.into(), text: text.into(), purpose }
    }

    pub fn message(title: &str, msg: Message, purpose: Purpose) -> Modal {
        Modal::Message { title: title.into(), msg, purpose }
    }

    pub fn confirm(title: &str, body: &str, op: Op) -> Modal {
        Modal::Confirm { title: title.into(), body: body.into(), op }
    }

    pub fn key(&mut self, key: Key) -> Answer {
        match self {
            Modal::Input { text, purpose, .. } => input_key(text, purpose, key),
            Modal::Message { msg, purpose, .. } => match msg.key(key) {
                MessageAnswer::Open => Answer::Open,
                MessageAnswer::Cancel => Answer::Cancel,
                MessageAnswer::Submit(text) => Answer::Submit(purpose.clone(), text),
            },
            Modal::Confirm { op, .. } => match key {
                Key::Char('y' | 'Y') | Key::Enter => Answer::Run(op.clone()),
                Key::Char('n' | 'N' | 'q') | Key::Esc => Answer::Cancel,
                _ => Answer::Open,
            },
            Modal::Menu { items, .. } => match key {
                Key::Esc | Key::Char('q') => Answer::Cancel,
                Key::Char(c) => items.iter().find(|(k, ..)| *k == c).map_or(Answer::Open, |(_, _, op)| Answer::Run(op.clone())),
                _ => Answer::Open,
            },
            Modal::Info { .. } => match key {
                Key::Esc | Key::Enter | Key::Char('q' | ' ' | '?') => Answer::Cancel,
                _ => Answer::Open,
            },
        }
    }

    /// Draws the dialog centred over the frame, in its overlay layer.
    pub fn draw(&self, frame: &mut Frame) {
        if let Modal::Message { title, msg, .. } = self {
            return msg.draw(title, frame);
        }
        let (title, lines, hint) = self.content();
        let cols = (lines.iter().map(|l| l.chars().count()).max().unwrap_or(0).max(title.chars().count()) + 6)
            .clamp(40, frame.cols.saturating_sub(4).max(10));
        let rows = (lines.len() + 4).min(frame.rows.saturating_sub(2).max(3));
        let (row, col) = (frame.rows.saturating_sub(rows) / 2, frame.cols.saturating_sub(cols) / 2);
        let layer = frame.overlay();
        layer.boxes.push(Boxed { row, col, rows, cols, border: theme::ACCENT });
        let inner = cols - 4;
        layer.bold((row + 1, col + 2), clip(&title, inner), theme::ACCENT);
        for (i, line) in lines.iter().take(rows.saturating_sub(4)).enumerate() {
            layer.text((row + 2 + i, col + 2), clip(line, inner), theme::FOREGROUND);
        }
        layer.text((row + rows - 2, col + 2), clip(&hint, inner), theme::dim(theme::FOREGROUND));
        if let Modal::Input { text, .. } = self {
            // The caret after the text, kept in view.
            let shown = text.chars().count().min(inner - 1);
            layer.fill((row + 2, col + 2 + shown), 1, theme::CURSOR);
        }
    }

    fn content(&self) -> (String, Vec<String>, String) {
        match self {
            Modal::Input { title, text, .. } => {
                let tail: String = text.chars().rev().take(200).collect::<Vec<_>>().into_iter().rev().collect();
                (title.clone(), vec![tail], "enter to confirm · esc to cancel".into())
            }
            Modal::Message { title, .. } => (title.clone(), Vec::new(), String::new()),
            Modal::Confirm { title, body, .. } => (title.clone(), body.lines().map(str::to_string).collect(), "y yes · n no".into()),
            Modal::Menu { title, items } => {
                (title.clone(), items.iter().map(|(k, label, _)| format!("{k}  {label}")).collect(), "esc to cancel".into())
            }
            Modal::Info { title, lines } => (title.clone(), lines.clone(), "esc to close".into()),
        }
    }
}

fn input_key(text: &mut String, purpose: &Purpose, key: Key) -> Answer {
    match key {
        Key::Esc => Answer::Cancel,
        Key::Enter => {
            let t = text.trim();
            // A stash may go without a message; nothing else may.
            if t.is_empty() && *purpose != Purpose::Stash { Answer::Open } else { Answer::Submit(purpose.clone(), t.to_string()) }
        }
        Key::Backspace => {
            text.pop();
            Answer::Open
        }
        Key::Ctrl('u') => {
            text.clear();
            Answer::Open
        }
        Key::Char(c) => {
            text.push(c);
            Answer::Open
        }
        _ => Answer::Open,
    }
}

/// When git refuses an op, the dialog that offers the usual way past it, or one showing the whole message.
pub fn after_failure(op: &Op, error: &str) -> Option<Modal> {
    match op {
        Op::Push { force: false } if ["rejected", "fetch first", "non-fast-forward"].iter().any(|w| error.contains(w)) => {
            Some(Modal::confirm(
                "The push was rejected. Force push?",
                "The remote has commits you don't.\nForce with lease only overwrites them if nobody pushed since you last fetched.",
                Op::Push { force: true },
            ))
        }
        Op::DeleteBranch { name, force: false } if error.contains("not fully merged") => Some(Modal::confirm(
            &format!("{name} isn't merged. Delete it anyway?"),
            "Its commits will only be reachable through the reflog.",
            Op::DeleteBranch { name: name.clone(), force: true },
        )),
        _ if error.lines().count() > 1 => {
            Some(Modal::Info { title: "git said".into(), lines: error.lines().map(str::to_string).collect() })
        }
        _ => None,
    }
}
