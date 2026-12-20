//! A byte-steppable scanner for `ESC _ G <keys> [; <payload>] ESC \`. The payload is base64-decoded as it
//! arrives, so a transfer never holds its encoded form. State survives split reads.

const ESC: u8 = 0x1b;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
/// Keys longer than this make the whole APC ignored.
pub const MAX_KEYS: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Esc,
    Intro,
    Keys,
    KeysEsc,
    Payload,
    PayloadEsc,
    Ignore,
    IgnoreEsc,
}

/// One complete graphics APC.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Apc {
    pub keys: String,
    /// The decoded payload, at most the limit given to `step`.
    pub payload: Vec<u8>,
    /// More payload arrived than the limit allowed; the excess was dropped.
    pub overflow: bool,
    /// The payload held a byte that is not base64.
    pub invalid: bool,
}

pub struct ApcScanner {
    state: State,
    cur: Apc,
    keys: Vec<u8>,
    acc: u32,
    bits: u32,
}

impl ApcScanner {
    pub fn new() -> Self {
        Self { state: State::Ground, cur: Apc::default(), keys: Vec::new(), acc: 0, bits: 0 }
    }

    /// Advance by one byte. `limit` caps the decoded payload of this APC.
    pub fn step(&mut self, b: u8, limit: usize) -> Option<Apc> {
        use State::*;
        match (self.state, b) {
            (Ground | Esc | Intro, ESC) => self.state = Esc,
            (Ground, _) => {}
            (Esc, b'_') => self.state = Intro,
            (Intro, b'G') => self.begin(),
            (Esc | Intro, _) => self.state = Ground,
            (Keys | Payload | Ignore, CAN | SUB) => self.state = Ground,
            (Keys, ESC) => self.state = KeysEsc,
            (Keys, b';') => self.state = Payload,
            (Keys, _) => self.key_byte(b),
            (Payload, ESC) => self.state = PayloadEsc,
            (Payload, _) => self.payload_byte(b, limit),
            (Ignore, ESC) => self.state = IgnoreEsc,
            (Ignore, _) => {}
            (KeysEsc | PayloadEsc | IgnoreEsc, b'\\') => return self.finish(),
            (KeysEsc | PayloadEsc | IgnoreEsc, _) => {
                // Not a terminator: abort. The ESC just seen starts a new escape that this byte continues.
                self.state = Esc;
                return self.step(b, limit);
            }
        }
        None
    }

    fn begin(&mut self) {
        self.state = State::Keys;
        self.cur = Apc::default();
        self.keys.clear();
        (self.acc, self.bits) = (0, 0);
    }

    fn key_byte(&mut self, b: u8) {
        if self.keys.len() >= MAX_KEYS {
            self.state = State::Ignore;
            self.keys.clear();
        } else {
            self.keys.push(b);
        }
    }

    fn payload_byte(&mut self, b: u8, limit: usize) {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => return,
            _ => {
                self.cur.invalid = true;
                return;
            }
        };
        self.acc = (self.acc << 6) | u32::from(v);
        self.bits += 6;
        if self.bits >= 8 {
            self.bits -= 8;
            let byte = (self.acc >> self.bits) as u8;
            self.acc &= (1 << self.bits) - 1;
            if self.cur.payload.len() < limit {
                self.cur.payload.push(byte);
            } else {
                self.cur.overflow = true;
            }
        }
    }

    fn finish(&mut self) -> Option<Apc> {
        let was = self.state;
        self.state = State::Ground;
        if matches!(was, State::IgnoreEsc) {
            return None;
        }
        let mut apc = std::mem::take(&mut self.cur);
        apc.keys = String::from_utf8_lossy(&self.keys).into_owned();
        Some(apc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut ApcScanner, bytes: &[u8], limit: usize) -> Vec<Apc> {
        bytes.iter().filter_map(|&b| s.step(b, limit)).collect()
    }

    #[test]
    fn parses_keys_and_payload() {
        let mut s = ApcScanner::new();
        let out = run(&mut s, b"x\x1b_Ga=T,f=100;aGVsbG8=\x1b\\y", 100);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].keys, "a=T,f=100");
        assert_eq!(out[0].payload, b"hello");
        assert!(!out[0].overflow && !out[0].invalid);
    }

    #[test]
    fn no_payload() {
        let mut s = ApcScanner::new();
        let out = run(&mut s, b"\x1b_Ga=d,d=a\x1b\\", 100);
        assert_eq!((out[0].keys.as_str(), out[0].payload.len()), ("a=d,d=a", 0));
    }

    #[test]
    fn split_reads_and_base64_across_chunks() {
        let msg = b"\x1b_Gi=1;aGVsbG8gd29ybGQ=\x1b\\";
        for cut in 1..msg.len() {
            let mut s = ApcScanner::new();
            let mut out = run(&mut s, &msg[..cut], 100);
            out.extend(run(&mut s, &msg[cut..], 100));
            assert_eq!(out.len(), 1, "cut at {cut}");
            assert_eq!(out[0].payload, b"hello world", "cut at {cut}");
        }
    }

    #[test]
    fn can_and_sub_abort() {
        let mut s = ApcScanner::new();
        assert!(run(&mut s, b"\x1b_Gi=1;aGVs\x18bG8=\x1b\\", 100).is_empty());
        assert!(run(&mut s, b"\x1b_Gi=1\x1a\x1b\\", 100).is_empty());
    }

    #[test]
    fn esc_then_other_aborts_and_restarts() {
        let mut s = ApcScanner::new();
        let out = run(&mut s, b"\x1b_Gi=1;aGVs\x1b_Gi=2;aGk=\x1b\\", 100);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].keys.as_str(), out[0].payload.as_slice()), ("i=2", &b"hi"[..]));
    }

    #[test]
    fn overlong_keys_are_ignored() {
        let mut s = ApcScanner::new();
        let mut msg = b"\x1b_G".to_vec();
        msg.extend(std::iter::repeat_n(b'a', MAX_KEYS + 10));
        msg.extend_from_slice(b";AAAA\x1b\\");
        assert!(run(&mut s, &msg, 100).is_empty());
        assert_eq!(run(&mut s, b"\x1b_Gi=1\x1b\\", 100).len(), 1);
    }

    #[test]
    fn payload_over_limit_sets_overflow() {
        let mut s = ApcScanner::new();
        let out = run(&mut s, b"\x1b_Gi=1;aGVsbG8=\x1b\\", 3);
        assert_eq!((out[0].payload.as_slice(), out[0].overflow), (&b"hel"[..], true));
    }

    #[test]
    fn bad_base64_is_flagged() {
        let mut s = ApcScanner::new();
        assert!(run(&mut s, b"\x1b_Gi=1;a*b\x1b\\", 9)[0].invalid);
    }

    #[test]
    fn other_apcs_are_not_ours() {
        let mut s = ApcScanner::new();
        assert!(run(&mut s, b"\x1b_Xfoo\x1b\\", 9).is_empty());
    }
}
