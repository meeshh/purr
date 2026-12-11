//! Writing files the user (or another program) cares about without ever leaving them half written.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Replaces `path` with `text` atomically: the new contents go to a temporary
/// file next to it, which is then renamed over it, so a crash leaves either the
/// old file or the new one. A symlink is followed and its target replaced, so
/// dotfiles linked from a repository stay linked. The file keeps its mode, and
/// a new one gets `default_mode`.
pub fn write_atomic(path: &Path, text: &str, default_mode: u32) -> io::Result<()> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mode = fs::metadata(&path).map_or(default_mode, |m| m.permissions().mode() & 0o7777);
    let tmp = sibling(&path, &format!(".{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// `path` with `suffix` appended to its file name.
pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_contents_keeps_mode_and_follows_links() {
        let dir = std::env::temp_dir().join(format!("purr-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let real = dir.join("dotfiles/settings.json");
        write_atomic(&real, "one", 0o600).unwrap();
        assert_eq!(fs::read_to_string(&real).unwrap(), "one");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);

        let link = dir.join("settings.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "two", 0o644).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "two");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(dir.join("dotfiles")).unwrap().count(), 1, "no temporary file left behind");
        let _ = fs::remove_dir_all(&dir);
    }
}
