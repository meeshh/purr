//! The commit message dialog: a subject line and a body below it.

use crate::config::theme;

use super::Key;
use super::frame::{Boxed, Frame, Rule, clip};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub subject: String,
    pub body: String,
    /// Whether the keyboard is in the body rather than the subject.
    pub in_body: bool,
}

/// What a key in the dialog led to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageAnswer {
    Open,
    Cancel,
    Submit(String),
}

/// The hint line under the fields.
const HINT: &str = "enter commit · tab body · ctrl+s commit · esc cancel";

impl Message {
    pub fn new(subject: &str, body: &str) -> Message {
        Message { subject: subject.into(), body: body.trim_end().into(), in_body: false }
    }

    pub fn key(&mut self, key: Key) -> MessageAnswer {
        match key {
            Key::Esc => return MessageAnswer::Cancel,
            Key::Ctrl('s') => return self.submit(),
            Key::Enter if !self.in_body => return self.submit(),
            Key::Enter => self.body.push('\n'),
            Key::Tab | Key::BackTab | Key::Down | Key::Up => self.in_body = !self.in_body,
            Key::Backspace => {
                self.field().pop();
            }
            Key::Ctrl('u') => self.field().clear(),
            Key::Char(c) => self.field().push(c),
            _ => {}
        }
        MessageAnswer::Open
    }

    fn field(&mut self) -> &mut String {
        if self.in_body { &mut self.body } else { &mut self.subject }
    }

    fn submit(&self) -> MessageAnswer {
        if self.subject.trim().is_empty() { MessageAnswer::Open } else { MessageAnswer::Submit(self.text()) }
    }

    /// The whole message: the subject, a blank line and the body when there is one.
    pub fn text(&self) -> String {
        let subject = self.subject.trim();
        if self.body.trim().is_empty() { subject.to_string() } else { format!("{subject}\n\n{}", self.body.trim_end()) }
    }

    /// Draws the dialog centred over the frame, in its overlay layer.
    pub fn draw(&self, title: &str, frame: &mut Frame) {
        let cols = (frame.cols * 3 / 4).clamp(40, frame.cols.saturating_sub(4).max(10));
        let rows = 12.min(frame.rows.saturating_sub(2)).max(8);
        let (row, col) = (frame.rows.saturating_sub(rows) / 2, frame.cols.saturating_sub(cols) / 2);
        let inner = cols - 4;
        let layer = frame.overlay();
        layer.boxes.push(Boxed { row, col, rows, cols, border: theme::ACCENT });
        layer.bold((row + 1, col + 2), clip(title, inner), theme::ACCENT);
        layer.text((row + 2, col + 2), tail(&self.subject, inner - 1), theme::FOREGROUND);
        layer.rules.push(Rule::Across { row: row + 3, col: col + 1, len: cols - 2 });
        let lines: Vec<&str> = self.body.split('\n').collect();
        let fit = rows - 6;
        let shown = &lines[lines.len().saturating_sub(fit)..];
        for (i, line) in shown.iter().enumerate() {
            layer.text((row + 4 + i, col + 2), clip(line, inner), theme::FOREGROUND);
        }
        layer.text((row + rows - 2, col + 2), clip(HINT, inner), theme::dim(theme::FOREGROUND));
        let (caret_row, end) = if self.in_body {
            (row + 3 + shown.len(), shown.last().map_or(0, |l| l.chars().count()))
        } else {
            (row + 2, self.subject.chars().count())
        };
        layer.fill((caret_row, col + 2 + end.min(inner - 1)), 1, theme::CURSOR);
    }
}

/// The last `n` characters of `text`.
fn tail(text: &str, n: usize) -> String {
    let skip = text.chars().count().saturating_sub(n);
    text.chars().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_in(m: &mut Message, text: &str) {
        for c in text.chars() {
            m.key(Key::Char(c));
        }
    }

    #[test]
    fn submits_the_subject_alone() {
        let mut m = Message::default();
        type_in(&mut m, "  fix it ");
        assert_eq!(m.key(Key::Enter), MessageAnswer::Submit("fix it".into()));
    }

    #[test]
    fn submits_subject_and_body() {
        let mut m = Message::default();
        type_in(&mut m, "feat: x");
        m.key(Key::Tab);
        type_in(&mut m, "why");
        m.key(Key::Enter);
        type_in(&mut m, "more");
        m.key(Key::Enter);
        assert_eq!(m.key(Key::Ctrl('s')), MessageAnswer::Submit("feat: x\n\nwhy\nmore".into()));
    }

    #[test]
    fn an_empty_subject_never_submits() {
        let mut m = Message::default();
        assert_eq!(m.key(Key::Enter), MessageAnswer::Open);
        m.key(Key::Tab);
        type_in(&mut m, "body");
        assert_eq!(m.key(Key::Ctrl('s')), MessageAnswer::Open);
        assert_eq!(m.key(Key::Esc), MessageAnswer::Cancel);
    }

    #[test]
    fn a_blank_body_is_left_out_and_edits_hit_the_active_field() {
        let mut m = Message::new("subject", "  \n");
        assert_eq!(m.text(), "subject");
        m.key(Key::Backspace);
        assert_eq!(m.subject, "subjec");
        m.key(Key::Ctrl('u'));
        assert!(m.subject.is_empty());
    }
}
