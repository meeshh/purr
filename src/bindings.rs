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
    /// The focused split fills the tab, or the tab's layout comes back.
    ToggleZoom,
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
    Search,
    ScrollLineUp,
    ScrollLineDown,
    ScrollPageUp,
    ScrollPageDown,
    ScrollTop,
    ScrollBottom,
    ClearToCursor,
    /// Jump to the previous / next prompt (OSC 133 marks), or select the last command's output.
    PrevPrompt,
    NextPrompt,
    SelectOutput,
    ToggleFullscreen,
    Minimize,
    Hide,
    TogglePalette,
    ToggleAgentMode,
    FocusWorkspace(usize),
    NextWorkspace,
    PrevWorkspace,
    FocusTab(usize),
    FocusPanel(Panel),
    /// lazygit in its own tab, or back from it.
    Lazygit,
    /// purr's git view in its own tab, or back from it.
    GitView,
    /// Turns off the modes a crashed program left on (mouse reporting, bracketed paste, …).
    ResetTerminal,
    /// Copies the pane's scrollback and screen as text.
    CopyScrollback,
    /// Copies the id of the agent session in the pane, when a hook reported one.
    CopySessionId,
}

/// Where the keyboard goes in agent mode: the terminal, or one of the sidebar's panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Panel {
    #[default]
    Terminal,
    Workspaces,
    Sessions,
}

/// Every shortcut as people read it, for the palette's command hints and its `?` list.
/// Rows whose action takes a number run with the first one (workspace 1, window 1, …).
pub const SHORTCUTS: &[(&str, &str, Action)] = {
    use Action::*;
    &[
        ("cmd+k", "Command palette", TogglePalette),
        ("cmd+shift+a", "Toggle agent mode", ToggleAgentMode),
        ("cmd+shift+1", "Focus the workspaces panel", FocusPanel(Panel::Workspaces)),
        ("cmd+shift+2", "Focus the sessions panel", FocusPanel(Panel::Sessions)),
        ("cmd+shift+0", "Back to the terminal (esc in a panel)", FocusPanel(Panel::Terminal)),
        ("ctrl+cmd+1..9", "Go to workspace n", FocusWorkspace(0)),
        ("ctrl+cmd+]", "Next workspace", NextWorkspace),
        ("ctrl+cmd+[", "Previous workspace", PrevWorkspace),
        ("cmd+g", "Git (again to go back)", GitView),
        ("cmd+t", "New tab", NewTab),
        ("ctrl+shift+q", "Close tab", CloseTab),
        ("cmd+shift+]", "Next tab", NextTab),
        ("cmd+shift+[", "Previous tab", PrevTab),
        ("ctrl+shift+.", "Move tab forward", MoveTabForward),
        ("ctrl+shift+,", "Move tab back", MoveTabBackward),
        ("cmd+enter", "New split", NewWindow),
        ("cmd+shift+d", "Close split", CloseWindow),
        ("cmd+shift+enter", "Zoom the split (again to restore)", ToggleZoom),
        ("ctrl+shift+]", "Next split or panel", NextWindow),
        ("ctrl+shift+[", "Previous split or panel", PrevWindow),
        ("cmd+1..9", "Go to split n", FocusWindow(0)),
        ("ctrl+shift+f", "Move split forward", MoveWindowForward),
        ("ctrl+shift+b", "Move split back", MoveWindowBackward),
        ("ctrl+shift+`", "Move split to the top", MoveWindowToTop),
        ("ctrl+shift+l", "Next layout", NextLayout),
        ("cmd+shift+h", "Horizontal layout", GotoLayout(Layout::Horizontal)),
        ("cmd+shift+s", "Stack layout", GotoLayout(Layout::Stack)),
        ("cmd+n", "New OS window", NewOsWindow),
        ("cmd+shift+w", "Close OS window", CloseOsWindow),
        ("ctrl+cmd+f", "Toggle fullscreen", ToggleFullscreen),
        ("cmd+c", "Copy", Copy),
        ("cmd+v", "Paste", Paste),
        ("cmd+plus", "Bigger font", FontBigger),
        ("cmd+minus", "Smaller font", FontSmaller),
        ("cmd+0", "Reset font size", FontReset),
        ("cmd+shift+k", "Clear the screen and scrollback", ClearToCursor),
        ("cmd+f", "Search the scrollback", Search),
        ("cmd+shift+up / down", "Jump to the previous / next prompt", PrevPrompt),
        ("cmd+shift+o", "Select the last command's output", SelectOutput),
        ("cmd+up / down", "Scroll a line", ScrollLineUp),
        ("cmd+page up / down", "Scroll a page", ScrollPageUp),
        ("cmd+home / end", "Scroll to the top / bottom", ScrollTop),
        ("cmd+m", "Minimize", Minimize),
        ("cmd+h", "Hide purr", Hide),
        ("cmd+q", "Quit", Quit),
    ]
};

