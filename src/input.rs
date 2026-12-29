//! Turning key presses and mouse events into the bytes a terminal program expects
//! (xterm's legacy encoding, SGR mouse reports).

use alacritty_terminal::term::TermMode;
use winit::keyboard::{ModifiersState, NamedKey};

pub(crate) fn modifier_param(m: ModifiersState) -> u8 {
    1 + u8::from(m.shift_key()) + 2 * u8::from(m.alt_key()) + 4 * u8::from(m.control_key())
}

fn cursor_key(final_: char, m: u8, mode: TermMode) -> Vec<u8> {
    if m > 1 {
        format!("\x1b[1;{m}{final_}").into_bytes()
    } else if mode.contains(TermMode::APP_CURSOR) {
        format!("\x1bO{final_}").into_bytes()
    } else {
        format!("\x1b[{final_}").into_bytes()
    }
}

fn tilde_key(n: u8, m: u8) -> Vec<u8> {
    if m > 1 { format!("\x1b[{n};{m}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
}

fn ss3_key(final_: char, m: u8) -> Vec<u8> {
    if m > 1 { format!("\x1b[1;{m}{final_}").into_bytes() } else { format!("\x1bO{final_}").into_bytes() }
}

/// Enter, telling shift+enter apart from enter so line editors such as Claude Code's can add a line instead of
/// submitting. With the kitty keyboard protocol on, a modified enter is `CSI 13;<mods> u`; without it there is no
/// standard encoding, so shift+enter sends `ESC CR` like option+enter, which line editors read as a new line.
fn enter_key(mods: ModifiersState, mode: TermMode) -> Vec<u8> {
    let m = modifier_param(mods);
    if m > 1 && mode.contains(TermMode::DISAMBIGUATE_ESC_CODES) {
        format!("\x1b[13;{m}u").into_bytes()
    } else if mods.alt_key() || mods.shift_key() {
        b"\x1b\r".to_vec()
    } else {
        b"\r".to_vec()
    }
}

pub fn named_key(key: NamedKey, mods: ModifiersState, mode: TermMode) -> Option<Vec<u8>> {
    let m = modifier_param(mods);
    let alt = mods.alt_key();
    let bytes = match key {
        NamedKey::Enter => enter_key(mods, mode),
        NamedKey::Tab => {
            if mods.shift_key() {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        NamedKey::Backspace => match (mods.control_key(), alt) {
            (true, _) => b"\x08".to_vec(),
            (false, true) => b"\x1b\x7f".to_vec(),
            _ => b"\x7f".to_vec(),
        },
        NamedKey::Escape => b"\x1b".to_vec(),
        NamedKey::Space => match (mods.control_key(), alt) {
            (true, _) => b"\0".to_vec(),
            (false, true) => b"\x1b ".to_vec(),
            _ => b" ".to_vec(),
        },
        NamedKey::ArrowUp => cursor_key('A', m, mode),
        NamedKey::ArrowDown => cursor_key('B', m, mode),
        NamedKey::ArrowRight => cursor_key('C', m, mode),
        NamedKey::ArrowLeft => cursor_key('D', m, mode),
        NamedKey::Home => cursor_key('H', m, mode),
        NamedKey::End => cursor_key('F', m, mode),
        NamedKey::Insert => tilde_key(2, m),
        NamedKey::Delete => tilde_key(3, m),
        NamedKey::PageUp => tilde_key(5, m),
        NamedKey::PageDown => tilde_key(6, m),
        NamedKey::F1 => ss3_key('P', m),
        NamedKey::F2 => ss3_key('Q', m),
        NamedKey::F3 => ss3_key('R', m),
        NamedKey::F4 => ss3_key('S', m),
        NamedKey::F5 => tilde_key(15, m),
        NamedKey::F6 => tilde_key(17, m),
        NamedKey::F7 => tilde_key(18, m),
        NamedKey::F8 => tilde_key(19, m),
        NamedKey::F9 => tilde_key(20, m),
        NamedKey::F10 => tilde_key(21, m),
        NamedKey::F11 => tilde_key(23, m),
        NamedKey::F12 => tilde_key(24, m),
        _ => return None,
    };
    Some(bytes)
}

/// Whether a key went down, is auto-repeating or came back up.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KeyKind {
    Press,
    Repeat,
    Release,
}

/// A key press for the terminal: the character without modifiers, the named key, the text it typed, the modifiers,
/// and whether it is a press, a repeat or a release.
pub struct KeyPress<'a> {
    pub ch: Option<char>,
    pub named: Option<NamedKey>,
    pub text: Option<&'a str>,
    pub mods: ModifiersState,
    pub kind: KeyKind,
}

impl KeyPress<'_> {
    /// The bytes for a program in `mode`. Repeats and releases are only reported to programs that asked for kitty
    /// flag 2; otherwise a repeat is a press and a release sends nothing.
    pub fn encode(&self, mode: TermMode) -> Option<Vec<u8>> {
        if self.kind != KeyKind::Press && mode.contains(TermMode::REPORT_EVENT_TYPES) {
            return crate::kitty_keys::encode_event(self, mode);
        }
        if self.kind == KeyKind::Release {
            return None;
        }
        if self.mods.control_key() && self.named.is_none() {
            self.ch.and_then(ctrl_char).map(|b| vec![b])
        } else if let Some(named) = self.named {
            named_key(named, self.mods, mode).or_else(|| self.text.map(|t| t.as_bytes().to_vec()))
        } else {
            self.text.map(|t| t.as_bytes().to_vec())
        }
    }
}

/// Ctrl plus a printable key, as a C0 control byte.
pub fn ctrl_char(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        '@' | ' ' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    Moved,
}

/// A mouse event for a program that asked for mouse reports. `col` and `line` are 0-based cell coordinates, and
/// `held` is the button down during a move.
pub struct MouseReport {
    pub button: MouseButton,
    pub pressed: bool,
    pub col: usize,
    pub line: usize,
    pub held: Option<MouseButton>,
}

impl MouseReport {
    /// The bytes to send, in the encoding the program asked for.
    pub fn encode(&self, mods: ModifiersState, mode: TermMode) -> Vec<u8> {
        if mode.contains(TermMode::SGR_MOUSE) { self.sgr(mods) } else { self.legacy() }
    }

    /// An SGR (1006) report.
    fn sgr(&self, mods: ModifiersState) -> Vec<u8> {
        let mut code: u8 = match self.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            MouseButton::WheelUp => 64,
            MouseButton::WheelDown => 65,
            MouseButton::Moved => {
                32 + match self.held {
                    Some(MouseButton::Left) => 0,
                    Some(MouseButton::Middle) => 1,
                    Some(MouseButton::Right) => 2,
                    _ => 3,
                }
            }
        };
        if mods.shift_key() {
            code += 4;
        }
        if mods.alt_key() {
            code += 8;
        }
        if mods.control_key() {
            code += 16;
        }
        let end = if self.pressed { 'M' } else { 'm' };
        format!("\x1b[<{code};{};{}{end}", self.col + 1, self.line + 1).into_bytes()
    }

    /// An X10-style report for programs that didn't ask for SGR; it can't say which button was released and tops
    /// out at column 223.
    fn legacy(&self) -> Vec<u8> {
        let code: u8 = match (self.button, self.pressed) {
            (MouseButton::WheelUp, _) => 64,
            (MouseButton::WheelDown, _) => 65,
            (MouseButton::Moved, _) => 32 + self.held.map_or(3, |h| h as u8),
            (_, false) => 3,
            (b, true) => b as u8,
        };
        let clamp = |v: usize| (v.min(222) as u8) + 33;
        vec![0x1b, b'[', b'M', 32 + code, clamp(self.col), clamp(self.line)]
    }
}

