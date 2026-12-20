//! Chunked transfers (`m=1`) and where the bytes come from (direct, or a local file).

use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use super::apc::Apc;
use super::command::Command;
use super::{Fail, MAX_TRANSFER};

/// The one transfer in flight on a pane.
struct Flight {
    cmd: Command,
    data: Vec<u8>,
    failure: Option<Fail>,
}

#[derive(Default)]
pub struct Transfers {
    flight: Option<Flight>,
}

/// A finished transfer: the first chunk's keys and the bytes (or why there are none).
pub type Finished = (Command, Result<Vec<u8>, Fail>);

impl Transfers {
    /// How many more decoded bytes the transfer in flight may take, plus one so overflow shows.
    pub fn budget(&self) -> usize {
        let used = self.flight.as_ref().map_or(0, |f| f.data.len());
        MAX_TRANSFER.saturating_sub(used) + 1
    }

    /// Take one APC. Returns the transfer once its last chunk is in.
    pub fn feed(&mut self, cmd: Command, apc: Apc) -> Option<Finished> {
        let more = cmd.more;
        let flight = self.flight.get_or_insert_with(|| Flight { cmd, data: Vec::new(), failure: None });
        flight.add(apc);
        if more {
            return None;
        }
        let Flight { cmd, data, failure } = self.flight.take()?;
        let result = match failure {
            Some(fail) => Err(fail),
            None => resolve(&cmd, data),
        };
        Some((cmd, result))
    }
}

impl Flight {
    fn add(&mut self, apc: Apc) {
        if self.failure.is_some() {
            return;
        }
        if apc.invalid {
            self.fail(Fail::new("EINVAL", "bad base64"));
        } else if apc.overflow || self.data.len() + apc.payload.len() > MAX_TRANSFER {
            self.fail(Fail::new("EFBIG", "transfer too large"));
        } else {
            self.data.extend_from_slice(&apc.payload);
        }
    }

    /// Keep swallowing chunks, but stop storing them.
    fn fail(&mut self, fail: Fail) {
        self.failure = Some(fail);
        self.data = Vec::new();
    }
}

fn resolve(cmd: &Command, data: Vec<u8>) -> Result<Vec<u8>, Fail> {
    if !cmd.transmits() {
        return Ok(data);
    }
    match cmd.medium {
        b'd' => Ok(data),
        b'f' => read_file(&data),
        _ => Err(Fail::new("EINVAL", "unsupported transmission medium")),
    }
}

/// Read a local regular file named by an absolute path. The path and contents are never echoed back.
fn read_file(path: &[u8]) -> Result<Vec<u8>, Fail> {
    let path = std::str::from_utf8(path).map_err(|_| Fail::new("EINVAL", "bad path"))?;
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(Fail::new("EINVAL", "path must be absolute"));
    }
    // O_NONBLOCK so that opening a FIFO cannot hang the terminal.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Fail::new("ENOENT", "cannot open file"))?;
    let meta = file.metadata().map_err(|_| Fail::new("EIO", "cannot read file"))?;
    if !meta.is_file() {
        return Err(Fail::new("EINVAL", "not a regular file"));
    }
    if meta.len() > MAX_TRANSFER as u64 {
        return Err(Fail::new("EFBIG", "file too large"));
    }
    let mut out = Vec::new();
    file.take(MAX_TRANSFER as u64 + 1).read_to_end(&mut out).map_err(|_| Fail::new("EIO", "cannot read file"))?;
    if out.len() > MAX_TRANSFER {
        return Err(Fail::new("EFBIG", "file too large"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(n: usize) -> Apc {
        Apc { payload: vec![1; n], ..Apc::default() }
    }

    fn more() -> Command {
        Command { more: true, id: 5, ..Command::default() }
    }

    #[test]
    fn chunks_are_joined_and_first_keys_kept() {
        let mut t = Transfers::default();
        assert!(t.feed(more(), chunk(3)).is_none());
        assert!(t.feed(Command { more: true, id: 9, ..Command::default() }, chunk(2)).is_none());
        let (cmd, data) = t.feed(Command::default(), chunk(1)).unwrap();
        assert_eq!(cmd.id, 5);
        assert_eq!(data.unwrap().len(), 6);
        assert!(t.flight.is_none());
    }

    #[test]
    fn refuses_two_hundred_megabytes_without_buffering_them() {
        let mut t = Transfers::default();
        let piece = 4 << 20;
        let mut stored_max = 0;
        for _ in 0..50 {
            assert!(t.feed(more(), chunk(piece)).is_none());
            stored_max = stored_max.max(t.flight.as_ref().unwrap().data.len());
            assert!(t.budget() <= MAX_TRANSFER + 1);
        }
        assert!(stored_max <= MAX_TRANSFER);
        assert_eq!(t.flight.as_ref().unwrap().data.len(), 0);
        let (_, result) = t.feed(Command::default(), chunk(10)).unwrap();
        assert_eq!(result.unwrap_err().code, "EFBIG");
        // The next transfer is unaffected.
        let (_, ok) = t.feed(Command::default(), chunk(10)).unwrap();
        assert_eq!(ok.unwrap().len(), 10);
    }

    #[test]
    fn scanner_overflow_is_too_big() {
        let mut t = Transfers::default();
        let apc = Apc { overflow: true, ..Apc::default() };
        let (_, r) = t.feed(Command::default(), apc).unwrap();
        assert_eq!(r.unwrap_err().code, "EFBIG");
    }

    #[test]
    fn temp_and_shared_memory_are_unsupported() {
        for medium in *b"ts" {
            let cmd = Command { medium, ..Command::default() };
            let (_, r) = Transfers::default().feed(cmd, chunk(1)).unwrap();
            assert_eq!(r.unwrap_err().code, "EINVAL");
        }
    }

    #[test]
    fn files_must_be_absolute_regular_and_small() {
        assert_eq!(read_file(b"relative/x.png").unwrap_err().code, "EINVAL");
        assert_eq!(read_file(b"/").unwrap_err().code, "EINVAL");
        assert_eq!(read_file(b"/nonexistent/purr").unwrap_err().code, "ENOENT");
        let path = std::env::temp_dir().join(format!("purr-kitty-{}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(read_file(path.to_str().unwrap().as_bytes()).unwrap(), b"abc");
        std::fs::remove_file(&path).unwrap();
    }
}
