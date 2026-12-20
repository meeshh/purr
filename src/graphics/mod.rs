//! Inline images with the kitty graphics protocol. The tap steps every byte of the shell's output through
//! `GraphicsTap`, which stores images in a pane's `Images` and asks the caller to place them at the cursor.
//! Nothing here knows about the terminal grid or the GPU; terminal output is untrusted input.

mod apc;
mod command;
mod decode;
mod store;
mod transfer;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};

use apc::ApcScanner;
use command::Command;
use transfer::Transfers;

pub use store::{Images, SharedImages, Shown, Timeline};

/// The most bytes one transfer may carry, decoded.
pub const MAX_TRANSFER: usize = 64 << 20;
/// The longest side of an image, in pixels.
pub const MAX_SIDE: u32 = 8192;
/// The most RGBA bytes one image may take once decoded.
pub const MAX_IMAGE_BYTES: usize = 128 << 20;
/// The most RGBA bytes a pane keeps; the oldest images go first.
pub const PANE_QUOTA: usize = 256 << 20;
pub const MAX_IMAGES: usize = 1000;
pub const MAX_PLACEMENTS: usize = 4096;

static SERIAL: AtomicU64 = AtomicU64::new(1);

/// A decoded image: premultiplied RGBA8. `serial` is unique per process.
#[derive(Debug)]
pub struct ImageData {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl ImageData {
    fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self { serial: SERIAL.fetch_add(1, Ordering::Relaxed), width, height, rgba: rgba.into() }
    }
}

/// A protocol error: the code (`ENOENT`) and a short message. Never carries user data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fail {
    pub code: &'static str,
    pub msg: &'static str,
}

impl Fail {
    pub const fn new(code: &'static str, msg: &'static str) -> Self {
        Self { code, msg }
    }
}

/// A command the tap must carry out.
pub enum Outcome {
    /// Bytes to write to the shell.
    Reply(String),
    /// An image to put at the cursor; hand it to `GraphicsTap::place` once the cursor is known.
    Place(PlaceRequest),
}

/// Opaque: a placing command, and the image it stored if it transmitted one.
pub struct PlaceRequest {
    cmd: Command,
    image: Option<u64>,
}

/// Where the cursor is: an absolute line on the main screen, a screen line on the alt screen.
#[derive(Clone, Copy, Debug)]
pub struct Cursor {
    pub line: i64,
    pub col: usize,
    pub alt: bool,
}

pub struct Placed {
    pub reply: Option<String>,
    /// Cursor-movement bytes to feed the terminal so the text goes below and beside the image.
    pub moved: Option<Vec<u8>>,
}

pub struct GraphicsTap {
    scanner: ApcScanner,
    transfers: Transfers,
    images: SharedImages,
}

impl GraphicsTap {
    pub fn new(images: SharedImages) -> Self {
        Self { scanner: ApcScanner::new(), transfers: Transfers::default(), images }
    }

    fn store(&self) -> MutexGuard<'_, Images> {
        self.images.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Advance by one byte of shell output.
    pub fn step(&mut self, b: u8) -> Option<Outcome> {
        let apc = self.scanner.step(b, self.transfers.budget())?;
        let cmd = Command::parse(&apc.keys);
        let (cmd, data) = self.transfers.feed(cmd, apc)?;
        self.dispatch(cmd, data)
    }

    fn dispatch(&mut self, cmd: Command, data: Result<Vec<u8>, Fail>) -> Option<Outcome> {
        match cmd.action {
            b'd' => {
                self.store().delete(&cmd);
                None
            }
            b'p' => Some(Outcome::Place(PlaceRequest { cmd, image: None })),
            b't' | b'T' | b'q' => self.transmit(cmd, data),
            _ => reply(&cmd, 0, &Err(Fail::new("EINVAL", "unknown action"))).map(Outcome::Reply),
        }
    }

    fn transmit(&mut self, cmd: Command, data: Result<Vec<u8>, Fail>) -> Option<Outcome> {
        let pixels = match data.and_then(|d| decode::decode(&cmd, d)) {
            Ok(px) => px,
            Err(fail) => return reply(&cmd, 0, &Err(fail)).map(Outcome::Reply),
        };
        if cmd.action == b'q' {
            return reply(&cmd, 0, &Ok(())).map(Outcome::Reply);
        }
        let id = self.store().insert(&cmd, pixels);
        if cmd.action == b'T' {
            return Some(Outcome::Place(PlaceRequest { cmd, image: Some(id) }));
        }
        reply(&cmd, id, &Ok(())).map(Outcome::Reply)
    }

    /// Put the image at the cursor. Lock order: the caller holds the term and marks, then this takes images.
    pub fn place(&mut self, req: PlaceRequest, at: Cursor) -> Placed {
        let PlaceRequest { cmd, image } = req;
        let mut store = self.store();
        let assigned = store.lookup(&cmd, image).unwrap_or(0);
        let result = store.place(&cmd, image, at);
        drop(store);
        let moved = match result {
            Ok((rows, cols)) if !cmd.stay => Some(movement(rows, cols)),
            _ => None,
        };
        Placed { reply: reply(&cmd, assigned, &result.map(|_| ())), moved }
    }
}

/// `rows - 1` line feeds, then `cols` cells to the right: the cursor ends past the image's last cell.
fn movement(rows: u32, cols: u32) -> Vec<u8> {
    let mut out = vec![b'\n'; rows.saturating_sub(1) as usize];
    out.extend_from_slice(format!("\x1b[{cols}C").as_bytes());
    out
}