/// The keys for `action`, as shown in the palette, or "" when it has none.
pub fn keys_for(action: Action) -> String {
    match action {
        Action::FocusWorkspace(i) if i < 9 => format!("ctrl+cmd+{}", i + 1),
        Action::FocusWindow(i) if i < 9 => format!("cmd+{}", i + 1),
        _ => SHORTCUTS.iter().find(|(_, _, a)| *a == action).map_or_else(String::new, |(k, _, _)| k.to_string()),
    }
}

/// What a key press is, in every form a binding might match on.
pub struct KeyId {
    /// The layout's character without modifiers, lowercased.
    pub ch: Option<char>,
    pub named: Option<NamedKey>,
    pub code: Option<KeyCode>,
}

impl KeyId {
    fn is(&self, key: Key) -> bool {
        match key {
            Key::Char(c) => self.ch == Some(c),
            Key::Named(n) => self.named == Some(n),
            Key::Code(c) => self.code == Some(c),
        }
    }

    fn digit(&self) -> Option<usize> {
        use KeyCode::*;
        let codes = [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9];
        codes.iter().position(|c| self.code == Some(*c))
    }
}

/// One way a binding can name a key. Punctuation moves around between layouts, so bindings for it list both the
/// character and the key position.
#[derive(Clone, Copy, PartialEq)]
enum Key {
    Char(char),
    Named(NamedKey),
    Code(KeyCode),
}

/// The modifier combinations purr binds. Any other combination goes to the terminal.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chord {
    Cmd,
    CmdShift,
    CmdCtrl,
    CmdOpt,
    Ctrl,
    Opt,
    /// ctrl+shift, kitty's `kitty_mod`.
    Kitty,
}

impl Chord {
    fn of(state: ModifiersState) -> Option<Self> {
        match (state.super_key(), state.control_key(), state.shift_key(), state.alt_key()) {
            (true, false, false, false) => Some(Self::Cmd),
            (true, false, true, false) => Some(Self::CmdShift),
            (true, true, false, false) => Some(Self::CmdCtrl),
            (true, false, false, true) => Some(Self::CmdOpt),
            (false, true, false, false) => Some(Self::Ctrl),
            (false, false, false, true) => Some(Self::Opt),
            (false, true, true, false) => Some(Self::Kitty),
            _ => None,
        }
    }
}

use Chord::{Cmd, CmdCtrl, CmdOpt, CmdShift, Ctrl, Kitty, Opt};
use Key::{Char, Code, Named};

