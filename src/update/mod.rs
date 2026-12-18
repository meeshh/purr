//! Checks for a newer release, downloads it, verifies its signature and swaps it in on restart.

mod fetch;
mod install;
mod machine;
pub mod release;
mod verify;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;
use crate::whats_new::VERSION;

pub const REPO: &str = "meeshh/purr";
/// Hex of the ed25519 public key releases are signed with. Empty means no key: every build is link-only.
pub const PUBLIC_KEY_HEX: &str = "";

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// What the footer says about an update that another tool installs.
fn packaged_text(flatpak: bool) -> &'static str {
    if flatpak { "Update with `flatpak update`" } else { "Update with your package manager" }
}

pub fn asset_name(version: &str) -> String {
    format!("purr-{version}-macos-universal.zip")
}

/// The line under the sidebar's session list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Footer {
    pub text: String,
    pub clickable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Current,
    Available { version: String, zip: String, sig: String },
    Downloading { version: String },
    Ready { version: String },
    LinkOnly { version: String },
    Packaged { version: String },
}

#[derive(Debug)]
pub enum Event {
    Checked(Result<Option<release::Release>, String>),
    Downloaded(Result<String, String>),
}

pub struct Updater {
    status: Status,
    /// The `Available` status a running download came from, to go back to if it fails.
    before_download: Option<Status>,
    enabled: bool,
    next: Option<Instant>,
}

impl Updater {
    pub fn new(enabled: bool) -> Self {
        install::clean_stale();
        let status = match install::staged_version() {
            Some(version) if install::keep_staged(Some(&version), VERSION) => Status::Ready { version },
            _ => Status::Current,
        };
        Self { status, before_download: None, enabled, next: None }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn footer(&self) -> Footer {
        let (text, clickable) = match &self.status {
            Status::Current => (format!("purr {VERSION}"), false),
            Status::Available { version, .. } | Status::LinkOnly { version } => (format!("Update to {version}"), true),
            Status::Downloading { version } => (format!("Downloading {version}…"), false),
            Status::Ready { .. } => ("Restart to update".to_string(), true),
            Status::Packaged { .. } => (packaged_text(crate::flatpak::is_flatpak()).to_string(), false),
        };
        Footer { text, clickable }
    }

    /// When the next check is due; `None` when checking is off.
    pub fn next_check(&self) -> Option<Instant> {
        self.next.filter(|_| self.enabled)
    }

    pub fn start_check(&mut self, proxy: &EventLoopProxy<UserEvent>, now: Instant) {
        if !self.enabled {
            return;
        }
        self.next = Some(now + CHECK_EVERY);
        fetch::spawn_check(proxy);
    }

    /// Applies a worker's result; true if the status changed.
    pub fn on_event(&mut self, event: Event) -> bool {
        let before = self.status.clone();
        let current = std::mem::replace(&mut self.status, Status::Current);
        self.status = match event {
            Event::Checked(Ok(release)) => machine::on_checked(current, release, install::eligibility(), !PUBLIC_KEY_HEX.is_empty()),
            Event::Checked(Err(e)) => {
                eprintln!("purr: update check failed: {e}");
                current
            }
            Event::Downloaded(result) => machine::on_downloaded(current, result, self.before_download.take()),
        };
        self.status != before
    }

    pub fn start_download(&mut self, proxy: &EventLoopProxy<UserEvent>) {
        let Status::Available { version, zip, sig } = self.status.clone() else { return };
        self.before_download = Some(self.status.clone());
        self.status = Status::Downloading { version: version.clone() };
        fetch::spawn_download(proxy, version, zip, sig);
    }

    /// Swaps the staged app in on quit. True if it did.
    pub fn install_on_exit(&self) -> bool {
        matches!(self.status, Status::Ready { .. })
            && install::keep_staged(install::staged_version().as_deref(), VERSION)
            && install::swap()
    }
}

/// Opens the installed purr again once this process is gone.
pub fn relaunch_after_exit() {
    use std::os::unix::process::CommandExt;

    let script = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; /usr/bin/open /Applications/purr.app";
    let _ = Command::new("/bin/sh")
        .args(["-c", script, "sh"])
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(status: Status) -> Updater {
        Updater { status, before_download: None, enabled: true, next: None }
    }

    #[test]
    fn asset_names() {
        assert_eq!(asset_name("0.2.0"), "purr-0.2.0-macos-universal.zip");
    }

    #[test]
    fn footer_texts() {
        let f = with(Status::Current).footer();
        assert_eq!((f.text, f.clickable), (format!("purr {VERSION}"), false));
        let f = with(Status::Downloading { version: "1.0.0".into() }).footer();
        assert_eq!((f.text.as_str(), f.clickable), ("Downloading 1.0.0…", false));
        let f = with(Status::Ready { version: "1.0.0".into() }).footer();
        assert_eq!((f.text.as_str(), f.clickable), ("Restart to update", true));
        let f = with(Status::LinkOnly { version: "1.0.0".into() }).footer();
        assert_eq!((f.text.as_str(), f.clickable), ("Update to 1.0.0", true));
        let f = with(Status::Packaged { version: "1.0.0".into() }).footer();
        assert_eq!((f.text.as_str(), f.clickable), ("Update with your package manager", false));
    }

    #[test]
    fn flatpak_footer_points_to_flatpak_update() {
        assert_eq!(packaged_text(true), "Update with `flatpak update`");
        assert_eq!(packaged_text(false), "Update with your package manager");
    }

    #[test]
    fn disabled_has_no_next_check() {
        let mut u = with(Status::Current);
        u.next = Some(Instant::now());
        u.enabled = false;
        assert_eq!(u.next_check(), None);
    }

    #[test]
    fn failed_check_keeps_status() {
        let mut u = with(Status::Ready { version: "9.0.0".into() });
        assert!(!u.on_event(Event::Checked(Err("offline".into()))));
        assert_eq!(*u.status(), Status::Ready { version: "9.0.0".into() });
    }

    #[test]
    fn failed_download_returns_to_available() {
        let available = Status::Available { version: "9.0.0".into(), zip: "z".into(), sig: "s".into() };
        let mut u = with(Status::Downloading { version: "9.0.0".into() });
        u.before_download = Some(available.clone());
        assert!(u.on_event(Event::Downloaded(Err("x".into()))));
        assert_eq!(*u.status(), available);
    }
}
