//! kitty's macOS default shortcuts plus the overrides in keymaps.conf.
//! `kitty_mod` is ctrl+shift, as in kitty.

use winit::keyboard::{KeyCode, ModifiersState, NamedKey};

use crate::layout::Layout;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    SendText(&'static [u8]),
    NewWindow,
    NewOsWindow,
    CloseWindow,
    NextWindow,
    PrevWindow,
    MoveWindowForward,
    MoveWindowBackward,
    MoveWindowToTop,
    FocusWindow(usize),
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    MoveTabForward,
    MoveTabBackward,
    CloseOsWindow,
    Quit,
    NextLayout,
    GotoLayout(Layout),
    Copy,
    Paste,
    FontBigger,
    FontSmaller,
    FontReset,
    ScrollLineUp,
    ScrollLineDown,
    ScrollPageUp,
    ScrollPageDown,
    ScrollTop,
    ScrollBottom,
    ClearToCursor,
    ToggleFullscreen,
    Minimize,
    Hide,
    TogglePalette,
    ToggleAgentMode,
    FocusWorkspace(usize),
    NextWorkspace,
    PrevWorkspace,
}

/// What a key press is, in every form a binding might match on.
pub struct KeyId {
    /// The layout's character without modifiers, lowercased.
    pub ch: Option<char>,
    pub named: Option<NamedKey>,
    pub code: Option<KeyCode>,
}

#[derive(Clone, Copy)]
struct Mods {
    cmd: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
}

impl Mods {
    fn is(&self, cmd: bool, ctrl: bool, shift: bool, alt: bool) -> bool {
        self.cmd == cmd && self.ctrl == ctrl && self.shift == shift && self.alt == alt
    }
    fn cmd(&self) -> bool {
        self.is(true, false, false, false)
    }
    fn cmd_shift(&self) -> bool {
        self.is(true, false, true, false)
    }
    fn kitty(&self) -> bool {
        self.is(false, true, true, false)
    }
    fn opt(&self) -> bool {
        self.is(false, false, false, true)
    }
}

impl KeyId {
    fn char(&self, c: char) -> bool {
        self.ch == Some(c)
    }
    fn named(&self, n: NamedKey) -> bool {
        self.named.as_ref() == Some(&n)
    }
    fn code(&self, c: KeyCode) -> bool {
        self.code == Some(c)
    }
    /// Punctuation moves around between layouts, so accept the character or the key position.
    fn punct(&self, c: char, code: KeyCode) -> bool {
        self.char(c) || self.code(code)
    }
    fn digit(&self) -> Option<usize> {
        use KeyCode::*;
        let codes = [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9];
        codes.iter().position(|c| self.code(*c))
    }
}

