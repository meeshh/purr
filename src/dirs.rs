//! Where purr keeps its data: the state directory (state.toml, updates) and the config directory (snippets.toml).
//! macOS uses `~/Library/Application Support/purr` for both; elsewhere they follow the XDG base directories.

use std::path::PathBuf;

#[cfg(any(not(target_os = "macos"), test))]
use std::ffi::OsString;

/// Directory for state.toml and downloaded updates.
#[cfg(target_os = "macos")]
pub fn state_dir() -> Option<PathBuf> {
    app_support()
}

/// Directory for user-edited files such as snippets.toml.
#[cfg(target_os = "macos")]
pub fn config_dir() -> Option<PathBuf> {
    app_support()
}

#[cfg(target_os = "macos")]
fn app_support() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/purr"))
}

/// `$XDG_STATE_HOME/purr`, default `~/.local/state/purr`.
#[cfg(not(target_os = "macos"))]
pub fn state_dir() -> Option<PathBuf> {
    xdg_dir(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"), ".local/state")
}

/// `$XDG_CONFIG_HOME/purr`, default `~/.config/purr`.
#[cfg(not(target_os = "macos"))]
pub fn config_dir() -> Option<PathBuf> {
    xdg_dir(std::env::var_os("XDG_CONFIG_HOME"), std::env::var_os("HOME"), ".config")
}

/// `var/purr` when the XDG variable is set to an absolute path (the spec says to ignore anything else), otherwise
/// `home/fallback/purr`. None when neither is usable.
#[cfg(any(not(target_os = "macos"), test))]
fn xdg_dir(var: Option<OsString>, home: Option<OsString>, fallback: &str) -> Option<PathBuf> {
    if let Some(dir) = var.map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(dir.join("purr"));
    }
    Some(PathBuf::from(home?).join(fallback).join("purr"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn uses_the_variable_when_absolute() {
        assert_eq!(xdg_dir(os("/x/state"), os("/home/u"), ".local/state"), Some(PathBuf::from("/x/state/purr")));
    }

    #[test]
    fn falls_back_to_home_when_unset() {
        let want = PathBuf::from("/home/u/.local/state/purr");
        assert_eq!(xdg_dir(None, os("/home/u"), ".local/state"), Some(want));
    }

    #[test]
    fn empty_variable_falls_back() {
        let want = PathBuf::from("/home/u/.local/state/purr");
        assert_eq!(xdg_dir(os(""), os("/home/u"), ".local/state"), Some(want));
    }

    #[test]
    fn relative_variable_falls_back() {
        let want = PathBuf::from("/home/u/.config/purr");
        assert_eq!(xdg_dir(os("rel/dir"), os("/home/u"), ".config"), Some(want));
    }

    #[test]
    fn no_variable_and_no_home_is_none() {
        assert_eq!(xdg_dir(None, None, ".config"), None);
    }
}
