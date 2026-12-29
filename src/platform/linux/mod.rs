//! Linux stand-ins with the same names as the macOS module. Most do nothing yet; later Linux
//! issues fill them in.

use std::ffi::OsStr;

use winit::event_loop::{EventLoopBuilder, EventLoopProxy};
use winit::window::{Window, WindowAttributes};

use super::{MenuEntry, MenuRole};
use crate::pane::UserEvent;

/// No menu bar on Linux yet.
pub fn install_menu(_menus: &[(String, Vec<MenuEntry>, MenuRole)], _checkable: &[usize], _proxy: EventLoopProxy<UserEvent>) {}

/// No menu bar on Linux yet.
pub fn set_menu_checked(_tag: usize, _on: bool) {}

mod notifications;
mod sound;

pub use notifications::{init_notifications, notifications_available, notify, notify_permission, withdraw_permission};
pub use sound::play_sound;

/// Linux has no microphone detection yet.
pub fn mic_pids() -> Vec<libc::pid_t> {
    Vec::new()
}

/// Background blur is macOS only.
pub fn set_blur(_window: &Window, _radius: i32) {}

/// There is no app-level hide on Linux; the window is minimized.
pub fn hide_app(window: &Window) {
    window.set_minimized(true);
}

/// Always true: the caller also checks winit's focus.
pub fn app_is_active() -> bool {
    true
}

/// Linux has no secure event input; does nothing.
pub struct Carbon;

impl crate::secure_input::Backend for Carbon {
    fn enable(&mut self) {}
    fn disable(&mut self) {}
}

/// No dialogs on Linux yet; answers no.
pub fn ask_with(_message: &str, _detail: &str, _confirm: &str, _cancel: &str) -> bool {
    false
}

/// Opens a web or mail link with `xdg-open`. Anything else is refused.
pub fn open_url(url: &str) {
    if !crate::input::URL_SCHEMES.iter().any(|s| url.starts_with(s)) {
        return;
    }
    spawn_open(OsStr::new(url));
}

/// Opens an allowed link with `xdg-open`; revealing a file opens its folder.
pub fn open_link(target: &crate::links::Target) {
    match target {
        crate::links::Target::Web(url) => open_url(url),
        crate::links::Target::File { path, reveal } => {
            assert!(path.is_absolute(), "file links are opened by absolute path only");
            match path.parent().filter(|_| *reveal) {
                Some(dir) => spawn_open(dir.as_os_str()),
                None => spawn_open(path.as_os_str()),
            }
        }
    }
}

fn spawn_open(arg: &OsStr) {
    if let Ok(mut child) = std::process::Command::new("xdg-open").arg(arg).spawn() {
        // Reap it so it doesn't linger as a zombie.
        std::thread::spawn(move || child.wait());
    }
}

use crate::quick_terminal::{Frame, HotKey};

/// No global hotkey on Linux yet.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn register_hotkey(_key: HotKey) -> bool {
    false
}

/// No screen lookup on Linux yet.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn mouse_screen() -> Option<Frame> {
    None
}

/// No animation on Linux, so always "reduced".
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn reduce_motion() -> bool {
    true
}

/// Nothing to set up on Linux yet.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn prepare_quick_window(_window: &Window) {}

/// Shows and focuses the window without a slide.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn slide_in(window: &Window, _from: Frame, _to: Frame, _animate: bool) {
    window.set_visible(true);
    window.focus_window();
}

/// Hides the window without a slide.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn slide_out(window: &Window, _to: Frame, _animate: bool) {
    window.set_visible(false);
}

/// There is no previous-app tracking on Linux.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub struct PreviousApp;

#[allow(dead_code, reason = "Linux has no quick terminal yet")]
impl PreviousApp {
    pub fn activate(self) {}
}

/// Always none on Linux.
#[allow(dead_code, reason = "Linux has no quick terminal yet")]
pub fn frontmost_other_app() -> Option<PreviousApp> {
    None
}

/// Nothing to set up on Linux yet.
pub fn configure_event_loop(_builder: &mut EventLoopBuilder<UserEvent>) {}

/// Sets the Wayland app ID and the X11 class to "purr".
pub fn window_attributes(attrs: WindowAttributes) -> WindowAttributes {
    let attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, "purr", "purr");
    winit::platform::x11::WindowAttributesExtX11::with_name(attrs, "purr", "purr")
}

/// No shaper on Linux yet, so emoji sequences have no bitmap and show their first code point.
pub fn rasterize_cluster(_text: &str, _family: &str, _px_size: f32, _cell: (u32, u32)) -> Option<(Vec<u8>, u32, u32)> {
    None
}

/// No shaper on Linux yet, so runs of punctuation draw character by character.
pub fn rasterize_run(_text: &str, _font: &crate::glyphs::RunFont, _cell: (u32, u32), _baseline: u32) -> Option<(Vec<u8>, u32, u32)> {
    None
}