pub fn lookup(k: &KeyId, state: ModifiersState) -> Option<Action> {
    use Action::*;
    let m = Mods {
        cmd: state.super_key(),
        ctrl: state.control_key(),
        shift: state.shift_key(),
        alt: state.alt_key(),
    };

    // keymaps.conf
    if m.cmd() {
        if k.char('w') {
            return Some(SendText(b"\x1b[87;5u"));
        }
        if k.named(NamedKey::Delete) {
            return Some(SendText(b"\x0b"));
        }
        if k.named(NamedKey::Backspace) {
            return Some(SendText(b"\x15"));
        }
        if k.named(NamedKey::ArrowLeft) {
            return Some(SendText(b"\x01"));
        }
        if k.named(NamedKey::ArrowRight) {
            return Some(SendText(b"\x05"));
        }
    }
    if m.opt() {
        if k.named(NamedKey::ArrowLeft) {
            return Some(SendText(b"\x1bb"));
        }
        if k.named(NamedKey::ArrowRight) {
            return Some(SendText(b"\x1bf"));
        }
    }
    if m.cmd_shift() {
        if k.char('h') {
            return Some(GotoLayout(Layout::Horizontal));
        }
        if k.char('s') {
            return Some(GotoLayout(Layout::Stack));
        }
        if k.char('a') {
            return Some(ToggleAgentMode);
        }
        if k.char('k') {
            return Some(ClearToCursor);
        }
    }

    // kitty defaults on macOS
    if m.cmd() {
        let found = if k.named(NamedKey::Enter) {
            NewWindow
        } else if k.char('n') {
            NewOsWindow
        } else if k.char('t') {
            NewTab
        } else if k.char('q') {
            Quit
        } else if k.char('c') {
            Copy
        } else if k.char('v') {
            Paste
        } else if k.char('k') {
            TogglePalette
        } else if k.char('m') {
            Minimize
        } else if k.char('h') {
            Hide
        } else if k.char('+') || k.char('=') || k.code(KeyCode::Equal) {
            FontBigger
        } else if k.char('-') || k.code(KeyCode::Minus) {
            FontSmaller
        } else if k.char('0') || k.code(KeyCode::Digit0) {
            FontReset
        } else if k.named(NamedKey::ArrowUp) {
            ScrollLineUp
        } else if k.named(NamedKey::ArrowDown) {
            ScrollLineDown
        } else if k.named(NamedKey::PageUp) {
            ScrollPageUp
        } else if k.named(NamedKey::PageDown) {
            ScrollPageDown
        } else if k.named(NamedKey::Home) {
            ScrollTop
        } else if k.named(NamedKey::End) {
            ScrollBottom
        } else if let Some(n) = k.digit() {
            FocusWindow(n)
        } else {
            return None;
        };
        return Some(found);
    }

    if m.cmd_shift() {
        return if k.char('d') {
            Some(CloseWindow)
        } else if k.char('w') {
            Some(CloseOsWindow)
        } else if k.punct(']', KeyCode::BracketRight) || k.char('}') {
            Some(NextTab)
        } else if k.punct('[', KeyCode::BracketLeft) || k.char('{') {
            Some(PrevTab)
        } else if k.char('+') || k.char('=') || k.code(KeyCode::Equal) {
            Some(FontBigger)
        } else {
            None
        };
    }

    if m.is(true, true, false, false) && k.char('f') {
        return Some(ToggleFullscreen);
    }
    if m.is(true, true, false, false) {
        if let Some(n) = k.digit() {
            return Some(FocusWorkspace(n));
        }
        if k.punct(']', KeyCode::BracketRight) {
            return Some(NextWorkspace);
        }
        if k.punct('[', KeyCode::BracketLeft) {
            return Some(PrevWorkspace);
        }
    }
    if m.is(false, true, false, false) && k.named(NamedKey::Tab) {
        return Some(NextTab);
    }

    if m.kitty() {
        let found = if k.named(NamedKey::Enter) {
            NewWindow
        } else if k.char('n') {
            NewOsWindow
        } else if k.char('w') {
            CloseWindow
        } else if k.punct(']', KeyCode::BracketRight) {
            NextWindow
        } else if k.punct('[', KeyCode::BracketLeft) {
            PrevWindow
        } else if k.char('f') {
            MoveWindowForward
        } else if k.char('b') {
            MoveWindowBackward
        } else if k.punct('`', KeyCode::Backquote) {
            MoveWindowToTop
        } else if k.char('t') {
            NewTab
        } else if k.char('q') {
            CloseTab
        } else if k.named(NamedKey::ArrowRight) {
            NextTab
        } else if k.named(NamedKey::ArrowLeft) || k.named(NamedKey::Tab) {
            PrevTab
        } else if k.punct('.', KeyCode::Period) {
            MoveTabForward
        } else if k.punct(',', KeyCode::Comma) {
            MoveTabBackward
        } else if k.char('l') {
            NextLayout
        } else if k.char('c') {
            Copy
        } else if k.char('v') {
            Paste
        } else if k.punct('=', KeyCode::Equal) || k.char('+') {
            FontBigger
        } else if k.punct('-', KeyCode::Minus) || k.char('_') {
            FontSmaller
        } else if k.named(NamedKey::Backspace) {
            FontReset
        } else if k.named(NamedKey::ArrowUp) || k.char('k') {
            ScrollLineUp
        } else if k.named(NamedKey::ArrowDown) || k.char('j') {
            ScrollLineDown
        } else if k.named(NamedKey::PageUp) {
            ScrollPageUp
        } else if k.named(NamedKey::PageDown) {
            ScrollPageDown
        } else if k.named(NamedKey::Home) {
            ScrollTop
        } else if k.named(NamedKey::End) {
            ScrollBottom
        } else if let Some(n) = k.digit() {
            FocusWindow(n)
        } else {
            return None;
        };
        return Some(found);
    }

    if m.is(true, false, false, true) {
        if k.named(NamedKey::PageUp) {
            return Some(ScrollLineUp);
        }
        if k.named(NamedKey::PageDown) {
            return Some(ScrollLineDown);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(c: char) -> KeyId {
        KeyId { ch: Some(c), named: None, code: None }
    }

    fn code(c: KeyCode) -> KeyId {
        KeyId { ch: None, named: None, code: Some(c) }
    }

    const CMD: ModifiersState = ModifiersState::SUPER;

    #[test]
    fn cmd_k_opens_the_palette_and_cmd_shift_k_clears() {
        assert_eq!(lookup(&ch('k'), CMD), Some(Action::TogglePalette));
        assert_eq!(lookup(&ch('k'), CMD | ModifiersState::SHIFT), Some(Action::ClearToCursor));
    }

    #[test]
    fn cmd_shift_a_toggles_agent_mode() {
        assert_eq!(lookup(&ch('a'), CMD | ModifiersState::SHIFT), Some(Action::ToggleAgentMode));
    }

    #[test]
    fn ctrl_cmd_digits_focus_workspaces() {
        let m = CMD | ModifiersState::CONTROL;
        assert_eq!(lookup(&code(KeyCode::Digit1), m), Some(Action::FocusWorkspace(0)));
        assert_eq!(lookup(&code(KeyCode::Digit9), m), Some(Action::FocusWorkspace(8)));
        assert_eq!(lookup(&code(KeyCode::Digit2), CMD), Some(Action::FocusWindow(1)));
    }

    #[test]
    fn ctrl_cmd_brackets_cycle_workspaces_and_f_stays_fullscreen() {
        let m = CMD | ModifiersState::CONTROL;
        assert_eq!(lookup(&ch(']'), m), Some(Action::NextWorkspace));
        assert_eq!(lookup(&code(KeyCode::BracketLeft), m), Some(Action::PrevWorkspace));
        assert_eq!(lookup(&ch('f'), m), Some(Action::ToggleFullscreen));
    }
}
