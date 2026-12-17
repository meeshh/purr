//! Network work, on plain threads, reported through the event loop.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;

use winit::event_loop::EventLoopProxy;

use super::{Event, REPO, install, release};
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

fn save(url: &str, to: &Path) -> Result<(), String> {
    let status = curl().arg("-o").arg(to).arg("--").arg(url).status().map_err(|e| format!("curl: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("download failed ({status})")) }
}

fn check() -> Result<Option<release::Release>, String> {
    let body = get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))?;
    release::parse(&String::from_utf8_lossy(&body), VERSION)
}

/// Asks GitHub for the latest release without blocking the UI.
pub fn spawn_check(proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::Update(Event::Checked(check())));
    });
}

fn download(version: &str, zip: &str, sig: &str) -> Result<String, String> {
    let tmp = install::tmp_dir();
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("create tmp: {e}"))?;
    let (zip_path, sig_path) = (tmp.join("purr.zip"), tmp.join("purr.zip.sig"));
    let fetched = save(zip, &zip_path).and_then(|()| save(sig, &sig_path));
    match fetched {
        Ok(()) => install::stage(&zip_path, &sig_path, version),
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            Err(e)
        }
    }
}

/// Downloads, verifies and stages a release without blocking the UI.
pub fn spawn_download(proxy: &EventLoopProxy<UserEvent>, version: String, zip: String, sig: String) {
    let proxy = proxy.clone();
    thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::Update(Event::Downloaded(download(&version, &zip, &sig))));
    });
}