/// Every binding, checked in order; the first match wins. The keymaps.conf overrides come first, then kitty's
/// macOS defaults.
const BINDINGS: &[(Chord, &[Key], Action)] = &[
    // keymaps.conf
    (Cmd, &[Char('w')], Action::SendText(b"\x1b[87;5u")),
    (Cmd, &[Named(NamedKey::Delete)], Action::SendText(b"\x0b")),
    (Cmd, &[Named(NamedKey::Backspace)], Action::SendText(b"\x15")),
    (Cmd, &[Named(NamedKey::ArrowLeft)], Action::SendText(b"\x01")),
    (Cmd, &[Named(NamedKey::ArrowRight)], Action::SendText(b"\x05")),
    (Opt, &[Named(NamedKey::ArrowLeft)], Action::SendText(b"\x1bb")),
    (Opt, &[Named(NamedKey::ArrowRight)], Action::SendText(b"\x1bf")),
    (CmdShift, &[Char('h')], Action::GotoLayout(Layout::Horizontal)),
    (CmdShift, &[Char('s')], Action::GotoLayout(Layout::Stack)),
    (CmdShift, &[Char('a')], Action::ToggleAgentMode),
    (CmdShift, &[Char('k')], Action::ClearToCursor),
    (CmdShift, &[Named(NamedKey::ArrowUp)], Action::PrevPrompt),
    (CmdShift, &[Named(NamedKey::ArrowDown)], Action::NextPrompt),
    (CmdShift, &[Char('o')], Action::SelectOutput),
    (CmdShift, &[Code(KeyCode::Digit1)], Action::FocusPanel(Panel::Workspaces)),
    (CmdShift, &[Code(KeyCode::Digit2)], Action::FocusPanel(Panel::Sessions)),
    (CmdShift, &[Code(KeyCode::Digit0)], Action::FocusPanel(Panel::Terminal)),
    // kitty's macOS defaults: cmd
    (Cmd, &[Named(NamedKey::Enter)], Action::NewWindow),
    (Cmd, &[Char('n')], Action::NewOsWindow),
    (Cmd, &[Char('t')], Action::NewTab),
    (Cmd, &[Char('q')], Action::Quit),
    (Cmd, &[Char('c')], Action::Copy),
    (Cmd, &[Char('v')], Action::Paste),
    (Cmd, &[Char('k')], Action::TogglePalette),
    (Cmd, &[Char('g')], Action::GitView),
    (Cmd, &[Char('f')], Action::Search),
    (Cmd, &[Char('m')], Action::Minimize),
    (Cmd, &[Char('h')], Action::Hide),
    (Cmd, &[Char('+'), Char('='), Code(KeyCode::Equal)], Action::FontBigger),
    (Cmd, &[Char('-'), Code(KeyCode::Minus)], Action::FontSmaller),
    (Cmd, &[Char('0'), Code(KeyCode::Digit0)], Action::FontReset),
    (Cmd, &[Named(NamedKey::ArrowUp)], Action::ScrollLineUp),
    (Cmd, &[Named(NamedKey::ArrowDown)], Action::ScrollLineDown),
    (Cmd, &[Named(NamedKey::PageUp)], Action::ScrollPageUp),
    (Cmd, &[Named(NamedKey::PageDown)], Action::ScrollPageDown),
    (Cmd, &[Named(NamedKey::Home)], Action::ScrollTop),
    (Cmd, &[Named(NamedKey::End)], Action::ScrollBottom),
    // cmd+shift
    (CmdShift, &[Char('d')], Action::CloseWindow),
    (CmdShift, &[Named(NamedKey::Enter)], Action::ToggleZoom),
    (CmdShift, &[Char('w')], Action::CloseOsWindow),
    (CmdShift, &[Char(']'), Code(KeyCode::BracketRight), Char('}')], Action::NextTab),
    (CmdShift, &[Char('['), Code(KeyCode::BracketLeft), Char('{')], Action::PrevTab),
    (CmdShift, &[Char('+'), Char('='), Code(KeyCode::Equal)], Action::FontBigger),
    // cmd+ctrl, ctrl, cmd+opt
    (CmdCtrl, &[Char('f')], Action::ToggleFullscreen),
    (CmdCtrl, &[Char(']'), Code(KeyCode::BracketRight)], Action::NextWorkspace),
    (CmdCtrl, &[Char('['), Code(KeyCode::BracketLeft)], Action::PrevWorkspace),
    (Ctrl, &[Named(NamedKey::Tab)], Action::NextTab),
    (CmdOpt, &[Named(NamedKey::PageUp)], Action::ScrollLineUp),
    (CmdOpt, &[Named(NamedKey::PageDown)], Action::ScrollLineDown),
    // kitty_mod
    (Kitty, &[Named(NamedKey::Enter)], Action::NewWindow),
    (Kitty, &[Char('n')], Action::NewOsWindow),
    (Kitty, &[Char('w')], Action::CloseWindow),
    (Kitty, &[Char(']'), Code(KeyCode::BracketRight)], Action::NextWindow),
    (Kitty, &[Char('['), Code(KeyCode::BracketLeft)], Action::PrevWindow),
    (Kitty, &[Char('f')], Action::MoveWindowForward),
    (Kitty, &[Char('b')], Action::MoveWindowBackward),
    (Kitty, &[Char('`'), Code(KeyCode::Backquote)], Action::MoveWindowToTop),
    (Kitty, &[Char('t')], Action::NewTab),
    (Kitty, &[Char('q')], Action::CloseTab),
    (Kitty, &[Named(NamedKey::ArrowRight)], Action::NextTab),
    (Kitty, &[Named(NamedKey::ArrowLeft), Named(NamedKey::Tab)], Action::PrevTab),
    (Kitty, &[Char('.'), Code(KeyCode::Period)], Action::MoveTabForward),
    (Kitty, &[Char(','), Code(KeyCode::Comma)], Action::MoveTabBackward),
    (Kitty, &[Char('l')], Action::NextLayout),
    (Kitty, &[Char('c')], Action::Copy),
    (Kitty, &[Char('v')], Action::Paste),
    (Kitty, &[Char('='), Code(KeyCode::Equal), Char('+')], Action::FontBigger),
    (Kitty, &[Char('-'), Code(KeyCode::Minus), Char('_')], Action::FontSmaller),
    (Kitty, &[Named(NamedKey::Backspace)], Action::FontReset),
    (Kitty, &[Named(NamedKey::ArrowUp), Char('k')], Action::ScrollLineUp),
    (Kitty, &[Named(NamedKey::ArrowDown), Char('j')], Action::ScrollLineDown),
    (Kitty, &[Named(NamedKey::PageUp)], Action::ScrollPageUp),
    (Kitty, &[Named(NamedKey::PageDown)], Action::ScrollPageDown),
    (Kitty, &[Named(NamedKey::Home)], Action::ScrollTop),
    (Kitty, &[Named(NamedKey::End)], Action::ScrollBottom),
];

