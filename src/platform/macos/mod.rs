//! The bits of `AppKit` that winit doesn't expose: blur, alerts and sounds here, notifications in
//! `notifications.rs` and the menu bar in `menu_bar.rs`.
//!
//! Everything here talks to Objective-C through `msg_send!`, which is unsafe
//! because the compiler can't check selectors or argument types. Each call
//! below uses a documented `AppKit` / `UserNotifications` selector with the
//! types it declares, and runs on the main thread unless noted.

mod emoji;
mod ligatures;
mod menu_bar;
mod mic;
mod notifications;
mod quick;

pub use emoji::rasterize_cluster;
pub use ligatures::rasterize_run;
pub use menu_bar::{install_menu, set_menu_checked};
pub use mic::mic_pids;
pub use notifications::{init_notifications, notifications_available, notify, notify_permission, withdraw_permission};
pub use quick::{
    PreviousApp, frontmost_other_app, mouse_screen, prepare_quick_window, reduce_motion, register_hotkey, slide_in, slide_out,
};

use std::ffi::{CStr, CString, OsStr, c_void};
use std::sync::Mutex;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::event_loop::{EventLoopBuilder, EventLoopProxy};
use winit::platform::macos::{EventLoopBuilderExtMacOS, WindowAttributesExtMacOS};
use winit::window::{Window, WindowAttributes};

use crate::pane::UserEvent;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    // Private, but what kitty and Alacritty use for `background_blur`.
    fn CGSMainConnectionID() -> *mut c_void;
    fn CGSSetWindowBackgroundBlurRadius(connection: *mut c_void, window: isize, radius: i64) -> i32;
}

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn EnableSecureEventInput() -> i32;
    fn DisableSecureEventInput() -> i32;
}

/// Secure event input through Carbon.
pub struct Carbon;

impl crate::secure_input::Backend for Carbon {
    fn enable(&mut self) {
        // SAFETY: takes no arguments; the system counts calls, and `SecureInput` keeps them balanced.
        unsafe { EnableSecureEventInput() };
    }

    fn disable(&mut self) {
        // SAFETY: as in `enable`.
        unsafe { DisableSecureEventInput() };
    }
}

/// Where notification clicks and menu choices are sent.
pub(super) static PROXY: Mutex<Option<EventLoopProxy<UserEvent>>> = Mutex::new(None);

pub(super) fn class(name: &CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

/// An autoreleased `NSString` with the contents of `s` (NULs become spaces).
///
/// # Safety
/// Call with an autorelease pool in place, as on the main thread inside the event loop,
/// and don't keep the pointer past it.
pub(super) unsafe fn ns_string(s: &str) -> *mut AnyObject {
    let Some(class) = class(c"NSString") else { return std::ptr::null_mut() };
    let c = CString::new(s.replace('\0', " ")).unwrap_or_default();
    // SAFETY: `stringWithUTF8String:` takes a NUL-terminated UTF-8 C string, which `c` is, and copies it.
    unsafe { msg_send![class, stringWithUTF8String: c.as_ptr()] }
}

/// `NSApplication.sharedApplication`, or null.
pub(super) fn shared_app() -> *mut AnyObject {
    let Some(class) = class(c"NSApplication") else { return std::ptr::null_mut() };
    // SAFETY: `sharedApplication` takes no arguments and returns the app object.
    unsafe { msg_send![class, sharedApplication] }
}

// ---- windows and the app ------------------------------------------------

/// Turns off winit's default menu, since purr installs its own once the app is running (menu.rs).
pub fn configure_event_loop(builder: &mut EventLoopBuilder<UserEvent>) {
    builder.with_default_menu(false);
    // Debug builds: `PURR_BACKGROUND=1` starts without taking focus, so a test run can't
    // catch keystrokes meant for another app.
    #[cfg(debug_assertions)]
    if std::env::var_os("PURR_BACKGROUND").is_some() {
        builder.with_activate_ignoring_other_apps(false);
    }
}

/// Hides the title bar's look but keeps the window movable and resizable.
pub fn window_attributes(attrs: WindowAttributes) -> WindowAttributes {
    attrs
        // kitty's `hide_window_decorations yes`, but still movable and resizable.
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_titlebar_buttons_hidden(true)
        .with_fullsize_content_view(true)
}

/// The `NSWindow` behind a winit window, or null when unavailable.
pub(super) fn ns_window(window: &Window) -> *mut AnyObject {
    let Ok(handle) = window.window_handle() else { return std::ptr::null_mut() };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return std::ptr::null_mut() };
    // SAFETY: `ns_view` is the live `NSView` winit created for this window; `window` is a plain getter.
    unsafe {
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        msg_send![view, window]
    }
}

