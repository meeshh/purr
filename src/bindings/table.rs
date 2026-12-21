//! The binding table: which chord and key does what, and how each shortcut reads on each platform.

use winit::keyboard::{KeyCode, ModifiersState, NamedKey};

use super::Key::{Char, Code, Named};
use super::{Action, Panel, Platform};
use crate::layout::Layout;

/// The modifier combination a binding needs on each platform, or `None` where it doesn't exist there. Any other
/// combination goes to the terminal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Chord {
    pub(super) mac: Option<ModifiersState>,
    pub(super) linux: Option<ModifiersState>,
}

impl Chord {
    pub(super) const fn on(self, p: Platform) -> Option<ModifiersState> {
        match p {
            Platform::Mac => self.mac,
            Platform::Linux => self.linux,
        }
    }
}

const SHIFT: ModifiersState = ModifiersState::SHIFT;
const CONTROL: ModifiersState = ModifiersState::CONTROL;
const ALT: ModifiersState = ModifiersState::ALT;
const SUPER: ModifiersState = ModifiersState::SUPER;
const CS: ModifiersState = CONTROL.union(SHIFT);

/// cmd on macOS, ctrl+shift on Linux.
pub(super) const PRIMARY: Chord = Chord { mac: Some(SUPER), linux: Some(CS) };
const PRIMARY_SHIFT: Chord = Chord { mac: Some(SUPER.union(SHIFT)), linux: Some(CS.union(ALT)) };
pub(super) const PRIMARY_CTRL: Chord = Chord { mac: Some(SUPER.union(CONTROL)), linux: Some(CONTROL.union(ALT)) };
/// cmd bindings that macOS only has.
const MAC_CMD: Chord = Chord { mac: Some(SUPER), linux: None };
const MAC_CMD_OPT: Chord = Chord { mac: Some(SUPER.union(ALT)), linux: None };
const CTRL: Chord = Chord { mac: Some(CONTROL), linux: Some(CONTROL) };
const OPT: Chord = Chord { mac: Some(ALT), linux: Some(ALT) };
/// ctrl+shift, kitty's `kitty_mod`.
pub(super) const KITTY: Chord = Chord { mac: Some(CS), linux: Some(CS) };
/// `kitty_mod` bindings that macOS only has: on Linux ctrl+shift is the primary modifier and these keys are taken.
const MAC_KITTY: Chord = Chord { mac: Some(CS), linux: None };
/// The Linux stand-ins for the `MAC_KITTY` bindings the primary modifier took.
const LINUX_KITTY_ALT: Chord = Chord { mac: None, linux: Some(CS.union(ALT)) };

