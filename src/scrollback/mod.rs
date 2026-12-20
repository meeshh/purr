//! Saved scrollback: on quit (agent mode) each shell pane's history is written under `scrollback/` in the state
//! directory, and replayed dimmed above a divider on the next launch. Files hold text that was on screen, so they
//! can contain secrets: they are `0600` in a `0700` folder, consumed on restore and pruned when unreferenced.

mod dump;
mod replay;

use std::collections::HashSet;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub use dump::dump;

/// Most lines saved per pane.
pub const MAX_LINES: usize = 5_000;

/// Largest file `take` reads.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `<state dir>/scrollback`.
pub fn dir() -> Option<PathBuf> {
    crate::dirs::state_dir().map(|d| d.join("scrollback"))
}

/// A key is `<workspace>-<tab>-<pane>`: three non-empty digit groups. Anything else never touches the disk.
pub fn valid_key(key: &str) -> bool {
    let mut groups = 0;
    for group in key.split('-') {
        if group.is_empty() || !group.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        groups += 1;
    }
    groups == 3
}

fn file_for(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.txt"))
}

/// Saves `text` under `key`.
pub fn write(key: &str, text: &str) -> io::Result<()> {
    let dir = dir().ok_or_else(|| io::Error::other("no state directory"))?;
    write_in(&dir, key, text)
}

pub fn write_in(dir: &Path, key: &str, text: &str) -> io::Result<()> {
    if !valid_key(key) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid scrollback key"));
    }
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let target = file_for(dir, key);
    let tmp = dir.join(format!("{key}.txt.{}.tmp", std::process::id()));
    let result = write_tmp(&tmp, text).and_then(|()| fs::rename(&tmp, &target));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_tmp(tmp: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Reads the file for `key`, deletes it and returns the bytes to feed a new terminal.
pub fn take(key: &str) -> Option<Vec<u8>> {
    take_in(&dir()?, key)
}

pub fn take_in(dir: &Path, key: &str) -> Option<Vec<u8>> {
    if !valid_key(key) {
        return None;
    }
    let path = file_for(dir, key);
    let read = read_file(&path);
    let _ = fs::remove_file(&path);
    let (text, saved_at) = read.ok()?;
    if text.trim().is_empty() {
        return None;
    }
    Some(replay::replay(&text, saved_at))
}

fn read_file(path: &Path) -> io::Result<(String, std::time::SystemTime)> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    let saved_at = file.metadata()?.modified()?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES).read_to_end(&mut bytes)?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), saved_at))
}

/// Deletes every saved file whose key isn't in `keep`, and any leftover temporary file.
pub fn prune(keep: &HashSet<String>) {
    if let Some(dir) = dir() {
        prune_in(&dir, keep);
    }
}

pub fn prune_in(dir: &Path, keep: &HashSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let stale = match name.strip_suffix(".txt") {
            Some(stem) => !keep.contains(stem),
            None => name.ends_with(".tmp"),
        };
        if stale {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Deletes the files for these keys.
pub fn forget(keys: impl IntoIterator<Item = String>) {
    if let Some(dir) = dir() {
        forget_in(&dir, keys);
    }
}

pub fn forget_in(dir: &Path, keys: impl IntoIterator<Item = String>) {
    for key in keys.into_iter().filter(|k| valid_key(k)) {
        let _ = fs::remove_file(file_for(dir, &key));
    }
}

/// Deletes every saved file.
pub fn forget_all() {
    if let Some(dir) = dir() {
        forget_all_in(&dir);
    }
}

pub fn forget_all_in(dir: &Path) {
    prune_in(dir, &HashSet::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("purr-scrollback-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn round_trip_is_private_and_consumed() {
        let dir = temp("round");
        write_in(&dir, "1-0-2", "hello\r\n").unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("1-0-2.txt")), 0o600);
        let bytes = take_in(&dir, "1-0-2").unwrap();
        assert!(String::from_utf8(bytes).unwrap().contains("hello"));
        assert!(!dir.join("1-0-2.txt").exists());
        assert!(take_in(&dir, "1-0-2").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_keys_are_rejected() {
        let dir = temp("invalid");
        assert!(write_in(&dir, "../x", "no").is_err());
        assert!(take_in(&dir, "../x").is_none());
        for key in ["", "1-2", "1-2-3-4", "1--3", "a-b-c", "1-2-3/"] {
            assert!(!valid_key(key), "{key}");
        }
        assert!(valid_key("1-2-3"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_keeps_only_listed_keys() {
        let dir = temp("prune");
        write_in(&dir, "1-0-0", "a").unwrap();
        write_in(&dir, "1-0-1", "b").unwrap();
        fs::write(dir.join("1-0-2.txt.99.tmp"), "stray").unwrap();
        prune_in(&dir, &HashSet::from(["1-0-1".to_string()]));
        assert!(!dir.join("1-0-0.txt").exists());
        assert!(dir.join("1-0-1.txt").exists());
        assert!(!dir.join("1-0-2.txt.99.tmp").exists());
        forget_in(&dir, ["1-0-1".to_string()]);
        assert!(!dir.join("1-0-1.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
