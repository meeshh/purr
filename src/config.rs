//! Everything here mirrors the kitty.conf this terminal was modelled on, except the agent-mode sidebar and palette sizes.
//! One look on purpose: these are constants, with no theme or config file to load at startup.
//! (The state file, state.toml, holds settings and workspaces; it is not config.)

pub const FONT_FAMILY: &str = "FiraCode Nerd Font Mono";
/// Used when `FONT_FAMILY` isn't installed.
#[cfg(target_os = "macos")]
pub const FALLBACK_FONT_FAMILY: &str = "Menlo";
/// The fontconfig alias for the system's default monospace font.
#[cfg(not(target_os = "macos"))]
pub const FALLBACK_FONT_FAMILY: &str = "monospace";
pub const FONT_SIZE: f32 = 14.0;
/// Two escapes this close together stop broadcasting input.
pub const BROADCAST_ESC_WINDOW: std::time::Duration = std::time::Duration::from_millis(400);
pub const FONT_SIZE_STEP: f32 = 2.0;
pub const FONT_SIZE_MIN: f32 = 6.0;
pub const FONT_SIZE_MAX: f32 = 72.0;

/// In points, like kitty's `window_margin_width` / `window_padding_width`.
pub const WINDOW_MARGIN: f32 = 2.0;
pub const WINDOW_PADDING: f32 = 5.0;
/// In device pixels, like kitty's `window_border_width 4px`.
pub const BORDER_WIDTH_PX: f32 = 4.0;
/// Corner radius of pane and sidebar frames, in points, echoing the window's own corners.
pub const FRAME_RADIUS: f32 = 8.0;

pub const BACKGROUND_OPACITY: f32 = 0.95;
/// Agent mode's sidebar is a little more see-through than the terminal, to set it apart.
pub const SIDEBAR_OPACITY: f32 = 0.80;
pub const BACKGROUND_BLUR: i32 = 10;
pub const INACTIVE_TEXT_ALPHA: f32 = 0.6;

/// The purr logo in the window's top-right corner: its height in points (the p's descender
/// included), and how faintly the mark and the word show.
pub const LOGO_HEIGHT: f32 = 36.0;
/// How far the logo sits from the window's top and right edges, in points, clear of the frames.
pub const LOGO_INSET: f32 = 18.0;
pub const LOGO_ALPHA: f32 = 0.14;
pub const WORDMARK_ALPHA: f32 = 0.10;
/// How much of the foreground the version label under the logo keeps, in per cent (a bit above the
/// wordmark so the small text stays readable).
pub const VERSION_LABEL_PERCENT: u16 = 30;

pub const SCROLLBACK_LINES: usize = 10_000;
/// History lines the terminal may hold beyond `SCROLLBACK_LINES`. The marks trim the history
/// back to the limit themselves, to count the lines they drop; this much room is what keeps the
/// terminal from dropping lines uncounted between two of those trims.
pub const MARK_SLACK: usize = 5_000;
/// The largest clipboard write (OSC 52) a program may make, in bytes of text.
pub const OSC52_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const TAB_TITLE_MAX_CHARS: usize = 28;

/// Agent mode: the sidebar's width in cells, and the command palette's size.
pub const SIDEBAR_COLS: usize = 32;
pub const PALETTE_WIDTH_COLS: usize = 70;
pub const PALETTE_ROWS: usize = 12;
pub const PALETTE_BG: theme::Rgb = theme::INACTIVE_TAB_BG;
pub const PALETTE_BORDER: theme::Rgb = theme::INACTIVE_BORDER;
pub const PALETTE_SELECTED_BG: theme::Rgb = theme::ACTIVE_TAB_BG;
pub const PALETTE_SELECTED_FG: theme::Rgb = theme::ACTIVE_TAB_FG;
/// Background of the matches of a search other than the current one; their text keeps its colour.
pub const SEARCH_MATCH_BG: theme::Rgb = [0x58, 0x5B, 0x70];
/// Background of the current match of a search; its text is `theme::CURSOR_TEXT`.
pub const SEARCH_CURRENT_BG: theme::Rgb = theme::ANSI[3];
/// Agent states in the sidebar.
pub const AGENT_WORKING: theme::Rgb = theme::ANSI[4];
pub const AGENT_WAITING: theme::Rgb = theme::ANSI[3];
pub const AGENT_DONE: theme::Rgb = theme::ANSI[2];

pub mod theme {
    //! Catppuccin Mocha, with its pastel green as the one accent: cursor, focus and selection.
    pub type Rgb = [u8; 3];

    pub const FOREGROUND: Rgb = [0xCD, 0xD6, 0xF4];
    pub const BACKGROUND: Rgb = [0x1E, 0x1E, 0x2E];
    pub const SELECTION_FG: Rgb = [0x1E, 0x1E, 0x2E];
    pub const SELECTION_BG: Rgb = [0xF5, 0xE0, 0xDC];
    /// Catppuccin's green, the accent for whatever has the keyboard.
    pub const ACCENT: Rgb = [0xA6, 0xE3, 0xA1];
    pub const CURSOR: Rgb = ACCENT;
    pub const CURSOR_TEXT: Rgb = [0x1E, 0x1E, 0x2E];

