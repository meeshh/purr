//! kitty's default shortcuts, on macOS and on Linux, plus the overrides in keymaps.conf.
//! `kitty_mod` is ctrl+shift, as in kitty. On Linux ctrl+shift is also the primary modifier, where macOS uses cmd.

mod table;
#[cfg(test)]
mod tests;

use winit::keyboard::{KeyCode, ModifiersState, NamedKey};

use crate::layout::Layout;
use table::{BINDINGS, KITTY, PRIMARY, PRIMARY_CTRL};

pub use table::{shortcuts, shortcuts_on};

/// The platform whose shortcuts apply. Picked at run time, so both tables compile and are tested everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") { Self::Mac } else { Self::Linux }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    SendText(&'static [u8]),
    NewWindow,
    NewOsWindow,
    CloseWindow,
    /// The focused split fills the tab, or the tab's layout comes back.
    ToggleZoom,
    /// Keys typed in the focused pane go to every shell pane in the tab, or stop doing so.
    ToggleBroadcast,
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
    /// Pick another workspace for the active session (agent mode).
    MoveSession,
    /// Move the active session to the Stray workspace (agent mode).
    DetachSession,
    /// Hide the active session: it keeps running but leaves every tab.
    HideSession,
    /// Bring a hidden session back.
    ShowHidden,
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
    /// purr's git view in its own tab, or back from it.
    GitView,
    /// Opens the git view on what the active agent session changed. Has no shortcut: the palette and the sessions panel offer it.
    ReviewChanges,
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

/// The keys for `action` on this platform, as shown in the palette, or "" when it has none.
pub fn keys_for(action: Action) -> String {
    keys_for_on(Platform::current(), action)
}

pub fn keys_for_on(p: Platform, action: Action) -> String {
    match (p, action) {
        (Platform::Mac, Action::FocusWorkspace(i)) if i < 9 => format!("ctrl+cmd+{}", i + 1),
        (Platform::Linux, Action::FocusWorkspace(i)) if i < 9 => format!("ctrl+alt+{}", i + 1),
        (Platform::Mac, Action::FocusWindow(i)) if i < 9 => format!("cmd+{}", i + 1),
        (Platform::Linux, Action::FocusWindow(i)) if i < 9 => format!("ctrl+shift+{}", i + 1),
        _ => shortcuts_on(p).find(|(_, _, a)| *a == action).map_or_else(String::new, |(k, _, _)| k.to_string()),
    }
}

/// The action bound to a key press, if any.
pub fn lookup(k: &KeyId, state: ModifiersState) -> Option<Action> {
    lookup_on(Platform::current(), k, state)
}

fn lookup_on(p: Platform, k: &KeyId, state: ModifiersState) -> Option<Action> {
    let masked = state & (ModifiersState::SHIFT | ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER);
    let bound = BINDINGS.iter().find(|(c, keys, _)| c.on(p) == Some(masked) && keys.iter().any(|key| k.is(*key)));
    if let Some((_, _, action)) = bound {
        return Some(*action);
    }
    // The digit rows: the primary modifier and kitty_mod pick a window, primary+ctrl a workspace.
    let n = k.digit()?;
    if Some(masked) == PRIMARY.on(p) || Some(masked) == KITTY.on(p) {
        Some(Action::FocusWindow(n))
    } else if Some(masked) == PRIMARY_CTRL.on(p) {
        Some(Action::FocusWorkspace(n))
    } else {
        None
    }
}

/// Whether the primary modifier is held: cmd on macOS, ctrl+shift on Linux.
pub fn primary_held(mods: ModifiersState) -> bool {
    primary_held_on(Platform::current(), mods)
}

fn primary_held_on(p: Platform, mods: ModifiersState) -> bool {
    match p {
        Platform::Mac => mods.super_key(),
        Platform::Linux => mods.control_key() && mods.shift_key(),
    }
}

/// Whether the modifier that makes a click open a link is held: cmd on macOS, ctrl on Linux.
pub fn link_modifier_held(mods: ModifiersState) -> bool {
    link_modifier_held_on(Platform::current(), mods)
}

fn link_modifier_held_on(p: Platform, mods: ModifiersState) -> bool {
    match p {
        Platform::Mac => mods.super_key(),
        Platform::Linux => mods.control_key(),
    }
}
