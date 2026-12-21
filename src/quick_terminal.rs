//! The Quick Terminal's pure parts: where its window goes on a screen and how its hotkey is spelled.
//! Frames are `AppKit` points with a bottom-left origin. No platform calls here, so it all tests without a window.

/// A rectangle in `AppKit` points (origin at the bottom left of the screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no quick terminal yet"))]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// The share of the screen's visible height the window takes.
pub const HEIGHT_FRACTION: f64 = 0.4;
/// How long the slide takes, in seconds.
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no quick terminal yet"))]
pub const SLIDE_SECS: f64 = 0.15;
pub const DEFAULT_KEY: &str = "ctrl+`";

/// The visible frame of the screen under the mouse, else of the first screen.
/// Each item is (full frame, visible frame).
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no quick terminal yet"))]
pub fn pick_screen(mouse: (f64, f64), screens: &[(Frame, Frame)]) -> Option<Frame> {
    screens.iter().find(|(full, _)| full.contains(mouse.0, mouse.1)).or(screens.first()).map(|(_, visible)| *visible)
}

/// Where the window rests: the top of the visible area, full width.
pub fn shown_frame(visible: Frame) -> Frame {
    let h = (visible.h * HEIGHT_FRACTION).round();
    Frame { x: visible.x, y: visible.y + visible.h - h, w: visible.w, h }
}

/// Where the slide starts and ends: the same size, just above the visible area (behind the menu bar).
pub fn hidden_frame(visible: Frame) -> Frame {
    let shown = shown_frame(visible);
    Frame { y: visible.y + visible.h, ..shown }
}

// Carbon modifier masks (`cmdKey`, `shiftKey`, `optionKey`, `controlKey`).
pub const CMD: u32 = 1 << 8;
pub const SHIFT: u32 = 1 << 9;
pub const OPTION: u32 = 1 << 11;
pub const CONTROL: u32 = 1 << 12;

/// A macOS virtual key code with Carbon modifier flags.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "Linux has no quick terminal yet"))]
pub struct HotKey {
    pub key_code: u32,
    pub modifiers: u32,
}

const MODIFIERS: &[(&str, u32)] = &[
    ("ctrl", CONTROL),
    ("control", CONTROL),
    ("alt", OPTION),
    ("opt", OPTION),
    ("option", OPTION),
    ("shift", SHIFT),
    ("cmd", CMD),
    ("command", CMD),
    ("super", CMD),
];

/// Virtual key codes (`kVK_*`, ANSI layout).
const KEYS: &[(&str, u32)] = &[
    ("a", 0x00),
    ("s", 0x01),
    ("d", 0x02),
    ("f", 0x03),
    ("h", 0x04),
    ("g", 0x05),
    ("z", 0x06),
    ("x", 0x07),
    ("c", 0x08),
    ("v", 0x09),
    ("b", 0x0B),
    ("q", 0x0C),
    ("w", 0x0D),
    ("e", 0x0E),
    ("r", 0x0F),
    ("y", 0x10),
    ("t", 0x11),
    ("o", 0x1F),
    ("u", 0x20),
    ("i", 0x22),
    ("p", 0x23),
    ("l", 0x25),
    ("j", 0x26),
    ("k", 0x28),
    ("n", 0x2D),
    ("m", 0x2E),
    ("1", 0x12),
    ("2", 0x13),
    ("3", 0x14),
    ("4", 0x15),
    ("6", 0x16),
    ("5", 0x17),
    ("9", 0x19),
    ("7", 0x1A),
    ("8", 0x1C),
    ("0", 0x1D),
    ("=", 0x18),
    ("-", 0x1B),
    ("]", 0x1E),
    ("[", 0x21),
    ("'", 0x27),
    (";", 0x29),
    ("\\", 0x2A),
    (",", 0x2B),
    ("/", 0x2C),
    (".", 0x2F),
    ("`", 0x32),
    ("space", 0x31),
    ("return", 0x24),
    ("tab", 0x30),
    ("escape", 0x35),
];

/// Function keys, which need no modifier.
const FUNCTION_KEYS: &[(&str, u32)] = &[
    ("f1", 0x7A),
    ("f2", 0x78),
    ("f3", 0x63),
    ("f4", 0x76),
    ("f5", 0x60),
    ("f6", 0x61),
    ("f7", 0x62),
    ("f8", 0x64),
    ("f9", 0x65),
    ("f10", 0x6D),
    ("f11", 0x67),
    ("f12", 0x6F),
];

fn lookup(table: &[(&str, u32)], name: &str) -> Option<u32> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// Parses a spec such as `cmd+shift+space`: modifiers, then one key, joined by `+`.
pub fn parse_key(spec: &str) -> Result<HotKey, String> {
    let spec = spec.trim().to_lowercase();
    let mut tokens: Vec<&str> = spec.split('+').map(str::trim).collect();
    let key = tokens.pop().unwrap_or_default();
    if key.is_empty() {
        return Err("no key given".into());
    }
    let mut modifiers = 0;
    for token in tokens {
        modifiers |= lookup(MODIFIERS, token).ok_or_else(|| format!("unknown modifier `{token}`"))?;
    }
    if let Some(key_code) = lookup(FUNCTION_KEYS, key) {
        return Ok(HotKey { key_code, modifiers });
    }
    let key_code = lookup(KEYS, key).ok_or_else(|| format!("unknown key `{key}`"))?;
    if modifiers == 0 {
        return Err(format!("`{key}` needs a modifier such as ctrl or cmd"));
    }
    Ok(HotKey { key_code, modifiers })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
        Frame { x, y, w, h }
    }

    #[test]
    fn parses_the_default() {
        let k = parse_key(DEFAULT_KEY).unwrap();
        assert_eq!(k, HotKey { key_code: 0x32, modifiers: CONTROL });
    }

    #[test]
    fn parses_modifiers_case_insensitively() {
        let k = parse_key("Cmd+Shift+Space").unwrap();
        assert_eq!(k, HotKey { key_code: 0x31, modifiers: CMD | SHIFT });
    }

    #[test]
    fn function_key_needs_no_modifier() {
        assert_eq!(parse_key("f5").unwrap(), HotKey { key_code: 0x60, modifiers: 0 });
    }

    #[test]
    fn rejects_bad_specs() {
        assert!(parse_key("x").is_err());
        assert!(parse_key("ctrl+nope").is_err());
        assert!(parse_key("hyper+a").is_err());
        assert!(parse_key("").is_err());
        assert!(parse_key("ctrl+").is_err());
    }

    #[test]
    fn picks_the_screen_under_the_mouse() {
        let a = (frame(0.0, 0.0, 100.0, 100.0), frame(0.0, 0.0, 100.0, 90.0));
        let b = (frame(100.0, 0.0, 100.0, 100.0), frame(100.0, 0.0, 100.0, 90.0));
        let screens = [a, b];
        assert_eq!(pick_screen((150.0, 10.0), &screens), Some(b.1));
        assert_eq!(pick_screen((50.0, 10.0), &screens), Some(a.1));
        assert_eq!(pick_screen((500.0, 10.0), &screens), Some(a.1));
        assert_eq!(pick_screen((1.0, 1.0), &[]), None);
    }

    #[test]
    fn frames_for_a_visible_area() {
        let v = frame(0.0, 25.0, 1440.0, 875.0);
        assert_eq!(shown_frame(v), frame(0.0, 550.0, 1440.0, 350.0));
        assert_eq!(hidden_frame(v), frame(0.0, 900.0, 1440.0, 350.0));
    }
}