/// The answer for the shell, if it asked for one (`i` or `I` given) and `q` allows it.
fn reply(cmd: &Command, assigned: u64, result: &Result<(), Fail>) -> Option<String> {
    if (cmd.id == 0 && cmd.number == 0) || matches!((result, cmd.quiet), (Ok(()), 1 | 2) | (Err(_), 2)) {
        return None;
    }
    let id = if cmd.id == 0 { assigned as u32 } else { cmd.id };
    let mut out = format!("\x1b_Gi={id}");
    if cmd.number != 0 {
        out.push_str(&format!(",I={}", cmd.number));
    }
    if cmd.placement != 0 {
        out.push_str(&format!(",p={}", cmd.placement));
    }
    match result {
        Ok(()) => out.push_str(";OK"),
        Err(f) => out.push_str(&format!(";{}:{}", f.code, f.msg)),
    }
    out.push_str("\x1b\\");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap() -> GraphicsTap {
        GraphicsTap::new(Images::shared())
    }

    fn feed(t: &mut GraphicsTap, bytes: &[u8]) -> Vec<Outcome> {
        bytes.iter().filter_map(|&b| t.step(b)).collect()
    }

    fn cursor() -> Cursor {
        Cursor { line: 3, col: 1, alt: false }
    }

    fn reply_text(o: Outcome) -> String {
        match o {
            Outcome::Reply(s) => s,
            Outcome::Place(_) => panic!("expected a reply"),
        }
    }

    #[test]
    fn transmit_and_place_in_one_command() {
        let mut t = tap();
        let mut out = feed(&mut t, b"hi\x1b_Ga=T,f=24,s=1,v=1,i=3;AQID\x1b\\there");
        let Some(Outcome::Place(req)) = out.pop() else { panic!("no placement") };
        let placed = t.place(req, cursor());
        assert_eq!(placed.reply.as_deref(), Some("\x1b_Gi=3;OK\x1b\\"));
        assert_eq!(placed.moved.as_deref(), Some(&b"\x1b[1C"[..]));
        assert_eq!(t.store().placements(false)[0].line, 3);
    }

    #[test]
    fn movement_covers_the_image() {
        assert_eq!(movement(3, 5), b"\n\n\x1b[5C");
    }

    #[test]
    fn stay_keeps_the_cursor() {
        let mut t = tap();
        let mut out = feed(&mut t, b"\x1b_Ga=T,f=24,s=1,v=1,C=1;AQID\x1b\\");
        let Some(Outcome::Place(req)) = out.pop() else { panic!("no placement") };
        let placed = t.place(req, cursor());
        assert!(placed.reply.is_none() && placed.moved.is_none());
    }

    #[test]
    fn chunks_reassemble_across_apcs() {
        let mut t = tap();
        assert!(feed(&mut t, b"\x1b_Ga=t,f=24,s=2,v=1,i=8,m=1;AQID\x1b\\").is_empty());
        let out = feed(&mut t, b"\x1b_Gm=0;BAUG\x1b\\");
        assert_eq!(reply_text(out.into_iter().next().unwrap()), "\x1b_Gi=8;OK\x1b\\");
        assert!(t.store().lookup(&Command { id: 8, ..Command::default() }, None).is_some());
    }

    #[test]
    fn query_replies_and_quiet() {
        let mut t = tap();
        let out = feed(&mut t, b"\x1b_Ga=q,f=24,s=1,v=1,i=5;AQID\x1b\\");
        assert_eq!(reply_text(out.into_iter().next().unwrap()), "\x1b_Gi=5;OK\x1b\\");
        assert!(feed(&mut t, b"\x1b_Ga=q,f=24,s=1,v=1,i=5,q=1;AQID\x1b\\").is_empty());
        let bad = feed(&mut t, b"\x1b_Ga=q,f=24,s=1,v=2,i=5,I=4,q=1;AQID\x1b\\");
        assert_eq!(reply_text(bad.into_iter().next().unwrap()), "\x1b_Gi=5,I=4;EINVAL:not enough image data\x1b\\");
        assert!(feed(&mut t, b"\x1b_Ga=q,f=24,s=1,v=2,i=5,q=2;AQID\x1b\\").is_empty());
        assert!(feed(&mut t, b"\x1b_Ga=q,f=24,s=1,v=2;AQID\x1b\\").is_empty());
    }

    #[test]
    fn placing_an_unknown_image_is_enoent() {
        let mut t = tap();
        let mut out = feed(&mut t, b"\x1b_Ga=p,i=77,p=2\x1b\\");
        let Some(Outcome::Place(req)) = out.pop() else { panic!("no placement") };
        let placed = t.place(req, cursor());
        assert_eq!(placed.reply.as_deref(), Some("\x1b_Gi=77,p=2;ENOENT:image not found\x1b\\"));
        assert!(placed.moved.is_none());
    }

    #[test]
    fn file_medium_errors_do_not_echo_the_path() {
        let mut t = tap();
        // base64 of "/nonexistent/secret"
        let out = feed(&mut t, b"\x1b_Ga=q,t=f,f=100,i=1;L25vbmV4aXN0ZW50L3NlY3JldA==\x1b\\");
        let text = reply_text(out.into_iter().next().unwrap());
        assert!(text.contains("ENOENT") && !text.contains("secret"));
        let out = feed(&mut t, b"\x1b_Ga=q,t=t,f=100,i=1;L3RtcC94\x1b\\");
        assert!(reply_text(out.into_iter().next().unwrap()).contains("EINVAL"));
    }

    #[test]
    fn image_serials_are_unique() {
        let (a, b) = (ImageData::new(1, 1, vec![0; 4]), ImageData::new(1, 1, vec![0; 4]));
        assert_ne!(a.serial, b.serial);
    }
}
