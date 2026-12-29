//! Kitty keyboard flag 2 (report event types): repeats and releases of the keys that have a CSI form.

use alacritty_terminal::term::TermMode;
use winit::keyboard::NamedKey;

use crate::input::{KeyKind, KeyPress, modifier_param};

/// The number and final byte of a key's `CSI n ; mods : event final` form.
fn csi_form(key: NamedKey) -> Option<(u8, char)> {
    Some(match key {
        NamedKey::ArrowUp => (1, 'A'),
        NamedKey::ArrowDown => (1, 'B'),
        NamedKey::ArrowRight => (1, 'C'),
        NamedKey::ArrowLeft => (1, 'D'),
        NamedKey::Home => (1, 'H'),
        NamedKey::End => (1, 'F'),
        NamedKey::Insert => (2, '~'),
        NamedKey::Delete => (3, '~'),
        NamedKey::PageUp => (5, '~'),
        NamedKey::PageDown => (6, '~'),
        NamedKey::F1 => (1, 'P'),
        NamedKey::F2 => (1, 'Q'),
        NamedKey::F3 => (13, '~'),
        NamedKey::F4 => (1, 'S'),
        NamedKey::F5 => (15, '~'),
        NamedKey::F6 => (17, '~'),
        NamedKey::F7 => (18, '~'),
        NamedKey::F8 => (19, '~'),
        NamedKey::F9 => (20, '~'),
        NamedKey::F10 => (21, '~'),
        NamedKey::F11 => (23, '~'),
        NamedKey::F12 => (24, '~'),
        NamedKey::Escape => (27, 'u'),
        _ => return None,
    })
}

/// The bytes for a repeat or release of `k`. Keys without a CSI form (enter, tab, backspace, text) repeat as a press
/// and send nothing on release, as the protocol does without flag 8.
pub fn encode_event(k: &KeyPress, mode: TermMode) -> Option<Vec<u8>> {
    let event = match k.kind {
        KeyKind::Press => return k.encode(mode),
        KeyKind::Repeat => 2,
        KeyKind::Release => 3,
    };
    let Some((n, final_)) = k.named.and_then(csi_form) else {
        if k.kind == KeyKind::Release {
            return None;
        }
        return KeyPress { ch: k.ch, named: k.named, text: k.text, mods: k.mods, kind: KeyKind::Press }.encode(mode);
    };
    let m = modifier_param(k.mods);
    Some(format!("\x1b[{n};{m}:{event}{final_}").into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::ModifiersState;

    const FLAG: TermMode = TermMode::REPORT_EVENT_TYPES;

    fn key(named: Option<NamedKey>, text: Option<&'static str>, mods: ModifiersState, kind: KeyKind) -> KeyPress<'static> {
        KeyPress { ch: text.and_then(|t| t.chars().next()), named, text, mods, kind }
    }

    fn arrow(mods: ModifiersState, kind: KeyKind) -> Option<Vec<u8>> {
        key(Some(NamedKey::ArrowUp), None, mods, kind).encode(FLAG)
    }

    #[test]
    fn arrows_report_repeat_and_release() {
        let none = ModifiersState::empty();
        assert_eq!(arrow(none, KeyKind::Repeat), Some(b"\x1b[1;1:2A".to_vec()));
        assert_eq!(arrow(none, KeyKind::Release), Some(b"\x1b[1;1:3A".to_vec()));
        assert_eq!(arrow(ModifiersState::SHIFT, KeyKind::Release), Some(b"\x1b[1;2:3A".to_vec()));
        assert_eq!(arrow(ModifiersState::SHIFT, KeyKind::Repeat), Some(b"\x1b[1;2:2A".to_vec()));
    }

    #[test]
    fn delete_and_escape_release() {
        let none = ModifiersState::empty();
        let delete = key(Some(NamedKey::Delete), None, none, KeyKind::Release);
        assert_eq!(delete.encode(FLAG), Some(b"\x1b[3;1:3~".to_vec()));
        let esc = key(Some(NamedKey::Escape), None, none, KeyKind::Release);
        assert_eq!(esc.encode(FLAG), Some(b"\x1b[27;1:3u".to_vec()));
    }

    #[test]
    fn text_keys_repeat_but_do_not_release() {
        let none = ModifiersState::empty();
        assert_eq!(key(None, Some("a"), none, KeyKind::Release).encode(FLAG), None);
        assert_eq!(key(None, Some("a"), none, KeyKind::Repeat).encode(FLAG), Some(b"a".to_vec()));
        assert_eq!(key(Some(NamedKey::Enter), None, none, KeyKind::Release).encode(FLAG), None);
        assert_eq!(key(Some(NamedKey::Enter), None, none, KeyKind::Repeat).encode(FLAG), Some(b"\r".to_vec()));
    }

    #[test]
    fn without_the_flag_a_release_is_silent() {
        let none = ModifiersState::empty();
        let mode = TermMode::empty();
        assert_eq!(key(Some(NamedKey::ArrowUp), None, none, KeyKind::Release).encode(mode), None);
        assert_eq!(key(Some(NamedKey::ArrowUp), None, none, KeyKind::Repeat).encode(mode), Some(b"\x1b[A".to_vec()));
    }
}
