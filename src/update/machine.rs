//! The updater's state transitions, free of I/O.

use std::path::Path;

use super::Status;
use super::release::Release;

/// How this copy of purr was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Homebrew's cask: purr can upgrade itself through `brew`.
    Brew,
    /// Anything else: purr can only point at the release page.
    Link,
    /// A package manager or Flatpak owns updates.
    Packaged,
}

/// Picks the install kind: a package-managed install, or a Flatpak, is never updated by purr.
pub fn install_for(exe: &Path, packaged_flag: Option<&str>, flatpak: bool, brew: bool) -> Install {
    if flatpak || packaged_flag.is_some_and(|f| !f.is_empty()) || exe.starts_with("/usr/bin/") {
        Install::Packaged
    } else if brew {
        Install::Brew
    } else {
        Install::Link
    }
}

fn busy(status: &Status) -> bool {
    matches!(status, Status::Updating { .. } | Status::Ready { .. } | Status::Failed { .. })
}

/// A check finished.
pub fn on_checked(status: Status, release: Option<Release>, install: Install) -> Status {
    if busy(&status) {
        return status;
    }
    let Some(Release { version }) = release else { return Status::Current };
    match install {
        Install::Packaged => Status::Packaged { version },
        Install::Brew => Status::Available { version },
        Install::Link => Status::LinkOnly { version },
    }
}

/// `brew upgrade` finished (or failed); `installed` says whether the new version is in the Caskroom.
pub fn on_upgraded(status: Status, result: Result<(), String>, installed: bool) -> Status {
    let Status::Updating { version } = status else { return status };
    match result {
        Ok(()) if installed => Status::Ready { version },
        Ok(()) => {
            eprintln!("purr: brew had no newer purr yet");
            Status::Failed { version }
        }
        Err(e) => {
            eprintln!("purr: update failed: {e}");
            Status::Failed { version }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel() -> Option<Release> {
        Some(Release { version: "0.2.0".into() })
    }

    fn v() -> String {
        "0.2.0".into()
    }

    #[test]
    fn install_cases() {
        let at = |p: &str, flag, brew| install_for(Path::new(p), flag, false, brew);
        assert_eq!(install_for(Path::new("/app/bin/purr"), None, true, true), Install::Packaged);
        assert_eq!(at("/usr/bin/purr", None, true), Install::Packaged);
        assert_eq!(at("/opt/purr", Some("deb"), true), Install::Packaged);
        assert_eq!(at("/opt/purr", Some(""), false), Install::Link);
        assert_eq!(at("/Applications/purr.app/Contents/MacOS/purr", None, true), Install::Brew);
        assert_eq!(at("/home/me/purr", None, false), Install::Link);
    }

    #[test]
    fn checked_by_install() {
        assert_eq!(on_checked(Status::Current, rel(), Install::Brew), Status::Available { version: v() });
        assert_eq!(on_checked(Status::Current, rel(), Install::Link), Status::LinkOnly { version: v() });
        assert_eq!(on_checked(Status::Current, rel(), Install::Packaged), Status::Packaged { version: v() });
    }

    #[test]
    fn checked_nothing_new() {
        assert_eq!(on_checked(Status::Current, None, Install::Brew), Status::Current);
        assert_eq!(on_checked(Status::Available { version: v() }, None, Install::Brew), Status::Current);
    }

    #[test]
    fn check_leaves_busy_statuses() {
        for s in [Status::Updating { version: v() }, Status::Ready { version: v() }, Status::Failed { version: v() }] {
            assert_eq!(on_checked(s.clone(), rel(), Install::Brew), s);
            assert_eq!(on_checked(s.clone(), None, Install::Brew), s);
        }
    }

    #[test]
    fn upgraded_ok_is_ready() {
        assert_eq!(on_upgraded(Status::Updating { version: v() }, Ok(()), true), Status::Ready { version: v() });
    }

    #[test]
    fn upgraded_ok_but_not_installed_fails() {
        assert_eq!(on_upgraded(Status::Updating { version: v() }, Ok(()), false), Status::Failed { version: v() });
    }

    #[test]
    fn upgraded_error_fails() {
        assert_eq!(on_upgraded(Status::Updating { version: v() }, Err("x".into()), true), Status::Failed { version: v() });
    }

    #[test]
    fn stray_upgrade_is_ignored() {
        assert_eq!(on_upgraded(Status::Current, Ok(()), true), Status::Current);
    }
}
