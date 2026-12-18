//! What differs between operating systems: the menu bar, notifications, sounds, blur, links and
//! window chrome. Each OS has one module with the same public names; the rest of purr only
//! talks to `crate::platform`.

use std::ffi::CStr;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("purr builds on macOS and Linux");

/// `NSEventModifierFlags` for key equivalents.
pub const SHIFT: usize = 1 << 17;
pub const CTRL: usize = 1 << 18;
pub const ALT: usize = 1 << 19;
pub const CMD: usize = 1 << 20;

/// One menu entry. Items with a tag call back into purr; items with a selector are `AppKit`'s own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no menu bar yet"))]
pub enum MenuEntry {
    Item { title: String, tag: Option<usize>, selector: Option<&'static CStr>, key: &'static str, mods: usize },
    Separator,
    Submenu { title: String, entries: Vec<MenuEntry> },
}

/// What macOS should know a top-level menu is for.
#[derive(Clone, Copy, PartialEq)]
pub enum MenuRole {
    /// The first menu, titled with the app's name.
    App,
    Plain,
    /// macOS lists the open windows at its end.
    Windows,
    /// macOS adds its search field.
    Help,
}