/// The action bound to a key press, if any.
pub fn lookup(k: &KeyId, state: ModifiersState) -> Option<Action> {
    let chord = Chord::of(state)?;
    let bound = BINDINGS.iter().find(|(c, keys, _)| *c == chord && keys.iter().any(|key| k.is(*key)));
    if let Some((_, _, action)) = bound {
        return Some(*action);
    }
    // The digit rows: cmd and kitty_mod pick a window, cmd+ctrl a workspace.
    let n = k.digit()?;
    match chord {
        Cmd | Kitty => Some(Action::FocusWindow(n)),
        CmdCtrl => Some(Action::FocusWorkspace(n)),
        _ => None,
    }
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
    fn no_binding_is_shadowed_by_an_earlier_one() {
        for (i, (chord, keys, action)) in BINDINGS.iter().enumerate() {
            for key in *keys {
                let earlier = BINDINGS[..i].iter().find(|(c, ks, _)| c == chord && ks.contains(key));
                assert!(earlier.is_none(), "{action:?} is unreachable: an earlier binding takes the same key");
            }
        }
    }

    #[test]
    fn cmd_shift_enter_zooms_and_cmd_enter_opens_a_split() {
        let enter = KeyId { ch: None, named: Some(NamedKey::Enter), code: None };
        assert_eq!(lookup(&enter, CMD | ModifiersState::SHIFT), Some(Action::ToggleZoom));
        assert_eq!(lookup(&enter, CMD), Some(Action::NewWindow));
        assert_eq!(keys_for(Action::ToggleZoom), "cmd+shift+enter");
    }

    #[test]
    fn cmd_k_opens_the_palette_and_cmd_shift_k_clears() {
        assert_eq!(lookup(&ch('k'), CMD), Some(Action::TogglePalette));
        assert_eq!(lookup(&ch('k'), CMD | ModifiersState::SHIFT), Some(Action::ClearToCursor));
    }

    #[test]
    fn cmd_shift_digits_focus_panels() {
        let m = CMD | ModifiersState::SHIFT;
        assert_eq!(lookup(&code(KeyCode::Digit1), m), Some(Action::FocusPanel(Panel::Workspaces)));
        assert_eq!(lookup(&code(KeyCode::Digit2), m), Some(Action::FocusPanel(Panel::Sessions)));
        assert_eq!(lookup(&code(KeyCode::Digit0), m), Some(Action::FocusPanel(Panel::Terminal)));
    }

    #[test]
    fn shortcut_hints() {
        assert_eq!(keys_for(Action::NewTab), "cmd+t");
        assert_eq!(keys_for(Action::FocusWorkspace(2)), "ctrl+cmd+3");
        assert_eq!(keys_for(Action::FocusTab(0)), "");
    }

    #[test]
    fn cmd_g_opens_the_git_view() {
        assert_eq!(lookup(&ch('g'), CMD), Some(Action::GitView));
        assert_eq!(keys_for(Action::GitView), "cmd+g");
        assert_eq!(keys_for(Action::Lazygit), "");
    }

    #[test]
    fn cmd_f_searches_the_scrollback() {
        assert_eq!(lookup(&ch('f'), CMD), Some(Action::Search));
        assert_eq!(keys_for(Action::Search), "cmd+f");
    }

    #[test]
    fn cmd_shift_arrows_and_o_work_with_prompt_marks() {
        let m = CMD | ModifiersState::SHIFT;
        let named = |n| KeyId { ch: None, named: Some(n), code: None };
        assert_eq!(lookup(&named(NamedKey::ArrowUp), m), Some(Action::PrevPrompt));
        assert_eq!(lookup(&named(NamedKey::ArrowDown), m), Some(Action::NextPrompt));
        assert_eq!(lookup(&ch('o'), m), Some(Action::SelectOutput));
        assert_eq!(keys_for(Action::SelectOutput), "cmd+shift+o");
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
