//! The images a pane has been sent and where they are placed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::command::Command;
use super::decode::Pixels;
use super::{Cursor, Fail, ImageData, MAX_IMAGES, MAX_PLACEMENTS, PANE_QUOTA};

pub type SharedImages = Arc<Mutex<Images>>;

/// What the terminal's history looks like now, so placements can follow it.
pub struct Timeline {
    pub trimmed: u64,
    pub epoch: u64,
    pub alt: bool,
}

/// One image to draw. `line` is absolute on the main screen and a screen line on the alt screen.
pub struct Shown {
    pub image: Arc<ImageData>,
    pub line: i64,
    pub col: usize,
    pub offset: [u32; 2],
    pub src: [u32; 4],
    pub dest: [u32; 2],
}

struct Placement {
    image: u64,
    pid: u32,
    rows: u32,
    shown: Shown,
}

pub struct Images {
    images: HashMap<u64, Arc<ImageData>>,
    numbers: HashMap<u32, u64>,
    main: Vec<Placement>,
    alt_screen: Vec<Placement>,
    cell: [u32; 2],
    epoch: u64,
    alt: bool,
    bytes: usize,
    quota: usize,
    max_images: usize,
    next_anonymous: u64,
    next_numbered: u32,
}

/// Anonymous ids start above every id a client can pick.
const ANONYMOUS: u64 = 1 << 32;
const NUMBERED: u32 = 1 << 31;
/// A cell count above this is clamped; a drawn size above `MAX_DEST` pixels is too.
const MAX_CELLS: u32 = 1000;
const MAX_DEST: u32 = 32768;

impl Images {
    pub fn shared() -> SharedImages {
        Arc::new(Mutex::new(Self::new()))
    }

    fn new() -> Self {
        Self {
            images: HashMap::new(),
            numbers: HashMap::new(),
            main: Vec::new(),
            alt_screen: Vec::new(),
            cell: [8, 16],
            epoch: 0,
            alt: false,
            bytes: 0,
            quota: PANE_QUOTA,
            max_images: MAX_IMAGES,
            next_anonymous: ANONYMOUS,
            next_numbered: NUMBERED,
        }
    }

    pub fn set_cell(&mut self, w: u32, h: u32) {
        self.cell = [w.max(1), h.max(1)];
    }

    /// Follow the terminal: drop what was cleared, trimmed away, or belongs to the other screen.
    pub fn sync(&mut self, t: Timeline) {
        if t.epoch != self.epoch {
            self.epoch = t.epoch;
            self.main.clear();
        }
        let trimmed = i64::try_from(t.trimmed).unwrap_or(i64::MAX);
        self.main.retain(|p| p.shown.line + i64::from(p.rows) > trimmed);
        self.alt = t.alt;
        if !t.alt {
            self.alt_screen.clear();
        }
    }

    pub fn placements(&self, alt: bool) -> Vec<Shown> {
        let list = if alt { &self.alt_screen } else { &self.main };
        list.iter().map(|p| Shown { image: p.shown.image.clone(), ..p.shown }).collect()
    }

    /// Store a decoded image under the id the command names. Returns the id it got.
    pub fn insert(&mut self, cmd: &Command, px: Pixels) -> u64 {
        let id = self.assign(cmd);
        self.remove_image(id);
        let image = Arc::new(ImageData::new(px.width, px.height, px.rgba));
        self.bytes += image.rgba.len();
        self.images.insert(id, image);
        if cmd.id == 0 && cmd.number != 0 {
            self.numbers.insert(cmd.number, id);
        }
        self.evict(id);
        id
    }

    fn assign(&mut self, cmd: &Command) -> u64 {
        if cmd.id != 0 {
            return u64::from(cmd.id);
        }
        if cmd.number == 0 {
            self.next_anonymous += 1;
            return self.next_anonymous;
        }
        while self.images.contains_key(&u64::from(self.next_numbered)) {
            self.next_numbered = self.next_numbered.wrapping_add(1).max(NUMBERED);
        }
        u64::from(self.next_numbered)
    }

    /// Drop the oldest images until the pane is under its quota; `keep` is the one just stored.
    fn evict(&mut self, keep: u64) {
        while self.bytes > self.quota || self.images.len() > self.max_images {
            let oldest = self.images.iter().filter(|(id, _)| **id != keep).min_by_key(|(_, im)| im.serial);
            let Some(id) = oldest.map(|(id, _)| *id) else { break };
            self.remove_image(id);
        }
    }

    fn remove_image(&mut self, id: u64) {
        let Some(image) = self.images.remove(&id) else { return };
        self.bytes -= image.rgba.len();
        self.numbers.retain(|_, v| *v != id);
        self.main.retain(|p| p.image != id);
        self.alt_screen.retain(|p| p.image != id);
    }

    /// The id a command refers to, preferring `hint` (an image stored by this very command).
    pub fn lookup(&self, cmd: &Command, hint: Option<u64>) -> Option<u64> {
        let id = hint.or_else(|| match (cmd.id, cmd.number) {
            (0, 0) => None,
            (0, n) => self.numbers.get(&n).copied(),
            (i, _) => Some(u64::from(i)),
        })?;
        self.images.contains_key(&id).then_some(id)
    }

