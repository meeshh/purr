//! A tap on the shell's raw output for the OSC sequences purr acts on itself: OSC 9 / OSC 777
//! notifications, and the OSC 133 prompt marks of shell integration.

/// A prompt mark: `133;A` (prompt starts), `133;B` (the prompt ends and the command line starts),
/// `133;C` (command output starts) or `133;D[;exit]` (command finished). Anything else is ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Prompt,
    Input,
    Output,
    End(Option<i32>),
}

/// What one `feed` found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// Notification sequences that started before the mark (or in all the bytes, with no mark).
    pub notifications: usize,
    /// The first mark, and the index just past its terminator. The scan stops there.
    pub mark: Option<(Mark, usize)>,
}

/// The most head bytes of a `133;` body that are kept: the kind letter and an exit code.
const HEAD_BYTES: usize = 32;
/// A mark body longer than this is not a mark.
const MAX_BODY: usize = 4096;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

/// Spots OSC 9, OSC 777;notify and OSC 133 sequences. The state survives reads that split a
/// sequence in two.
#[derive(Default)]
pub struct OscScanner {
    state: ScanState,
    buf: [u8; HEAD_BYTES],
    len: usize,
    /// Bytes seen in the body of a mark so far.
    body: usize,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum ScanState {
    #[default]
    Ground,
    Esc,
    /// In the start of a body, not yet known to be a notification, a mark or neither.
    Osc,
    /// In the body of an OSC 133, up to its terminator.
    Mark,
    /// An ESC inside such a body: `\` ends it, anything else starts a new escape.
    MarkEsc,
}

/// What the start of an OSC body says about it.
#[derive(PartialEq)]
enum OscKind {
    Notification,
    Mark,
    Undecided,
    Other,
}

impl OscKind {
    /// OSC 9 is a notification unless it is OSC 9;4, a progress report; OSC 777 must say `notify`.
    fn of(body: &[u8]) -> Self {
        const PROGRESS: &[u8] = b"9;4;";
        const NOTIFY: &[u8] = b"777;notify";
        const MARK: &[u8] = b"133;";
        if body.starts_with(PROGRESS) {
            Self::Other
        } else if body.starts_with(b"9;") {
            if PROGRESS.starts_with(body) { Self::Undecided } else { Self::Notification }
        } else if body == NOTIFY {
            Self::Notification
        } else if body == MARK {
            Self::Mark
        } else if NOTIFY.starts_with(body) || b"9;".starts_with(body) || MARK.starts_with(body) {
            Self::Undecided
        } else {
            Self::Other
        }
    }
}

/// What one byte did.
enum Step {
    Nothing,
    Notification,
    Mark(Mark),
}

impl OscScanner {
    /// Scans `bytes`, stopping after the first mark so the caller can cut the chunk there.
    pub fn feed(&mut self, bytes: &[u8]) -> Scan {
        let mut scan = Scan::default();
        for (i, &b) in bytes.iter().enumerate() {
            match self.step(b) {
                Step::Nothing => {}
                Step::Notification => scan.notifications += 1,
                Step::Mark(mark) => {
                    scan.mark = Some((mark, i + 1));
                    break;
                }
            }
        }
        scan
    }

    fn step(&mut self, b: u8) -> Step {
        match (self.state, b) {
            (ScanState::Mark | ScanState::MarkEsc, CAN | SUB) => self.state = ScanState::Ground,
            (ScanState::Mark | ScanState::MarkEsc, _) => return self.mark_byte(b),
            (_, ESC) => self.state = ScanState::Esc,
            (ScanState::Esc, b']') => self.start_osc(),
            (ScanState::Ground | ScanState::Esc, _) => self.state = ScanState::Ground,
            (_, _) => return self.osc_byte(b),
        }
        Step::Nothing
    }

    fn start_osc(&mut self) {
        self.state = ScanState::Osc;
        self.len = 0;
    }

