//! Stages a downloaded release and swaps it into /Applications.

use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::machine::{Channel, Eligibility, channel_for};
use super::{PUBLIC_KEY_HEX, verify};
use crate::whats_new::{self, VERSION};

const APP: &str = "/Applications/purr.app";
const OLD: &str = "/Applications/.purr-old.app";
const PLISTBUDDY: &str = "/usr/libexec/PlistBuddy";

/// purr's state directory + `/update` (`Application Support/purr/update` on macOS).
pub fn dir() -> PathBuf {
    crate::dirs::state_dir().unwrap_or_default().join("update")
}

pub fn tmp_dir() -> PathBuf {
    dir().join("tmp")
}

fn ready_app() -> PathBuf {
    dir().join("ready/purr.app")
}

fn plist_value(plist: &Path, key: &str) -> Option<String> {
    let out = Command::new(PLISTBUDDY).arg("-c").arg(format!("Print :{key}")).arg(plist).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The version of the app staged in `ready/`, if any.
pub fn staged_version() -> Option<String> {
    plist_value(&ready_app().join("Contents/Info.plist"), "CFBundleShortVersionString")
}

fn newer(version: &str, current: &str) -> bool {
    matches!((whats_new::parse(version), whats_new::parse(current)), (Some(v), Some(c)) if v > c)
}

/// Whether a staged version is still worth keeping.
pub fn keep_staged(staged: Option<&str>, current: &str) -> bool {
    staged.is_some_and(|s| newer(s, current))
}

/// Drops leftovers of an interrupted download, and a staged app that is no longer newer.
pub fn clean_stale() {
    let _ = fs::remove_dir_all(tmp_dir());
    if !keep_staged(staged_version().as_deref(), VERSION) {
        let _ = fs::remove_dir_all(dir().join("ready"));
    }
}

fn unpack(zip: &Path, out: &Path) -> Result<(), String> {
    let status = Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(zip).arg(out).status();
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err("could not unpack the update".into()),
    }
}

fn stage_inner(zip: &Path, sig: &Path, expected: &str) -> Result<(), String> {
    let data = fs::read(zip).map_err(|e| format!("read zip: {e}"))?;
    let sig = fs::read_to_string(sig).map_err(|e| format!("read signature: {e}"))?;
    verify::verify(&data, &sig, PUBLIC_KEY_HEX)?;
    let unpacked = tmp_dir().join("unpacked");
    unpack(zip, &unpacked)?;
    let app = unpacked.join("purr.app");
    let found = plist_value(&app.join("Contents/Info.plist"), "CFBundleShortVersionString").ok_or("the update has no version")?;
    if found != expected || !newer(&found, VERSION) {
        return Err(format!("the update is version {found}, expected {expected}"));
    }
    let ready = dir().join("ready");
    let _ = fs::remove_dir_all(&ready);
    fs::create_dir_all(&ready).map_err(|e| format!("create ready: {e}"))?;
    fs::rename(&app, ready.join("purr.app")).map_err(|e| format!("stage: {e}"))
}

/// Verifies and unpacks the downloaded zip into `ready/`; returns its version.
pub fn stage(zip: &Path, sig: &Path, expected: &str) -> Result<String, String> {
    let result = stage_inner(zip, sig, expected);
    let _ = fs::remove_dir_all(tmp_dir());
    result.map(|()| expected.to_string())
}

fn access_w(path: &str) -> bool {
    let Ok(c) = CString::new(path) else { return false };
    // SAFETY: `c` is a valid NUL-terminated string that outlives the call.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// What the running copy of purr allows.
pub fn eligibility() -> Eligibility {
    let Ok(exe) = std::env::current_exe() else {
        return Eligibility { channel: Channel::Source, in_applications: false, writable: false };
    };
    let in_applications = exe.starts_with(format!("{APP}/"));
    let plist = exe.parent().and_then(Path::parent).map(|contents| contents.join("Info.plist"));
    let plist_channel = plist.and_then(|p| plist_value(&p, "PurrChannel"));
    let channel = channel_for(&exe, plist_channel.as_deref(), option_env!("PURR_PACKAGED"), crate::flatpak::is_flatpak());
    let writable = in_applications && access_w("/Applications") && access_w(APP);
    Eligibility { channel, in_applications, writable }
}

/// Replaces the installed app with the staged one. Puts the old one back on failure.
pub fn swap() -> bool {
    let _ = fs::remove_dir_all(OLD);
    if fs::rename(APP, OLD).is_err() {
        return false;
    }
    if fs::rename(ready_app(), APP).is_err() {
        let _ = fs::rename(OLD, APP);
        return false;
    }
    let _ = fs::remove_dir_all(OLD);
    let _ = fs::remove_dir_all(dir());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_newer() {
        assert!(keep_staged(Some("0.2.0"), "0.1.9"));
        assert!(keep_staged(Some("0.1.10"), "0.1.9"));
        assert!(!keep_staged(Some("0.1.9"), "0.1.9"));
        assert!(!keep_staged(Some("0.1.8"), "0.1.9"));
        assert!(!keep_staged(Some("junk"), "0.1.9"));
        assert!(!keep_staged(None, "0.1.9"));
    }
}
