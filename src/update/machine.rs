//! The updater's state transitions, free of I/O.

use std::path::Path;

use super::Status;
use super::release::Release;

/// How this copy of purr was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Release,
    Source,
    Packaged,
}

/// Picks the channel: a package-managed install, or a Flatpak, never updates itself.
pub fn channel_for(exe: &Path, plist_channel: Option<&str>, packaged_flag: Option<&str>, flatpak: bool) -> Channel {
    if flatpak || packaged_flag.is_some_and(|f| !f.is_empty()) || exe.starts_with("/usr/bin/") {
        Channel::Packaged
    } else if plist_channel == Some("release") {
        Channel::Release
    } else {
        Channel::Source
    }
}

/// What this install allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Eligibility {
    pub channel: Channel,
    pub in_applications: bool,
    pub writable: bool,
}

impl Eligibility {
    pub fn can_install(&self, has_sig: bool, has_key: bool) -> bool {
        self.channel == Channel::Release && self.in_applications && self.writable && has_sig && has_key
    }
}

fn busy(status: &Status) -> bool {
    matches!(status, Status::Downloading { .. } | Status::Ready { .. })
}

/// A check finished.
pub fn on_checked(status: Status, release: Option<Release>, eligible: Eligibility, has_key: bool) -> Status {
    if busy(&status) {
        return status;
    }
    let Some(release) = release else { return Status::Current };
    let version = release.version;
    if eligible.channel == Channel::Packaged {
        return Status::Packaged { version };
    }
    match (release.zip, release.sig) {
        (Some(zip), Some(sig)) if eligible.can_install(true, has_key) => Status::Available { version, zip, sig },
        _ => Status::LinkOnly { version },
    }
}

/// A download finished (or failed).
pub fn on_downloaded(status: Status, result: Result<String, String>, available: Option<Status>) -> Status {
    match (status, result) {
        (Status::Downloading { .. }, Ok(version)) => Status::Ready { version },
        (Status::Downloading { .. }, Err(e)) => {
            eprintln!("purr: update download failed: {e}");
            available.unwrap_or(Status::Current)
        }
        (other, _) => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YES: Eligibility = Eligibility { channel: Channel::Release, in_applications: true, writable: true };

    fn rel(zip: bool, sig: bool) -> Option<Release> {
        Some(Release { version: "0.2.0".into(), zip: zip.then(|| "z".to_string()), sig: sig.then(|| "s".to_string()) })
    }

    fn available() -> Status {
        Status::Available { version: "0.2.0".into(), zip: "z".into(), sig: "s".into() }
    }

    #[test]
    fn eligibility_cases() {
        assert!(YES.can_install(true, true));
        assert!(!YES.can_install(false, true));
        assert!(!YES.can_install(true, false));
        assert!(!Eligibility { channel: Channel::Source, ..YES }.can_install(true, true));
        assert!(!Eligibility { channel: Channel::Packaged, ..YES }.can_install(true, true));
        assert!(!Eligibility { in_applications: false, ..YES }.can_install(true, true));
        assert!(!Eligibility { writable: false, ..YES }.can_install(true, true));
    }

    #[test]
    fn checked_available() {
        assert_eq!(on_checked(Status::Current, rel(true, true), YES, true), available());
    }

    #[test]
    fn checked_link_only() {
        let link = Status::LinkOnly { version: "0.2.0".into() };
        assert_eq!(on_checked(Status::Current, rel(true, false), YES, true), link);
        assert_eq!(on_checked(Status::Current, rel(false, true), YES, true), link);
        assert_eq!(on_checked(Status::Current, rel(true, true), YES, false), link);
        let source = Eligibility { channel: Channel::Source, ..YES };
        assert_eq!(on_checked(Status::Current, rel(true, true), source, true), link);
    }

    #[test]
    fn checked_packaged() {
        let packaged = Eligibility { channel: Channel::Packaged, ..YES };
        let want = Status::Packaged { version: "0.2.0".into() };
        assert_eq!(on_checked(Status::Current, rel(true, true), packaged, true), want);
        assert_eq!(on_checked(Status::Current, None, packaged, true), Status::Current);
    }

    #[test]
    fn channel_cases() {
        let at = |p: &str, plist, flag| channel_for(Path::new(p), plist, flag, false);
        assert_eq!(channel_for(Path::new("/app/bin/purr"), None, None, true), Channel::Packaged);
        assert_eq!(at("/usr/bin/purr", None, None), Channel::Packaged);
        assert_eq!(at("/opt/purr", Some("release"), Some("deb")), Channel::Packaged);
        assert_eq!(at("/opt/purr", None, Some("")), Channel::Source);
        assert_eq!(at("/Applications/purr.app/Contents/MacOS/purr", Some("release"), None), Channel::Release);
        assert_eq!(at("/home/me/purr", None, None), Channel::Source);
    }

    #[test]
    fn checked_nothing_new() {
        assert_eq!(on_checked(Status::Current, None, YES, true), Status::Current);
        assert_eq!(on_checked(available(), None, YES, true), Status::Current);
    }

    #[test]
    fn check_leaves_downloading_and_ready() {
        let d = Status::Downloading { version: "0.2.0".into() };
        let r = Status::Ready { version: "0.2.0".into() };
        assert_eq!(on_checked(d.clone(), rel(true, true), YES, true), d);
        assert_eq!(on_checked(r.clone(), None, YES, true), r);
    }

    #[test]
    fn downloaded_ok_is_ready() {
        let d = Status::Downloading { version: "0.2.0".into() };
        assert_eq!(on_downloaded(d, Ok("0.2.0".into()), None), Status::Ready { version: "0.2.0".into() });
    }

    #[test]
    fn downloaded_error_goes_back() {
        let d = Status::Downloading { version: "0.2.0".into() };
        assert_eq!(on_downloaded(d, Err("x".into()), Some(available())), available());
    }

    #[test]
    fn stray_download_is_ignored() {
        assert_eq!(on_downloaded(Status::Current, Ok("0.2.0".into()), None), Status::Current);
    }
}