pub fn set_blur(window: &Window, radius: i32) {
    let ns_window = ns_window(window);
    if ns_window.is_null() {
        return;
    }
    // SAFETY: `ns_window` is the live `NSWindow`; `windowNumber` is a plain getter, and the CGS call
    // takes the connection and that number.
    unsafe {
        let number: isize = msg_send![ns_window, windowNumber];
        CGSSetWindowBackgroundBlurRadius(CGSMainConnectionID(), number, i64::from(radius));
    }
}

pub fn hide_app(_window: &winit::window::Window) {
    let app = shared_app();
    if !app.is_null() {
        // SAFETY: `hide:` takes an optional sender object; nil is allowed.
        unsafe {
            let _: () = msg_send![app, hide: std::ptr::null_mut::<AnyObject>()];
        }
    }
}

pub fn app_is_active() -> bool {
    let app = shared_app();
    if app.is_null() {
        return false;
    }
    // SAFETY: `isActive` is a BOOL getter on NSApplication.
    let active: Bool = unsafe { msg_send![app, isActive] };
    active.as_bool()
}

/// Opens a web or mail link with the default app. Anything else is refused,
/// so `open` never sees a flag, a file path or a `file://` link.
pub fn open_url(url: &str) {
    if !crate::input::URL_SCHEMES.iter().any(|s| url.starts_with(s)) {
        return;
    }
    spawn_open(&[OsStr::new(url)]);
}

/// Opens an allowed link: web and mail links with the default app, a local file with its
/// default app or, for `reveal`, selected in Finder.
pub fn open_link(target: &crate::links::Target) {
    match target {
        crate::links::Target::Web(url) => open_url(url),
        crate::links::Target::File { path, reveal } => {
            assert!(path.is_absolute(), "file links are opened by absolute path only");
            if *reveal {
                spawn_open(&[OsStr::new("-R"), path.as_os_str()]);
            } else {
                spawn_open(&[path.as_os_str()]);
            }
        }
    }
}

fn spawn_open(args: &[&OsStr]) {
    if let Ok(mut child) = std::process::Command::new("/usr/bin/open").args(args).spawn() {
        // Reap it so it doesn't linger as a zombie.
        std::thread::spawn(move || child.wait());
    }
}

/// Asks a yes/no question in a modal alert; true when `confirm` is chosen, false for `cancel`.
/// Return confirms and Escape cancels, as in any macOS alert.
pub fn ask_with(message: &str, detail: &str, confirm: &str, cancel: &str) -> bool {
    /// `NSAlertFirstButtonReturn`.
    const FIRST_BUTTON: isize = 1000;
    let Some(class) = class(c"NSAlert") else { return false };
    // SAFETY: NSAlert setters take NSStrings, `addButtonWithTitle:` returns the new button,
    // and `runModal` returns an NSModalResponse (NSInteger). Callers run on the main thread.
    unsafe {
        let alert: Retained<AnyObject> = msg_send![class, new];
        let _: () = msg_send![&*alert, setMessageText: ns_string(message)];
        let _: () = msg_send![&*alert, setInformativeText: ns_string(detail)];
        let _: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: ns_string(confirm)];
        let _: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: ns_string(cancel)];
        let answer: isize = msg_send![&*alert, runModal];
        answer == FIRST_BUTTON
    }
}

pub fn play_sound(name: &str) {
    let Some(class) = class(c"NSSound") else { return };
    // SAFETY: `soundNamed:` takes an NSString and returns a sound or nil; `play` returns a BOOL.
    unsafe {
        let sound: *mut AnyObject = msg_send![class, soundNamed: ns_string(name)];
        if !sound.is_null() {
            let _: Bool = msg_send![sound, play];
        }
    }
}
