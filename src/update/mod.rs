//! Checks for a newer release and, on a Homebrew install, upgrades purr with `brew` and restarts it.

mod brew;
mod fetch;
mod machine;
pub mod release;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;
use crate::whats_new::VERSION;
use machine::{Install, install_for};

pub const REPO: &str = "meeshh/purr";

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// What the badge says about an update that another tool installs.
fn packaged_text(flatpak: bool) -> &'static str {
    if flatpak { "Update with `flatpak update`" } else { "Update with your package manager" }
}

/// The watermark's label: the version, or what an update needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub clickable: bool,
    /// False only when purr is up to date.
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Current,
    Available { version: String },
    Updating { version: String },
    Ready { version: String },
    Failed { version: String },
    LinkOnly { version: String },
    Packaged { version: String },
}

#[derive(Debug)]
pub enum Event {
    Checked(Result<Option<release::Release>, String>),
    Upgraded(Result<(), String>),
}

pub struct Updater {
    status: Status,
    enabled: bool,
    next: Option<Instant>,
    /// The `brew` that installed purr, when Homebrew did.
    brew: Option<PathBuf>,
}

impl Updater {
    pub fn new(enabled: bool) -> Self {
        brew::clean_stale();
        Self { status: Status::Current, enabled, next: None, brew: brew::brew_install() }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn badge(&self) -> Badge {
        let (text, clickable, pending) = match &self.status {
            Status::Current => (VERSION.to_string(), false, false),
            Status::Available { version } | Status::LinkOnly { version } => (format!("Update to {version}"), true, true),
            Status::Updating { .. } => ("Updating…".to_string(), false, true),
            Status::Ready { .. } => ("Restart".to_string(), true, true),
            Status::Failed { .. } => ("Update failed".to_string(), true, true),
            Status::Packaged { .. } => (packaged_text(crate::flatpak::is_flatpak()).to_string(), false, true),
        };
        Badge { text, clickable, pending }
    }

    /// The palette's entry for the update, when there is something to do.
    pub fn command_text(&self) -> Option<String> {
        match &self.status {
            Status::Available { version } | Status::LinkOnly { version } => Some(format!("Update purr to {version}")),
            Status::Ready { .. } => Some("Restart to update purr".to_string()),
            Status::Failed { .. } => Some("Retry the purr update".to_string()),
            _ => None,
        }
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
            Event::Checked(Ok(release)) => {
                let exe = std::env::current_exe().ok();
                let install = match exe {
                    Some(exe) => install_for(&exe, option_env!("PURR_PACKAGED"), crate::flatpak::is_flatpak(), self.brew.is_some()),
                    None => Install::Link,
                };
                machine::on_checked(current, release, install)
            }
            Event::Checked(Err(e)) => {
                eprintln!("purr: update check failed: {e}");
                current
            }
            Event::Upgraded(result) => {
                let installed = match (&current, &self.brew) {
                    (Status::Updating { version }, Some(b)) => brew::installed(b, version),
                    _ => false,
                };
                machine::on_upgraded(current, result, installed)
            }
        };
        self.status != before
    }

    /// Starts `brew upgrade`, from `Available` or `Failed` on a Homebrew install.
    pub fn start_upgrade(&mut self, proxy: &EventLoopProxy<UserEvent>) {
        let (Status::Available { version } | Status::Failed { version }) = self.status.clone() else { return };
        let Some(brew) = self.brew.clone() else { return };
        self.status = Status::Updating { version: version.clone() };
        brew::spawn_upgrade(proxy, brew, version);
    }
}

/// Opens the upgraded purr again once this process is gone.
pub fn relaunch_after_exit() {
    use std::os::unix::process::CommandExt;

    let script = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; /usr/bin/open -n /Applications/purr.app";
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
        Updater { status, enabled: true, next: None, brew: None }
    }

    fn v() -> String {
        "1.0.0".into()
    }

    #[test]
    fn badge_texts() {
        let b = with(Status::Current).badge();
        assert_eq!((b.text, b.clickable, b.pending), (VERSION.to_string(), false, false));
        let cases = [
            (Status::Available { version: v() }, "Update to 1.0.0", true),
            (Status::LinkOnly { version: v() }, "Update to 1.0.0", true),
            (Status::Updating { version: v() }, "Updating…", false),
            (Status::Ready { version: v() }, "Restart", true),
            (Status::Failed { version: v() }, "Update failed", true),
            (Status::Packaged { version: v() }, "Update with your package manager", false),
        ];
        for (status, text, clickable) in cases {
            let b = with(status).badge();
            assert_eq!((b.text.as_str(), b.clickable, b.pending), (text, clickable, true));
        }
    }

    #[test]
    fn command_texts() {
        let text = |s| with(s).command_text();
        assert_eq!(text(Status::Available { version: v() }).as_deref(), Some("Update purr to 1.0.0"));
        assert_eq!(text(Status::LinkOnly { version: v() }).as_deref(), Some("Update purr to 1.0.0"));
        assert_eq!(text(Status::Ready { version: v() }).as_deref(), Some("Restart to update purr"));
        assert_eq!(text(Status::Failed { version: v() }).as_deref(), Some("Retry the purr update"));
        assert_eq!(text(Status::Current), None);
        assert_eq!(text(Status::Updating { version: v() }), None);
        assert_eq!(text(Status::Packaged { version: v() }), None);
    }

    #[test]
    fn flatpak_badge_points_to_flatpak_update() {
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
}
