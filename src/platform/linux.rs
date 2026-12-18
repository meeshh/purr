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

/// No notifications on Linux yet.
pub fn init_notifications(_proxy: EventLoopProxy<UserEvent>) {}

/// No notifications on Linux yet.
pub fn notify(_title: &str, _body: &str, _pane: u64) {}

/// No sounds on Linux yet.
pub fn play_sound(_name: &str) {}

/// No background blur on Linux yet.
pub fn set_blur(_window: &Window, _radius: i32) {}

/// There is no app-level hide on Linux.
pub fn hide_app() {}

/// Always true: the caller also checks winit's focus.
pub fn app_is_active() -> bool {
    true
}

/// No dialogs on Linux yet; answers no.
pub fn ask(_message: &str, _detail: &str, _confirm: &str) -> bool {
    false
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

/// Nothing to set up on Linux yet.
pub fn configure_event_loop(_builder: &mut EventLoopBuilder<UserEvent>) {}

/// Sets the Wayland app ID and the X11 class to "purr".
pub fn window_attributes(attrs: WindowAttributes) -> WindowAttributes {
    let attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, "purr", "purr");
    winit::platform::x11::WindowAttributesExtX11::with_name(attrs, "purr", "purr")
}
