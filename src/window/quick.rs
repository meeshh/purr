//! The quick terminal's window: what sets it apart from a normal one.

use super::OsWindow;

/// What a window is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Normal,
    Quick,
}

impl OsWindow {
    /// Makes this the quick terminal's window.
    pub fn set_quick(&mut self) {
        self.role = Role::Quick;
    }

    pub fn is_quick(&self) -> bool {
        self.role == Role::Quick
    }
}
