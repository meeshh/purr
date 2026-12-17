//! The updater's state transitions, free of I/O.

use super::Status;
use super::release::Release;

/// What this install allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Eligibility {
    pub channel_release: bool,
    pub in_applications: bool,
    pub writable: bool,
}

impl Eligibility {
    pub fn can_install(&self, has_sig: bool, has_key: bool) -> bool {
        self.channel_release && self.in_applications && self.writable && has_sig && has_key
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

    const YES: Eligibility = Eligibility { channel_release: true, in_applications: true, writable: true };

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
        assert!(!Eligibility { channel_release: false, ..YES }.can_install(true, true));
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
        let source = Eligibility { channel_release: false, ..YES };
        assert_eq!(on_checked(Status::Current, rel(true, true), source, true), link);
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