    fn osc_byte(&mut self, b: u8) -> Step {
        if b == BEL || self.len == self.buf.len() {
            self.state = ScanState::Ground;
            return Step::Nothing;
        }
        self.buf[self.len] = b;
        self.len += 1;
        match OscKind::of(&self.buf[..self.len]) {
            OscKind::Undecided => {}
            OscKind::Mark => {
                self.state = ScanState::Mark;
                self.len = 0;
                self.body = 0;
            }
            kind => {
                self.state = ScanState::Ground;
                if kind == OscKind::Notification {
                    return Step::Notification;
                }
            }
        }
        Step::Nothing
    }

    /// One byte of an OSC 133 body (or of the ESC that may end it).
    fn mark_byte(&mut self, b: u8) -> Step {
        match (self.state, b) {
            (ScanState::Mark, BEL) | (ScanState::MarkEsc, b'\\') => {
                self.state = ScanState::Ground;
                return parse_mark(&self.buf[..self.len]).map_or(Step::Nothing, Step::Mark);
            }
            (ScanState::MarkEsc, b']') => self.start_osc(),
            (_, ESC) => self.state = ScanState::MarkEsc,
            (ScanState::MarkEsc, _) => self.state = ScanState::Ground,
            _ => self.keep(b),
        }
        Step::Nothing
    }

    fn keep(&mut self, b: u8) {
        self.body += 1;
        if self.body > MAX_BODY {
            self.state = ScanState::Ground;
        } else if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        }
    }
}

/// The mark in the head of an OSC 133 body (what follows `133;`): `A`, `B`, `C` or `D[;exit]`, then
/// perhaps `;key=value` parameters, which are skipped.
fn parse_mark(head: &[u8]) -> Option<Mark> {
    let (&kind, rest) = head.split_first()?;
    if !rest.is_empty() && rest[0] != b';' {
        return None;
    }
    match kind {
        b'A' => Some(Mark::Prompt),
        b'B' => Some(Mark::Input),
        b'C' => Some(Mark::Output),
        b'D' => Some(Mark::End(exit_code(rest))),
        _ => None,
    }
}