/// Whether a pasted character can reach the program. Control characters other
/// than tab and line breaks are dropped: an escape in a paste could otherwise
/// end bracketed paste early or drive the shell's line editor.
fn pastable(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || !c.is_control()
}

/// Wraps pasted text for programs that asked for bracketed paste, and turns
/// line breaks into the carriage returns a shell expects otherwise.
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let clean: String = text.chars().filter(|&c| pastable(c)).collect();
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// A dropped file's path as the shell should see it: characters the shell treats specially get a backslash, as
/// Terminal.app does, so agents that look for pasted paths (Claude Code) still find them. A control character
/// becomes `?`, which still globs to the file, so a crafted file name can't press Return.
pub fn quote_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_control() {
            out.push('?');
            continue;
        }
        if !(c.is_alphanumeric() || "/._-+,:@%=".contains(c)) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Whether pasting `text` would run commands without a chance to look at them:
/// the program hasn't asked for bracketed paste, so each line break acts as Return.
pub fn paste_runs_commands(text: &str, mode: TermMode) -> bool {
    !mode.contains(TermMode::BRACKETED_PASTE) && text.contains(['\n', '\r'])
}

/// The link schemes found in plain text, and the ones `open_url` accepts. Plain-text
/// detection covers only web and mail; `file://` links come only from OSC 8, through `links`.
pub const URL_SCHEMES: [&str; 3] = ["https://", "http://", "mailto:"];