    /// Put an image on the screen at the cursor. Returns the rows and columns it covers.
    pub fn place(&mut self, cmd: &Command, hint: Option<u64>, at: Cursor) -> Result<(u32, u32), Fail> {
        let id = self.lookup(cmd, hint).ok_or(Fail::new("ENOENT", "image not found"))?;
        let image = self.images[&id].clone();
        let src = crop(&image, cmd.src)?;
        let dest = self.dest_size(cmd, src);
        let [cw, ch] = self.cell;
        let rows = dest[1].saturating_add(cmd.offset[1]).div_ceil(ch).max(1);
        let cols = dest[0].saturating_add(cmd.offset[0]).div_ceil(cw).max(1);
        let shown = Shown { image, line: at.line, col: at.col, offset: cmd.offset, src, dest };
        let list = if at.alt { &mut self.alt_screen } else { &mut self.main };
        list.retain(|p| !(p.image == id && p.pid == cmd.placement));
        if list.len() >= MAX_PLACEMENTS {
            list.remove(0);
        }
        list.push(Placement { image: id, pid: cmd.placement, rows, shown });
        Ok((rows, cols))
    }

    /// The drawn size: `c` and `r` cells (one given keeps the aspect), else the source size.
    fn dest_size(&self, cmd: &Command, src: [u32; 4]) -> [u32; 2] {
        let [cw, ch] = self.cell;
        let [c, r] = cmd.cells.map(|n| n.min(MAX_CELLS));
        let scaled = |n: u32, by: u32, of: u32| ((u64::from(n) * u64::from(by)) / u64::from(of.max(1))) as u32;
        let dest = match (c, r) {
            (0, 0) => [src[2], src[3]],
            (c, 0) => [c * cw, scaled(src[3], c * cw, src[2])],
            (0, r) => [scaled(src[2], r * ch, src[3]), r * ch],
            (c, r) => [c * cw, r * ch],
        };
        dest.map(|n| n.clamp(1, MAX_DEST))
    }

    /// `a=d`: lowercase removes placements, uppercase frees the image data too.
    pub fn delete(&mut self, cmd: &Command) {
        let free = cmd.delete.is_ascii_uppercase();
        match cmd.delete.to_ascii_lowercase() {
            b'a' => {
                let list = if self.alt { &mut self.alt_screen } else { &mut self.main };
                list.clear();
                if free {
                    self.free_unplaced();
                }
            }
            b'i' | b'n' => {
                let Some(id) = self.lookup(cmd, None) else { return };
                let pid = cmd.placement;
                let gone = |p: &Placement| p.image == id && (pid == 0 || p.pid == pid);
                self.main.retain(|p| !gone(p));
                self.alt_screen.retain(|p| !gone(p));
                if free {
                    self.remove_image(id);
                }
            }
            _ => {}
        }
    }

    fn free_unplaced(&mut self) {
        let placed = |s: &Self, id: u64| s.main.iter().chain(&s.alt_screen).any(|p| p.image == id);
        let ids: Vec<u64> = self.images.keys().copied().filter(|id| !placed(self, *id)).collect();
        for id in ids {
            self.remove_image(id);
        }
    }

    #[cfg(test)]
    pub fn image_count(&self) -> usize {
        self.images.len()
    }
}

