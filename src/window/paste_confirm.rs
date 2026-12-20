//! The question before a paste whose line breaks would each run a command, drawn in the window.

use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use crate::config::{self, theme};
use crate::glyphs::FontStyle;
use crate::gpu::Instance;
use crate::input;
use crate::layout::Rect;
use crate::pane::PaneId;

use super::draw::{Painter, Text, push_frame};
use super::{OsWindow, clip, rgba};

const PREVIEW_CHARS: usize = 300;
const PREVIEW_LINES: usize = 6;
const DETAIL: &str = "The program in this pane didn't ask for bracketed paste, so each line break runs a command.";
const HINT: &str = "Return to paste · Esc to cancel";

/// A paste waiting for an answer.
pub(super) struct PasteConfirm {
    pane: PaneId,
    text: String,
    message: String,
    preview: Vec<String>,
}

impl PasteConfirm {
    pub(super) fn new(pane: PaneId, text: String) -> Self {
        let lines = text.lines().filter(|l| !l.trim().is_empty()).count().max(1);
        let message = if lines == 1 { "Paste and run 1 line?".to_string() } else { format!("Paste and run {lines} lines?") };
        let preview = preview(&text);
        Self { pane, text, message, preview }
    }
}

/// The first lines of `text` to show: control characters dropped, cut with an ellipsis.
fn preview(text: &str) -> Vec<String> {
    let mut cut = text.chars().count() > PREVIEW_CHARS;
    let head: String = text.chars().take(PREVIEW_CHARS).collect();
    let mut lines: Vec<String> = head.lines().map(|l| l.chars().filter(|c| !c.is_control()).collect()).collect();
    if lines.len() > PREVIEW_LINES {
        lines.truncate(PREVIEW_LINES);
        cut = true;
    }
    if cut && let Some(last) = lines.last_mut() {
        last.push('…');
    }
    lines
}

/// Return pastes, Escape cancels, anything else is not an answer.
fn answer(key: &Key) -> Option<bool> {
    match key {
        Key::Named(NamedKey::Enter) => Some(true),
        Key::Named(NamedKey::Escape) => Some(false),
        _ => None,
    }
}

/// Breaks `text` into lines of at most `cols` characters at spaces.
fn wrap(text: &str, cols: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= cols => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

impl OsWindow {
    /// Asks before pasting `text` into the active pane.
    pub(super) fn ask_paste(&mut self, text: String) {
        if let Some(id) = self.active_pane_id() {
            self.paste_confirm = Some(PasteConfirm::new(id, text));
            self.window.request_redraw();
        }
    }

    /// Pastes on Return, drops the paste on Escape; other keys do nothing.
    pub(super) fn paste_confirm_key(&mut self, event: &KeyEvent) {
        let Some(yes) = answer(&event.logical_key) else { return };
        if let Some(confirm) = self.paste_confirm.take()
            && yes
        {
            // To every pane that was going to get it, unless focus moved since the question.
            let targets = if self.active_pane_id() == Some(confirm.pane) { self.input_targets() } else { vec![confirm.pane] };
            self.type_into(&targets, |m| Some(input::paste_bytes(&confirm.text, m)));
        }
        self.window.request_redraw();
    }

    /// A centred box with the question, what would be pasted and how to answer.
    pub(super) fn draw_paste_confirm(&mut self, p: &mut Painter) {
        let Some(confirm) = self.paste_confirm.as_ref() else { return };
        let size = self.window.inner_size();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let cols = config::PALETTE_WIDTH_COLS.min(((size.width as f32 / cw) as usize).saturating_sub(2)).max(8);
        let inner = cols - 2;
        let mut rows: Vec<(String, FontStyle, bool)> = vec![(confirm.message.clone(), FontStyle::Bold, false)];
        rows.extend(wrap(DETAIL, inner).into_iter().map(|l| (l, FontStyle::Regular, true)));
        rows.push((String::new(), FontStyle::Regular, false));
        rows.extend(confirm.preview.iter().map(|l| (clip(l, inner), FontStyle::Regular, false)));
        rows.push((String::new(), FontStyle::Regular, false));
        rows.push((HINT.to_string(), FontStyle::Regular, true));
        let (w, h) = (cols as f32 * cw, (rows.len() as f32 + 1.0) * ch);
        let area = Rect::new(((size.width as f32 - w) / 2.0).round(), ((size.height as f32 - h) / 3.0).round().max(0.0), w, h);
        p.back.push(Instance::rect(area, rgba(config::PALETTE_BG, 1.0)));
        push_frame(&mut p.back, area, 1.0, rgba(config::PALETTE_BORDER, 1.0));
        for (n, (line, style, faint)) in rows.iter().enumerate() {
            let color = if *faint { theme::dim(theme::FOREGROUND) } else { theme::FOREGROUND };
            let at = [area.x + cw, area.y + ch * (0.5 + n as f32)];
            self.draw_text(p, &Text { at, text: line, color, style: *style, max_cols: inner });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_counts_lines() {
        assert_eq!(PasteConfirm::new(1, "ls".into()).message, "Paste and run 1 line?");
        assert_eq!(PasteConfirm::new(1, "ls\n\nrm x\n".into()).message, "Paste and run 2 lines?");
    }

    #[test]
    fn preview_strips_control_characters() {
        assert_eq!(preview("a\x1b[31mb\tc\nd"), vec!["a[31mbc", "d"]);
    }

    #[test]
    fn preview_cuts_long_text() {
        let p = preview(&"x".repeat(400));
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].chars().count(), PREVIEW_CHARS + 1);
        assert!(p[0].ends_with('…'));
    }

    #[test]
    fn preview_cuts_many_lines() {
        let p = preview("a\nb\nc\nd\ne\nf\ng\nh");
        assert_eq!(p.len(), PREVIEW_LINES);
        assert_eq!(p[PREVIEW_LINES - 1], "f…");
    }

    #[test]
    fn short_text_is_shown_whole() {
        assert_eq!(preview("a\nb"), vec!["a", "b"]);
    }

    #[test]
    fn only_return_and_escape_answer() {
        assert_eq!(answer(&Key::Named(NamedKey::Enter)), Some(true));
        assert_eq!(answer(&Key::Named(NamedKey::Escape)), Some(false));
        assert_eq!(answer(&Key::Named(NamedKey::Space)), None);
        assert_eq!(answer(&Key::Character("y".into())), None);
    }

    #[test]
    fn wrap_breaks_at_spaces() {
        assert_eq!(wrap("aa bb cc", 5), vec!["aa bb", "cc"]);
    }
}
