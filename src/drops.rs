//! Files dropped on a pane: what path to type for each.

use std::path::{Path, PathBuf};

/// The biggest screenshot copied out of its temporary folder.
const MAX_COPY: u64 = 64 * 1024 * 1024;

/// Whether `path` is a screenshot dragged straight from macOS's floating thumbnail. Those live in a
/// `TemporaryItems/NSIRD_screencaptureui_…` folder that macOS empties soon after the drop, before an agent
/// gets to read the file.
fn is_screenshot_thumbnail(path: &Path) -> bool {
    let mut parts = path.components().map(|c| c.as_os_str().to_string_lossy());
    parts.any(|p| p.starts_with("NSIRD_screencaptureui")) && path.components().any(|c| c.as_os_str() == "TemporaryItems")
}

/// The path to type for a dropped file: the file itself, or for a screenshot thumbnail a copy in `keep_dir`
/// (purr's own folder under `$TMPDIR`) that outlives the drop. Anything odd keeps the original path.
pub fn path_to_type(path: &Path, keep_dir: &Path) -> PathBuf {
    if !is_screenshot_thumbnail(path) {
        return path.to_path_buf();
    }
    copy_out(path, keep_dir).unwrap_or_else(|| path.to_path_buf())
}

fn copy_out(path: &Path, keep_dir: &Path) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_COPY {
        return None;
    }
    std::fs::create_dir_all(keep_dir).ok()?;
    let target = keep_dir.join(path.file_name()?);
    std::fs::copy(path, &target).ok()?;
    Some(target)
}

/// Where screenshot copies go: `$TMPDIR/purr-drops`, private to the user on macOS.
pub fn keep_dir() -> PathBuf {
    std::env::var_os("TMPDIR").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from).join("purr-drops")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_files_keep_their_path() {
        let p = Path::new("/Users/me/Desktop/notes.md");
        assert_eq!(path_to_type(p, Path::new("/nonexistent")), p);
        assert!(!is_screenshot_thumbnail(Path::new("/tmp/TemporaryItems/other/x.png")));
    }

    #[test]
    fn screenshot_thumbnails_are_copied_out() {
        let root = std::env::temp_dir().join(format!("purr-drops-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let shot_dir = root.join("T/TemporaryItems/NSIRD_screencaptureui_abc123");
        std::fs::create_dir_all(&shot_dir).unwrap();
        let shot = shot_dir.join("Screenshot 2026-12-16 at 10.00.00.png");
        std::fs::write(&shot, b"png").unwrap();
        let keep = root.join("keep");
        let typed = path_to_type(&shot, &keep);
        assert_eq!(typed, keep.join("Screenshot 2026-12-16 at 10.00.00.png"));
        assert_eq!(std::fs::read(&typed).unwrap(), b"png");
        // A thumbnail that's already gone keeps its path rather than failing the drop.
        let gone = shot_dir.join("gone.png");
        assert_eq!(path_to_type(&gone, &keep), gone);
        let _ = std::fs::remove_dir_all(&root);
    }
}