/// The exit code in `;130;more`, if there is one and it is a number.
fn exit_code(rest: &[u8]) -> Option<i32> {
    let field = rest.strip_prefix(b";")?.split(|&b| b == b';').next()?;
    std::str::from_utf8(field).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(bytes: &[u8]) -> Option<Mark> {
        OscScanner::default().feed(bytes).mark.map(|(m, _)| m)
    }

    #[test]
    fn scanner_finds_osc_9_and_777() {
        let mut s = OscScanner::default();
        assert_eq!(s.feed(b"hi \x1b]9;done\x07").notifications, 1);
        assert_eq!(s.feed(b"\x1b]777;notify;title;body\x1b\\").notifications, 1);
        assert_eq!(s.feed(b"\x1b]9;4;1;50\x07").notifications, 0);
        assert_eq!(s.feed(b"\x1b]0;title\x07\x1b[31mred").notifications, 0);
        assert_eq!(s.feed(b"\x1b]777;other;x\x07").notifications, 0);
    }

    #[test]
    fn scanner_survives_split_reads() {
        let mut s = OscScanner::default();
        let seq = b"x\x1b]777;notify;t;b\x07";
        let hits: usize = seq.chunks(1).map(|c| s.feed(c).notifications).sum();
        assert_eq!(hits, 1);
        let mut s = OscScanner::default();
        assert_eq!(s.feed(b"\x1b").notifications, 0);
        assert_eq!(s.feed(b"]9;4").notifications, 0);
        assert_eq!(s.feed(b";1\x07").notifications, 0);
        assert_eq!(s.feed(b"\x1b]9").notifications, 0);
        assert_eq!(s.feed(b";hello").notifications, 1);
    }

    #[test]
    fn finds_each_kind() {
        assert_eq!(mark(b"\x1b]133;A\x07"), Some(Mark::Prompt));
        assert_eq!(mark(b"\x1b]133;C\x07"), Some(Mark::Output));
        assert_eq!(mark(b"\x1b]133;D\x07"), Some(Mark::End(None)));
        assert_eq!(mark(b"\x1b]133;B\x07"), Some(Mark::Input));
        assert_eq!(mark(b"\x1b]133;Z\x07"), None);
        assert_eq!(mark(b"\x1b]133;\x07"), None);
        assert_eq!(mark(b"\x1b]133;AB\x07"), None);
    }

    #[test]
    fn reads_exit_codes() {
        assert_eq!(mark(b"\x1b]133;D;0\x07"), Some(Mark::End(Some(0))));
        assert_eq!(mark(b"\x1b]133;D;1\x07"), Some(Mark::End(Some(1))));
        assert_eq!(mark(b"\x1b]133;D;130\x07"), Some(Mark::End(Some(130))));
        assert_eq!(mark(b"\x1b]133;D;\x07"), Some(Mark::End(None)));
        assert_eq!(mark(b"\x1b]133;D;abc\x07"), Some(Mark::End(None)));
        assert_eq!(mark(b"\x1b]133;D;99999999999\x07"), Some(Mark::End(None)));
        assert_eq!(mark(b"\x1b]133;D;2;aid=7\x07"), Some(Mark::End(Some(2))));
        assert_eq!(mark(b"\x1b]133;Dx\x07"), None);
    }

    #[test]
    fn skips_parameters() {
        assert_eq!(mark(b"\x1b]133;A;click_events=1\x07"), Some(Mark::Prompt));
        let long = format!("\x1b]133;C;cmdline_url={}\x07", "x".repeat(300));
        assert_eq!(mark(long.as_bytes()), Some(Mark::Output));
    }

    #[test]
    fn ignores_an_overlong_body() {
        let long = format!("\x1b]133;C;{}\x07", "x".repeat(MAX_BODY + 10));
        let mut s = OscScanner::default();
        assert_eq!(s.feed(long.as_bytes()), Scan::default());
        assert_eq!(mark(b"\x1b]133;A\x07"), Some(Mark::Prompt));
    }

    #[test]
    fn ends_on_esc_backslash_and_reports_the_offset() {
        let mut s = OscScanner::default();
        let scan = s.feed(b"ab\x1b]133;A\x1b\\rest\x1b]133;C\x07");
        assert_eq!(scan.mark, Some((Mark::Prompt, 11)));
        let scan = s.feed(b"rest\x1b]133;C\x07tail");
        assert_eq!(scan.mark, Some((Mark::Output, 4 + 8)));
        assert_eq!(s.feed(b"x").mark, None);
    }

    #[test]
    fn esc_then_other_starts_a_new_escape_and_can_aborts() {
        assert_eq!(mark(b"\x1b]133;A\x1b]133;C\x07"), Some(Mark::Output));
        assert_eq!(mark(b"\x1b]133;A\x1b[0m\x07"), None);
        assert_eq!(mark(b"\x1b]133;A\x18\x07"), None);
        assert_eq!(mark(b"\x1b]133;A\x1a\x07"), None);
    }

    #[test]
    fn byte_by_byte_reads_give_the_same_marks() {
        let seq: &[u8] = b"x\x1b]9;hi\x07\x1b]133;D;130\x07y\x1b]133;A;k=v\x1b\\z\x1b]133;C\x07";
        let mut whole = OscScanner::default();
        let mut expected = Vec::new();
        let mut rest = seq;
        while let Some((m, end)) = whole.feed(rest).mark {
            expected.push(m);
            rest = &rest[end..];
        }
        let mut split = OscScanner::default();
        let got: Vec<Mark> = seq.chunks(1).filter_map(|c| split.feed(c).mark.map(|(m, _)| m)).collect();
        assert_eq!(got, expected);
        assert_eq!(got, [Mark::End(Some(130)), Mark::Prompt, Mark::Output]);
    }
}
