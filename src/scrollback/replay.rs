//! Turning a saved file back into bytes for a new terminal. The file is untrusted: only text, line breaks and
//! colour/style (SGR) sequences survive, and everything restored is dimmed.

use std::iter::Peekable;
use std::str::Chars;
use std::time::{SystemTime, UNIX_EPOCH};

const DIM: &str = "\x1b[2m";
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Strips everything but printable text, `\r`, `\n`, `\t` and SGR sequences. Each SGR is followed by a dim
/// request so a reset in the saved text can't undim the block.
pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => escape(&mut chars, &mut out),
            '\r' | '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Handles what follows an ESC: keeps SGR, drops all else.
fn escape(chars: &mut Peekable<Chars>, out: &mut String) {
    match chars.next() {
        Some('[') => {
            if let Some(params) = csi(chars) {
                out.push_str("\x1b[");
                out.push_str(&params);
                out.push('m');
                out.push_str(DIM);
            }
        }
        Some(']') => skip_string(chars, true),
        Some('P' | '_' | '^' | 'X') => skip_string(chars, false),
        _ => {}
    }
}

/// Reads a CSI sequence; returns its parameters when it's an SGR made of digits and `;` only.
fn csi(chars: &mut Peekable<Chars>) -> Option<String> {
    let mut params = String::new();
    while let Some(&c) = chars.peek() {
        if !('\x20'..='\x7e').contains(&c) {
            return None;
        }
        chars.next();
        if ('\x40'..='\x7e').contains(&c) {
            let plain = params.chars().all(|p| p.is_ascii_digit() || p == ';');
            return (c == 'm' && plain).then_some(params);
        }
        params.push(c);
    }
    None
}

/// Skips a string sequence up to its terminator: ST (`ESC \` or U+009C), and BEL when `bel` is set.
fn skip_string(chars: &mut Peekable<Chars>, bel: bool) {
    while let Some(c) = chars.next() {
        match c {
            '\x07' if bel => return,
            '\u{9c}' => return,
            '\x1b' => {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                return;
            }
            _ => {}
        }
    }
}

/// `13 Dec 18:40` in local time.
pub fn stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let time = libc::time_t::try_from(secs).unwrap_or(0);
    // SAFETY: an all-zero `tm` is a valid value (integers, plus a null `tm_zone` pointer that localtime_r overwrites).
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers refer to live, properly aligned values for the duration of the call.
    let ok = !unsafe { libc::localtime_r(&raw const time, &raw mut tm) }.is_null();
    if !ok {
        return String::from("earlier");
    }
    let month = usize::try_from(tm.tm_mon).ok().and_then(|m| MONTHS.get(m)).copied().unwrap_or("???");
    format!("{:02} {month} {:02}:{:02}", tm.tm_mday, tm.tm_hour, tm.tm_min)
}

/// The bytes to feed a fresh terminal: the dimmed history, then a divider.
pub fn replay(text: &str, saved_at: SystemTime) -> Vec<u8> {
    let mut out = format!("\x1b[0;2m{}", sanitize(text));
    if !out.ends_with('\n') {
        out.push_str("\r\n");
    }
    out.push_str(&format!("\x1b[0;2m── restored from {} ──\x1b[0m\r\n", stamp(saved_at)));
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_dangerous_sequences() {
        let text = "a\x1b]0;title\x07b\x1b]52;c;SGVsbG8=\x1b\\c\x1bPq data\x1b\\d\x1b[2J\x1b[10;5He\u{9b}f\x07g\x1b_x\x1b\\h\x1bMi";
        assert_eq!(sanitize(text), "abcdefghi");
    }

    #[test]
    fn sanitize_keeps_colour_and_dims_after_it() {
        assert_eq!(sanitize("\x1b[31mred\x1b[0m\r\n\ttab"), "\x1b[31m\x1b[2mred\x1b[0m\x1b[2m\r\n\ttab");
        assert_eq!(sanitize("\x1b[?25l\x1b[1;2 q"), "");
    }

    #[test]
    fn replay_ends_with_the_divider() {
        let bytes = replay("one", SystemTime::now());
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("\x1b[0;2mone\r\n\x1b[0;2m── restored from "));
        assert!(text.ends_with(" ──\x1b[0m\r\n"));
    }

    #[test]
    fn stamp_has_day_month_and_time() {
        let s = stamp(SystemTime::now());
        let parts: Vec<&str> = s.split(' ').collect();
        assert_eq!(parts.len(), 3);
        assert!(MONTHS.contains(&parts[1]));
        assert_eq!(parts[2].len(), 5);
    }
}