/// Every binding, checked in order; the first match wins. The keymaps.conf overrides come first, then kitty's
/// macOS defaults.
pub(super) const BINDINGS: &[(Chord, &[super::Key], Action)] = &[
    // keymaps.conf
    (MAC_CMD, &[Char('w')], Action::SendText(b"\x1b[87;5u")),
    (MAC_CMD, &[Named(NamedKey::Delete)], Action::SendText(b"\x0b")),
    (MAC_CMD, &[Named(NamedKey::Backspace)], Action::SendText(b"\x15")),
    (MAC_CMD, &[Named(NamedKey::ArrowLeft)], Action::SendText(b"\x01")),
    (MAC_CMD, &[Named(NamedKey::ArrowRight)], Action::SendText(b"\x05")),
    (OPT, &[Named(NamedKey::ArrowLeft)], Action::SendText(b"\x1bb")),
    (OPT, &[Named(NamedKey::ArrowRight)], Action::SendText(b"\x1bf")),
    (PRIMARY_SHIFT, &[Char('h')], Action::GotoLayout(Layout::Horizontal)),
    (PRIMARY_SHIFT, &[Char('s')], Action::GotoLayout(Layout::Stack)),
    (PRIMARY_SHIFT, &[Char('a')], Action::ToggleAgentMode),
    (PRIMARY_SHIFT, &[Char('k')], Action::ClearToCursor),
    (PRIMARY_SHIFT, &[Named(NamedKey::ArrowUp)], Action::PrevPrompt),
    (PRIMARY_SHIFT, &[Named(NamedKey::ArrowDown)], Action::NextPrompt),
    (PRIMARY_SHIFT, &[Char('o')], Action::SelectOutput),
    (PRIMARY_SHIFT, &[Char('m')], Action::MoveSession),
    (PRIMARY_SHIFT, &[Char('x')], Action::DetachSession),
    (PRIMARY_SHIFT, &[Char('j')], Action::HideSession),
    (PRIMARY_SHIFT, &[Char('u')], Action::ShowHidden),
    (PRIMARY_SHIFT, &[Code(KeyCode::Digit1)], Action::FocusPanel(Panel::Workspaces)),
    (PRIMARY_SHIFT, &[Code(KeyCode::Digit2)], Action::FocusPanel(Panel::Sessions)),
    (PRIMARY_SHIFT, &[Code(KeyCode::Digit0)], Action::FocusPanel(Panel::Terminal)),
    // kitty's macOS defaults: cmd
    (PRIMARY, &[Named(NamedKey::Enter)], Action::NewWindow),
    (PRIMARY, &[Char('n')], Action::NewOsWindow),
    (PRIMARY, &[Char('t')], Action::NewTab),
    (PRIMARY, &[Char('q')], Action::Quit),
    (PRIMARY, &[Char('c')], Action::Copy),
    (PRIMARY, &[Char('v')], Action::Paste),
    (PRIMARY, &[Char('k')], Action::TogglePalette),
    (PRIMARY, &[Char('g')], Action::GitView),
    (PRIMARY, &[Char('f')], Action::Search),
    (PRIMARY, &[Char('m')], Action::Minimize),
    (MAC_CMD, &[Char('h')], Action::Hide),
    (PRIMARY, &[Char('+'), Char('='), Code(KeyCode::Equal)], Action::FontBigger),
    (PRIMARY, &[Char('-'), Code(KeyCode::Minus)], Action::FontSmaller),
    (PRIMARY, &[Char('0'), Code(KeyCode::Digit0)], Action::FontReset),
    (PRIMARY, &[Named(NamedKey::ArrowUp)], Action::ScrollLineUp),
    (PRIMARY, &[Named(NamedKey::ArrowDown)], Action::ScrollLineDown),
    (PRIMARY, &[Named(NamedKey::PageUp)], Action::ScrollPageUp),
    (PRIMARY, &[Named(NamedKey::PageDown)], Action::ScrollPageDown),
    (PRIMARY, &[Named(NamedKey::Home)], Action::ScrollTop),
    (PRIMARY, &[Named(NamedKey::End)], Action::ScrollBottom),
    // cmd+shift
    (PRIMARY_SHIFT, &[Char('d')], Action::CloseWindow),
    (PRIMARY_SHIFT, &[Named(NamedKey::Enter)], Action::ToggleZoom),
    (PRIMARY_SHIFT, &[Char('w')], Action::CloseOsWindow),
    (PRIMARY_SHIFT, &[Char(']'), Code(KeyCode::BracketRight), Char('}')], Action::NextTab),
    (PRIMARY_SHIFT, &[Char('['), Code(KeyCode::BracketLeft), Char('{')], Action::PrevTab),
    (PRIMARY_SHIFT, &[Char('+'), Char('='), Code(KeyCode::Equal)], Action::FontBigger),
    // cmd+ctrl, ctrl, cmd+opt
    (PRIMARY_CTRL, &[Char('f')], Action::ToggleFullscreen),
    (PRIMARY_CTRL, &[Char(']'), Code(KeyCode::BracketRight)], Action::NextWorkspace),
    (PRIMARY_CTRL, &[Char('['), Code(KeyCode::BracketLeft)], Action::PrevWorkspace),
    (CTRL, &[Named(NamedKey::Tab)], Action::NextTab),
    (MAC_CMD_OPT, &[Named(NamedKey::PageUp)], Action::ScrollLineUp),
    (MAC_CMD_OPT, &[Named(NamedKey::PageDown)], Action::ScrollLineDown),
    // kitty_mod
    (KITTY, &[Named(NamedKey::Enter)], Action::NewWindow),
    (KITTY, &[Char('n')], Action::NewOsWindow),
    (KITTY, &[Char('w')], Action::CloseWindow),
    (KITTY, &[Char(']'), Code(KeyCode::BracketRight)], Action::NextWindow),
    (KITTY, &[Char('['), Code(KeyCode::BracketLeft)], Action::PrevWindow),
    (MAC_KITTY, &[Char('f')], Action::MoveWindowForward),
    (MAC_KITTY, &[Char('b')], Action::MoveWindowBackward),
    (KITTY, &[Char('`'), Code(KeyCode::Backquote)], Action::MoveWindowToTop),
    (KITTY, &[Char('t')], Action::NewTab),
    (MAC_KITTY, &[Char('q')], Action::CloseTab),
    (KITTY, &[Named(NamedKey::ArrowRight)], Action::NextTab),
    (KITTY, &[Named(NamedKey::ArrowLeft), Named(NamedKey::Tab)], Action::PrevTab),
    (KITTY, &[Char('.'), Code(KeyCode::Period)], Action::MoveTabForward),
    (KITTY, &[Char(','), Code(KeyCode::Comma)], Action::MoveTabBackward),
    (KITTY, &[Char('l')], Action::NextLayout),
    (KITTY, &[Char('c')], Action::Copy),
    (KITTY, &[Char('v')], Action::Paste),
    (KITTY, &[Char('='), Code(KeyCode::Equal), Char('+')], Action::FontBigger),
    (KITTY, &[Char('-'), Code(KeyCode::Minus), Char('_')], Action::FontSmaller),
    (KITTY, &[Named(NamedKey::Backspace)], Action::FontReset),
    (KITTY, &[Named(NamedKey::ArrowUp)], Action::ScrollLineUp),
    (MAC_KITTY, &[Char('k')], Action::ScrollLineUp),
    (KITTY, &[Named(NamedKey::ArrowDown)], Action::ScrollLineDown),
    (MAC_KITTY, &[Char('j')], Action::ScrollLineDown),
    (KITTY, &[Named(NamedKey::PageUp)], Action::ScrollPageUp),
    (KITTY, &[Named(NamedKey::PageDown)], Action::ScrollPageDown),
    (KITTY, &[Named(NamedKey::Home)], Action::ScrollTop),
    (KITTY, &[Named(NamedKey::End)], Action::ScrollBottom),
    // Linux: close tab and move split, which ctrl+shift+q/f/b can't be there
    (LINUX_KITTY_ALT, &[Char('q')], Action::CloseTab),
    (LINUX_KITTY_ALT, &[Char('f')], Action::MoveWindowForward),
    (LINUX_KITTY_ALT, &[Char('b')], Action::MoveWindowBackward),
];