/// The source rectangle clamped to the image; an empty one is an error.
fn crop(image: &ImageData, req: [u32; 4]) -> Result<[u32; 4], Fail> {
    let x = req[0].min(image.width);
    let y = req[1].min(image.height);
    let w = if req[2] == 0 { image.width - x } else { req[2].min(image.width - x) };
    let h = if req[3] == 0 { image.height - y } else { req[3].min(image.height - y) };
    if w == 0 || h == 0 {
        return Err(Fail::new("EINVAL", "empty source rectangle"));
    }
    Ok([x, y, w, h])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(w: u32, h: u32) -> Pixels {
        Pixels { width: w, height: h, rgba: vec![0; (w * h * 4) as usize] }
    }

    fn cmd(id: u32, pid: u32) -> Command {
        Command { id, placement: pid, ..Command::default() }
    }

    fn at(line: i64, alt: bool) -> Cursor {
        Cursor { line, col: 2, alt }
    }

    fn images() -> Images {
        let mut s = Images::new();
        s.set_cell(10, 20);
        s
    }

    fn timeline(trimmed: u64, epoch: u64, alt: bool) -> Timeline {
        Timeline { trimmed, epoch, alt }
    }

    #[test]
    fn places_and_measures() {
        let mut s = images();
        s.insert(&cmd(1, 0), px(25, 41));
        assert_eq!(s.place(&cmd(1, 0), None, at(5, false)).unwrap(), (3, 3));
        let shown = s.placements(false);
        assert_eq!((shown[0].line, shown[0].col, shown[0].dest, shown[0].src), (5, 2, [25, 41], [0, 0, 25, 41]));
        let sized = Command { cells: [4, 2], offset: [5, 0], ..cmd(1, 0) };
        assert_eq!(s.place(&sized, None, at(6, false)).unwrap(), (2, 5));
        assert_eq!(s.placements(false)[0].dest, [40, 40]);
    }

    #[test]
    fn one_cell_axis_keeps_aspect() {
        let mut s = images();
        s.insert(&cmd(1, 0), px(100, 50));
        let c = Command { cells: [0, 4], ..cmd(1, 0) };
        s.place(&c, None, at(0, false)).unwrap();
        assert_eq!(s.placements(false)[0].dest, [160, 80]);
    }

    #[test]
    fn same_id_and_placement_replaces() {
        let mut s = images();
        s.insert(&cmd(1, 0), px(2, 2));
        s.place(&cmd(1, 7), None, at(1, false)).unwrap();
        s.place(&cmd(1, 7), None, at(9, false)).unwrap();
        s.place(&cmd(1, 8), None, at(3, false)).unwrap();
        assert_eq!(s.placements(false).len(), 2);
        assert_eq!(s.placements(false)[0].line, 3 + 6);
    }

    #[test]
    fn unknown_image_is_enoent() {
        let mut s = images();
        assert_eq!(s.place(&cmd(4, 0), None, at(0, false)).unwrap_err().code, "ENOENT");
        assert_eq!(s.place(&Command::default(), None, at(0, false)).unwrap_err().code, "ENOENT");
    }

    #[test]
    fn numbers_get_fresh_ids() {
        let mut s = images();
        let c = Command { number: 9, ..Command::default() };
        let a = s.insert(&c, px(1, 1));
        let b = s.insert(&c, px(1, 1));
        assert_ne!(a, b);
        assert_eq!(s.lookup(&c, None), Some(b));
        assert!(a < u64::from(u32::MAX) && a >= u64::from(NUMBERED));
    }

    #[test]
    fn quota_and_count_evict_the_oldest() {
        let mut s = images();
        s.quota = 100;
        for id in 1..=3 {
            s.insert(&cmd(id, 0), px(3, 3)); // 36 bytes each
        }
        assert_eq!(s.lookup(&cmd(1, 0), None), None);
        assert!(s.lookup(&cmd(2, 0), None).is_some() && s.bytes <= 100);
        s.max_images = 1;
        s.insert(&cmd(4, 0), px(1, 1));
        assert_eq!((s.image_count(), s.lookup(&cmd(4, 0), None).is_some()), (1, true));
    }

    #[test]
    fn eviction_takes_its_placements() {
        let mut s = images();
        s.insert(&cmd(1, 0), px(3, 3));
        s.place(&cmd(1, 0), None, at(0, false)).unwrap();
        s.quota = 40;
        s.insert(&cmd(2, 0), px(3, 3));
        assert!(s.placements(false).is_empty());
    }

    fn two_placed() -> Images {
        let mut s = images();
        for id in [1, 2] {
            s.insert(&cmd(id, 0), px(2, 2));
        }
        s.place(&cmd(1, 1), None, at(0, false)).unwrap();
        s.place(&cmd(1, 2), None, at(2, false)).unwrap();
        s.place(&cmd(2, 0), None, at(4, false)).unwrap();
        s.insert(&cmd(3, 0), px(2, 2));
        s
    }

    #[test]
    fn delete_modes() {
        let mut s = two_placed();
        let del = |d: u8, id: u32, p: u32| Command { delete: d, ..cmd(id, p) };
        s.delete(&del(b'i', 1, 2));
        assert_eq!(s.placements(false).len(), 2);
        s.delete(&del(b'i', 1, 0));
        assert_eq!((s.placements(false).len(), s.image_count()), (1, 3));
        s.delete(&del(b'I', 2, 0));
        assert_eq!((s.placements(false).len(), s.image_count()), (0, 2));
        let mut s = two_placed();
        s.delete(&del(b'a', 0, 0));
        assert_eq!((s.placements(false).len(), s.image_count()), (0, 3));
        let mut s = two_placed();
        s.delete(&del(b'A', 0, 0));
        assert_eq!(s.image_count(), 0);
    }

    #[test]
    fn delete_all_only_hits_the_current_screen() {
        let mut s = two_placed();
        s.place(&cmd(1, 5), None, at(0, true)).unwrap();
        s.sync(timeline(0, 0, true));
        s.delete(&Command { delete: b'a', ..Command::default() });
        assert_eq!((s.placements(false).len(), s.placements(true).len()), (3, 0));
    }

    #[test]
    fn sync_trims_clears_and_follows_the_screen() {
        let mut s = two_placed(); // rows: 0..=0, 2..=2, 4..=4 (2 rows each at 20px? 2px high -> 1 row)
        s.sync(timeline(3, 0, false));
        assert_eq!(s.placements(false).len(), 1);
        s.place(&cmd(1, 9), None, at(0, true)).unwrap();
        assert_eq!(s.placements(true).len(), 1);
        s.sync(timeline(3, 0, false));
        assert!(s.placements(true).is_empty());
        s.sync(timeline(3, 1, false));
        assert!(s.placements(false).is_empty());
    }
}