/// The URL under `col` in a line of text, if any.
#[cfg(test)]
pub fn url_at(line: &str, col: usize) -> Option<String> {
    url_span(line, col).map(|(_, url)| url)
}

/// The URL under `col` in a line of text and its `start..end` in char columns, if any.
pub fn url_span(line: &str, col: usize) -> Option<(std::ops::Range<usize>, String)> {
    let chars: Vec<char> = line.chars().collect();
    let text: String = chars.iter().collect();
    for scheme in URL_SCHEMES {
        let mut search = 0;
        while let Some(found) = text[search..].find(scheme) {
            let byte_start = search + found;
            let start = text[..byte_start].chars().count();
            let mut end = start;
            while end < chars.len() && is_url_char(chars[end]) {
                end += 1;
            }
            // Trailing punctuation usually belongs to the sentence, not the URL.
            while end > start && matches!(chars[end - 1], '.' | ',' | ':' | ';' | '!' | '?' | ')' | '\'' | '"') {
                end -= 1;
            }
            if col >= start && col < end {
                return Some((start..end, chars[start..end].iter().collect()));
            }
            search = byte_start + scheme.len();
        }
    }
    None
}

fn is_url_char(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^' | '│')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(named: Option<NamedKey>, mods: ModifiersState) -> KeyPress<'static> {
        KeyPress { ch: None, named, text: None, mods, kind: KeyKind::Press }
    }

    #[test]
    fn key_press_encodes_per_mode() {
        let up = press(Some(NamedKey::ArrowUp), ModifiersState::empty());
        assert_eq!(up.encode(TermMode::empty()), Some(b"\x1b[A".to_vec()));
        assert_eq!(up.encode(TermMode::APP_CURSOR), Some(b"\x1bOA".to_vec()));
        let enter = press(Some(NamedKey::Enter), ModifiersState::SHIFT);
        assert_eq!(enter.encode(TermMode::empty()), Some(b"\x1b\r".to_vec()));
        assert_eq!(enter.encode(TermMode::DISAMBIGUATE_ESC_CODES), Some(b"\x1b[13;2u".to_vec()));
    }

    #[test]
    fn key_press_encodes_ctrl_and_text() {
        let ctrl_c = KeyPress { ch: Some('c'), named: None, text: Some("c"), mods: ModifiersState::CONTROL, kind: KeyKind::Press };
        assert_eq!(ctrl_c.encode(TermMode::empty()), Some(vec![3]));
        let a = KeyPress { ch: Some('a'), named: None, text: Some("a"), mods: ModifiersState::empty(), kind: KeyKind::Press };
        assert_eq!(a.encode(TermMode::empty()), Some(b"a".to_vec()));
    }

    #[test]
    fn mouse_reports_in_both_encodings() {
        let click = MouseReport { button: MouseButton::Left, pressed: true, col: 4, line: 9, held: None };
        assert_eq!(click.encode(ModifiersState::SHIFT, TermMode::SGR_MOUSE), b"\x1b[<4;5;10M");
        assert_eq!(click.encode(ModifiersState::empty(), TermMode::empty()), [0x1b, b'[', b'M', 32, 37, 42]);
        let drag = MouseReport { button: MouseButton::Moved, pressed: true, col: 0, line: 0, held: Some(MouseButton::Right) };
        assert_eq!(drag.encode(ModifiersState::empty(), TermMode::SGR_MOUSE), b"\x1b[<34;1;1M");
        let release = MouseReport { pressed: false, ..click };
        assert_eq!(release.encode(ModifiersState::empty(), TermMode::empty())[3], 32 + 3);
    }

    #[test]
    fn finds_url_under_cursor() {
        let line = "see https://example.com/a?b=1, ok";
        assert_eq!(url_at(line, 10).as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(url_at(line, 1), None);
    }

    #[test]
    fn shift_enter_is_not_plain_enter() {
        let enter = |mods, mode| named_key(NamedKey::Enter, mods, mode).unwrap();
        assert_eq!(enter(ModifiersState::empty(), TermMode::empty()), b"\r");
        assert_eq!(enter(ModifiersState::SHIFT, TermMode::empty()), b"\x1b\r");
        assert_eq!(enter(ModifiersState::ALT, TermMode::empty()), b"\x1b\r");
        let kitty = TermMode::DISAMBIGUATE_ESC_CODES;
        assert_eq!(enter(ModifiersState::empty(), kitty), b"\r");
        assert_eq!(enter(ModifiersState::SHIFT, kitty), b"\x1b[13;2u");
        assert_eq!(enter(ModifiersState::ALT, kitty), b"\x1b[13;3u");
    }

    #[test]
    fn ctrl_letters() {
        assert_eq!(ctrl_char('c'), Some(3));
        assert_eq!(ctrl_char('['), Some(0x1b));
    }

    #[test]
    fn bracketed_paste_cannot_escape() {
        let out = paste_bytes("a\x1b[201~b", TermMode::BRACKETED_PASTE);
        assert_eq!(out, b"\x1b[200~a[201~b\x1b[201~");
        // Removing one end marker must not assemble another from the pieces around it.
        let out = paste_bytes("a\x1b[20\x1b[201~1~b", TermMode::BRACKETED_PASTE);
        assert_eq!(out, b"\x1b[200~a[20[201~1~b\x1b[201~");
        // C1 controls (U+009B is a one-character CSI) are dropped too.
        let out = paste_bytes("a\u{9b}201~b", TermMode::BRACKETED_PASTE);
        assert_eq!(out, b"\x1b[200~a201~b\x1b[201~");
    }

    #[test]
    fn plain_paste_keeps_text_and_line_breaks() {
        let out = paste_bytes("echo hi\r\nls\tx\x03\x1b[A\n", TermMode::empty());
        assert_eq!(out, b"echo hi\rls\tx[A\r");
    }

    #[test]
    fn only_unbracketed_multiline_pastes_need_confirming() {
        assert!(paste_runs_commands("ls\nrm -rf x", TermMode::empty()));
        assert!(paste_runs_commands("ls\r", TermMode::empty()));
        assert!(!paste_runs_commands("ls -la", TermMode::empty()));
        assert!(!paste_runs_commands("ls\nrm -rf x", TermMode::BRACKETED_PASTE));
    }

    #[test]
    fn file_links_are_not_urls() {
        assert_eq!(url_at("file:///tmp/x.command", 3), None);
        assert_eq!(url_at("mail mailto:a@b.c", 8).as_deref(), Some("mailto:a@b.c"));
    }

    #[test]
    fn dropped_paths_are_escaped() {
        assert_eq!(quote_path("/Users/me/notes.md"), "/Users/me/notes.md");
        assert_eq!(quote_path("/tmp/Screen Shot (1).png"), "/tmp/Screen\\ Shot\\ \\(1\\).png");
        assert_eq!(quote_path("/tmp/it's $HOME;x"), "/tmp/it\\'s\\ \\$HOME\\;x");
        assert_eq!(quote_path("/tmp/a\nrm -rf ~"), "/tmp/a?rm\\ -rf\\ \\~");
        assert_eq!(quote_path("/tmp/café"), "/tmp/café");
    }
}