/// Every shortcut as people read it on macOS and on Linux ("" = none there), for the palette's command hints and its
/// `?` list. Rows whose action takes a number run with the first one (workspace 1, window 1, …).
const SHORTCUTS: &[(&str, &str, &str, Action)] = {
    use Action::*;
    &[
        ("cmd+k", "ctrl+shift+k", "Command palette", TogglePalette),
        ("cmd+shift+a", "ctrl+shift+alt+a", "Toggle agent mode", ToggleAgentMode),
        ("cmd+shift+1", "ctrl+shift+alt+1", "Focus the workspaces panel", FocusPanel(Panel::Workspaces)),
        ("cmd+shift+2", "ctrl+shift+alt+2", "Focus the sessions panel", FocusPanel(Panel::Sessions)),
        ("cmd+shift+0", "ctrl+shift+alt+0", "Back to the terminal (esc in a panel)", FocusPanel(Panel::Terminal)),
        ("ctrl+cmd+1..9", "ctrl+alt+1..9", "Go to workspace n", FocusWorkspace(0)),
        ("ctrl+cmd+]", "ctrl+alt+]", "Next workspace", NextWorkspace),
        ("ctrl+cmd+[", "ctrl+alt+[", "Previous workspace", PrevWorkspace),
        ("cmd+shift+m", "ctrl+shift+alt+m", "Move the session to another workspace", MoveSession),
        ("cmd+shift+x", "ctrl+shift+alt+x", "Detach the session to Stray", DetachSession),
        ("cmd+shift+j", "ctrl+shift+alt+j", "Hide the session", HideSession),
        ("cmd+shift+u", "ctrl+shift+alt+u", "Show a hidden session", ShowHidden),
        ("cmd+g", "ctrl+shift+g", "Git (again to go back)", GitView),
        ("cmd+t", "ctrl+shift+t", "New tab", NewTab),
        ("ctrl+shift+q", "ctrl+shift+alt+q", "Close tab", CloseTab),
        ("cmd+shift+]", "ctrl+shift+alt+]", "Next tab", NextTab),
        ("cmd+shift+[", "ctrl+shift+alt+[", "Previous tab", PrevTab),
        ("ctrl+shift+.", "ctrl+shift+.", "Move tab forward", MoveTabForward),
        ("ctrl+shift+,", "ctrl+shift+,", "Move tab back", MoveTabBackward),
        ("cmd+enter", "ctrl+shift+enter", "New split", NewWindow),
        ("cmd+shift+d", "ctrl+shift+alt+d", "Close split", CloseWindow),
        ("cmd+shift+enter", "ctrl+shift+alt+enter", "Zoom the split (again to restore)", ToggleZoom),
        ("ctrl+shift+]", "ctrl+shift+]", "Next split or panel", NextWindow),
        ("ctrl+shift+[", "ctrl+shift+[", "Previous split or panel", PrevWindow),
        ("cmd+1..9", "ctrl+shift+1..9", "Go to split n", FocusWindow(0)),
        ("ctrl+shift+f", "ctrl+shift+alt+f", "Move split forward", MoveWindowForward),
        ("ctrl+shift+b", "ctrl+shift+alt+b", "Move split back", MoveWindowBackward),
        ("ctrl+shift+`", "ctrl+shift+`", "Move split to the top", MoveWindowToTop),
        ("ctrl+shift+l", "ctrl+shift+l", "Next layout", NextLayout),
        ("cmd+shift+h", "ctrl+shift+alt+h", "Horizontal layout", GotoLayout(Layout::Horizontal)),
        ("cmd+shift+s", "ctrl+shift+alt+s", "Stack layout", GotoLayout(Layout::Stack)),
        ("cmd+n", "ctrl+shift+n", "New OS window", NewOsWindow),
        ("cmd+shift+w", "ctrl+shift+alt+w", "Close OS window", CloseOsWindow),
        ("ctrl+cmd+f", "ctrl+alt+f", "Toggle fullscreen", ToggleFullscreen),
        ("cmd+c", "ctrl+shift+c", "Copy", Copy),
        ("cmd+v", "ctrl+shift+v", "Paste", Paste),
        ("cmd+plus", "ctrl+shift+plus", "Bigger font", FontBigger),
        ("cmd+minus", "ctrl+shift+minus", "Smaller font", FontSmaller),
        ("cmd+0", "ctrl+shift+0", "Reset font size", FontReset),
        ("cmd+shift+k", "ctrl+shift+alt+k", "Clear the screen and scrollback", ClearToCursor),
        ("cmd+f", "ctrl+shift+f", "Search the scrollback", Search),
        ("cmd+shift+up / down", "ctrl+shift+alt+up / down", "Jump to the previous / next prompt", PrevPrompt),
        ("cmd+shift+o", "ctrl+shift+alt+o", "Select the last command's output", SelectOutput),
        ("cmd+up / down", "ctrl+shift+up / down", "Scroll a line", ScrollLineUp),
        ("cmd+page up / down", "ctrl+shift+page up / down", "Scroll a page", ScrollPageUp),
        ("cmd+home / end", "ctrl+shift+home / end", "Scroll to the top / bottom", ScrollTop),
        ("cmd+m", "ctrl+shift+m", "Minimize", Minimize),
        ("cmd+h", "", "Hide purr", Hide),
        ("cmd+q", "ctrl+shift+q", "Quit", Quit),
    ]
};

/// The shortcuts that exist on `p`: keys, label and action.
pub fn shortcuts_on(p: Platform) -> impl Iterator<Item = (&'static str, &'static str, Action)> {
    SHORTCUTS.iter().filter_map(move |(mac, linux, label, action)| {
        let keys = if p == Platform::Mac { *mac } else { *linux };
        (!keys.is_empty()).then_some((keys, *label, *action))
    })
}

/// The shortcuts of the platform purr runs on.
pub fn shortcuts() -> impl Iterator<Item = (&'static str, &'static str, Action)> {
    shortcuts_on(Platform::current())
}
