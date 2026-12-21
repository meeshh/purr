//! Network work, on plain threads, reported through the event loop.

use std::process::Command;
use std::thread;

use winit::event_loop::EventLoopProxy;

use super::{Event, REPO, release};
use crate::pane::UserEvent;
use crate::whats_new::VERSION;

fn curl() -> Command {
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args(["-fsSL", "--proto", "=https", "--max-time", "60", "-A"]).arg(format!("purr/{VERSION}"));
    cmd
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let out = curl().args(["-H", "Accept: application/vnd.github+json", "--"]).arg(url).output().map_err(|e| format!("curl: {e}"))?;
    if out.status.success() { Ok(out.stdout) } else { Err(format!("curl failed ({})", out.status)) }
}

fn check() -> Result<Option<release::Release>, String> {
    let body = get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))?;
    release::parse(&String::from_utf8_lossy(&body), VERSION, &release::build_suffix())
}

/// Asks GitHub for the latest release without blocking the UI.
pub fn spawn_check(proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::Update(Event::Checked(check())));
    });
}