    pub const ACTIVE_BORDER: Rgb = ACCENT;
    pub const INACTIVE_BORDER: Rgb = [0x6C, 0x70, 0x86];
    pub const BELL_BORDER: Rgb = [0xF9, 0xE2, 0xAF];
    /// The frame of a pane that receives what you type while input is broadcast.
    pub const BROADCAST_BORDER: Rgb = [0xFA, 0xB3, 0x87];
    /// The margin mark beside a prompt whose command failed.
    pub const FAILED_MARK: Rgb = [0xF3, 0x8B, 0xA8];

    pub const ACTIVE_TAB_FG: Rgb = [0x11, 0x11, 0x1B];
    pub const ACTIVE_TAB_BG: Rgb = ACCENT;
    pub const INACTIVE_TAB_FG: Rgb = [0xCD, 0xD6, 0xF4];
    pub const INACTIVE_TAB_BG: Rgb = [0x18, 0x18, 0x25];
    pub const TAB_BAR_BG: Rgb = [0x11, 0x11, 0x1B];
    pub const LOGO: Rgb = [0x94, 0xE2, 0xD5];

    pub const ANSI: [Rgb; 16] = [
        [0x45, 0x47, 0x5A],
        [0xF3, 0x8B, 0xA8],
        [0xA6, 0xE3, 0xA1],
        [0xF9, 0xE2, 0xAF],
        [0x89, 0xB4, 0xFA],
        [0xF5, 0xC2, 0xE7],
        [0x94, 0xE2, 0xD5],
        [0xBA, 0xC2, 0xDE],
        [0x58, 0x5B, 0x70],
        [0xF3, 0x8B, 0xA8],
        [0xA6, 0xE3, 0xA1],
        [0xF9, 0xE2, 0xAF],
        [0x89, 0xB4, 0xFA],
        [0xF5, 0xC2, 0xE7],
        [0x94, 0xE2, 0xD5],
        [0xA6, 0xAD, 0xC8],
    ];

    /// xterm's 256-colour palette: the theme's 16, the 6x6x6 cube, then 24 greys.
    pub fn indexed(i: u8) -> Rgb {
        match i {
            0..=15 => ANSI[i as usize],
            16..=231 => {
                let i = i - 16;
                let step = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                [step(i / 36), step((i / 6) % 6), step(i % 6)]
            }
            _ => {
                let v = 8 + (i - 232) * 10;
                [v, v, v]
            }
        }
    }

    pub fn dim(c: Rgb) -> Rgb {
        [(c[0] as u16 * 2 / 3) as u8, (c[1] as u16 * 2 / 3) as u8, (c[2] as u16 * 2 / 3) as u8]
    }

    /// One hue per workspace (by index, wrapping), clear of the accent green and the agent state colours.
    pub const WORKSPACE_COLORS: [Rgb; 8] = [
        [0xCB, 0xA6, 0xF7],
        [0xFA, 0xB3, 0x87],
        [0x94, 0xE2, 0xD5],
        [0xF5, 0xC2, 0xE7],
        [0x74, 0xC7, 0xEC],
        [0xEB, 0xA0, 0xAC],
        [0xB4, 0xBE, 0xFE],
        [0xF2, 0xCD, 0xCD],
    ];

    pub fn workspace_color(index: usize) -> Rgb {
        WORKSPACE_COLORS[index % WORKSPACE_COLORS.len()]
    }

    /// The faint version for other workspaces' rows: 35% of the hue over the background.
    pub fn workspace_color_faint(index: usize) -> Rgb {
        mix(workspace_color(index), BACKGROUND, 35)
    }

    /// The active tab's background in workspace `index`: its colour.
    pub fn active_tab_bg(index: usize) -> Rgb {
        workspace_color(index)
    }

    /// The frame of the pane (or git panel) you type into in workspace `index`: its colour.
    pub fn active_border(index: usize) -> Rgb {
        workspace_color(index)
    }

    /// `percent` per cent of `c` over the background: a colour that sits quietly on it.
    pub fn faint(c: Rgb, percent: u16) -> Rgb {
        mix(c, BACKGROUND, percent)
    }

    /// `percent_a` per cent of `a` over `b`, per channel.
    fn mix(a: Rgb, b: Rgb, percent_a: u16) -> Rgb {
        let channel = |i: usize| ((a[i] as u16 * percent_a + b[i] as u16 * (100 - percent_a)) / 100) as u8;
        [channel(0), channel(1), channel(2)]
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn workspace_colors_wrap() {
            assert_eq!(workspace_color(8), workspace_color(0));
            assert_eq!(workspace_color(9), workspace_color(1));
        }

        #[test]
        fn faint_differs_from_full() {
            for i in 0..8 {
                assert_ne!(workspace_color_faint(i), workspace_color(i));
            }
        }

        #[test]
        fn active_colours_follow_the_workspace() {
            for i in [0, 1, 5, 7, 8, 9, 15, 16] {
                assert_eq!(active_tab_bg(i), workspace_color(i));
                assert_eq!(active_border(i), workspace_color(i));
            }
            assert_eq!(active_tab_bg(8), active_tab_bg(0));
            assert_ne!(active_border(0), ACCENT);
        }

        #[test]
        fn workspace_colors_are_distinct_and_clear_of_reserved() {
            for (i, a) in WORKSPACE_COLORS.iter().enumerate() {
                for b in &WORKSPACE_COLORS[i + 1..] {
                    assert_ne!(a, b);
                }
                assert_ne!(*a, ACCENT);
                assert_ne!(*a, crate::config::AGENT_WAITING);
                assert_ne!(*a, crate::config::AGENT_WORKING);
            }
        }
    }
}
