//! Upgrading through Homebrew: finds `brew`, runs the upgrade detached and reports how it ended.

use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use winit::event_loop::EventLoopProxy;

use super::Event;
use crate::pane::UserEvent;

/// purr's state directory + `/update` (`Application Support/purr/update` on macOS).
pub fn dir() -> PathBuf {
    crate::dirs::state_dir().unwrap_or_default().join("update")
}

/// The `brew` of the first prefix that has purr's cask installed.
fn brew_in(prefixes: &[&Path]) -> Option<PathBuf> {
    prefixes.iter().find(|p| p.join("Caskroom/purr").is_dir() && p.join("bin/brew").exists()).map(|p| p.join("bin/brew"))
}

/// The `brew` that installed this purr, if Homebrew did.
pub fn brew_install() -> Option<PathBuf> {
    brew_in(&[Path::new("/opt/homebrew"), Path::new("/usr/local")])
}

/// Whether the cask's `version` is in the Caskroom next to `brew`.
pub fn installed(brew: &Path, version: &str) -> bool {
    brew.parent().is_some_and(|bin| bin.join("../Caskroom/purr").join(version).is_dir())
}

fn run(brew: &Path) -> Result<(), String> {
    fs::create_dir_all(dir()).map_err(|e| format!("create {}: {e}", dir().display()))?;
    let log = File::create(dir().join("brew.log")).map_err(|e| format!("create brew.log: {e}"))?;
    let err = log.try_clone().map_err(|e| format!("brew.log: {e}"))?;
    let mut child = Command::new(brew)
        .args(["upgrade", "--cask", "--greedy", "purr"])
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err)
        .process_group(0)
        .spawn()
        .map_err(|e| format!("brew: {e}"))?;
    let status = child.wait().map_err(|e| format!("brew: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("brew exited with {status}; see brew.log")) }
}

/// Runs `brew upgrade` for purr without blocking the UI; it outlives purr if purr quits.
pub fn spawn_upgrade(proxy: &EventLoopProxy<UserEvent>, brew: PathBuf, _version: String) {
    let proxy = proxy.clone();
    thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::Update(Event::Upgraded(run(&brew))));
    });
}

/// Removes what the old self-updater left behind.
pub fn clean_stale() {
    let _ = fs::remove_dir_all(dir().join("tmp"));
    let _ = fs::remove_dir_all(dir().join("ready"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_prefix_with_cask_and_brew() {
        let root = std::env::temp_dir().join(format!("purr-brew-test-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(a.join("bin")).unwrap();
        fs::write(a.join("bin/brew"), "").unwrap();
        fs::create_dir_all(b.join("bin")).unwrap();
        fs::write(b.join("bin/brew"), "").unwrap();
        fs::create_dir_all(b.join("Caskroom/purr/0.2.0")).unwrap();
        assert_eq!(brew_in(&[&a, &b]), Some(b.join("bin/brew")));
        assert_eq!(brew_in(&[&a]), None);
        assert!(installed(&b.join("bin/brew"), "0.2.0"));
        assert!(!installed(&b.join("bin/brew"), "0.3.0"));
        let _ = fs::remove_dir_all(&root);
    }
}
