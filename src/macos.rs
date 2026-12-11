//! The bits of `AppKit` that winit doesn't expose: blur, alerts, sounds,
//! notifications and the menu bar.
//!
//! Everything here talks to Objective-C through `msg_send!`, which is unsafe
//! because the compiler can't check selectors or argument types. Each call
//! below uses a documented `AppKit` / `UserNotifications` selector with the
//! types it declares, and runs on the main thread unless noted.

use std::ffi::{CStr, CString, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, Sel};
use objc2::{ClassType, define_class, msg_send, sel};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::pane::UserEvent;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    // Private, but what kitty and Alacritty use for `background_blur`.
    fn CGSMainConnectionID() -> *mut c_void;
    fn CGSSetWindowBackgroundBlurRadius(connection: *mut c_void, window: isize, radius: i64) -> i32;
}

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// Where notification clicks and menu choices are sent.
static PROXY: Mutex<Option<EventLoopProxy<UserEvent>>> = Mutex::new(None);

fn class(name: &CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

/// An autoreleased `NSString` with the contents of `s` (NULs become spaces).
///
/// # Safety
/// Call with an autorelease pool in place, as on the main thread inside the event loop,
/// and don't keep the pointer past it.
unsafe fn ns_string(s: &str) -> *mut AnyObject {
    let Some(class) = class(c"NSString") else { return std::ptr::null_mut() };
    let c = CString::new(s.replace('\0', " ")).unwrap_or_default();
    // SAFETY: `stringWithUTF8String:` takes a NUL-terminated UTF-8 C string, which `c` is, and copies it.
    unsafe { msg_send![class, stringWithUTF8String: c.as_ptr()] }
}

/// `NSApplication.sharedApplication`, or null.
fn shared_app() -> *mut AnyObject {
    let Some(class) = class(c"NSApplication") else { return std::ptr::null_mut() };
    // SAFETY: `sharedApplication` takes no arguments and returns the app object.
    unsafe { msg_send![class, sharedApplication] }
}

// ---- windows and the app ------------------------------------------------

pub fn set_blur(window: &Window, radius: i32) {
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: `ns_view` is the live `NSView` winit created for this window; `window` and
    // `windowNumber` are plain getters, and the CGS call takes the connection and that number.
    unsafe {
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        let number: isize = msg_send![ns_window, windowNumber];
        CGSSetWindowBackgroundBlurRadius(CGSMainConnectionID(), number, i64::from(radius));
    }
}

pub fn hide_app() {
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
    if let Ok(mut child) = std::process::Command::new("/usr/bin/open").arg(url).spawn() {
        // Reap it so it doesn't linger as a zombie.
        std::thread::spawn(move || child.wait());
    }
}

/// Asks a yes/no question in a modal alert; true when `confirm` is chosen.
/// Return confirms and Escape cancels, as in any macOS alert.
pub fn ask(message: &str, detail: &str, confirm: &str) -> bool {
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
        let _: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: ns_string("Cancel")];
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

// ---- notifications ------------------------------------------------------

static AUTH_REQUESTED: AtomicBool = AtomicBool::new(false);

/// `UNNotificationPresentationOptionBanner | List | Sound`.
const PRESENT_ALL: usize = (1 << 4) | (1 << 3) | (1 << 1);
/// `UNAuthorizationOptionSound | Alert`.
const AUTH_OPTIONS: usize = (1 << 1) | (1 << 2);

/// `UNUserNotificationCenter` aborts the process in an app without a bundle,
/// so a plain `cargo run` binary gets no banners.
pub fn notifications_available() -> bool {
    let Some(class) = class(c"NSBundle") else { return false };
    // SAFETY: `mainBundle` and `bundleIdentifier` are getters returning an object or nil.
    unsafe {
        let bundle: *mut AnyObject = msg_send![class, mainBundle];
        if bundle.is_null() {
            return false;
        }
        let id: *mut AnyObject = msg_send![bundle, bundleIdentifier];
        !id.is_null()
    }
}

/// The notification center, or null. Only call after `notifications_available`.
fn center() -> *mut AnyObject {
    let Some(class) = class(c"UNUserNotificationCenter") else { return std::ptr::null_mut() };
    // SAFETY: `currentNotificationCenter` takes no arguments; the bundle check has been made.
    unsafe { msg_send![class, currentNotificationCenter] }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PurrNotificationDelegate"]
    struct NotificationDelegate;

    impl NotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &AnyObject, _notification: &AnyObject, handler: &block2::DynBlock<dyn Fn(usize)>) {
            handler.call((PRESENT_ALL,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &AnyObject, response: &AnyObject, handler: &block2::DynBlock<dyn Fn()>) {
            // SAFETY: `response` is a UNNotificationResponse; each step is a documented getter, and
            // `userInfo` holds the NSNumber that `notify` stored under "pane".
            unsafe {
                let notification: *mut AnyObject = msg_send![response, notification];
                let request: *mut AnyObject = msg_send![notification, request];
                let content: *mut AnyObject = msg_send![request, content];
                let info: *mut AnyObject = msg_send![content, userInfo];
                if !info.is_null() {
                    let value: *mut AnyObject = msg_send![info, objectForKey: ns_string("pane")];
                    if !value.is_null() {
                        let pane: u64 = msg_send![value, unsignedLongLongValue];
                        if let Some(proxy) = PROXY.lock().ok().and_then(|p| p.clone()) {
                            let _ = proxy.send_event(UserEvent::NotificationClicked(pane));
                        }
                    }
                }
            }
            handler.call(());
        }
    }
);

pub fn init_notifications(proxy: EventLoopProxy<UserEvent>) {
    if !notifications_available() {
        return;
    }
    if let Ok(mut slot) = PROXY.lock() {
        *slot = Some(proxy);
    }
    let center = center();
    if center.is_null() {
        return;
    }
    // SAFETY: `setDelegate:` takes an object implementing the delegate methods defined above.
    unsafe {
        let delegate: Retained<AnyObject> = msg_send![NotificationDelegate::class(), new];
        let _: () = msg_send![center, setDelegate: &*delegate];
        // The center only keeps a weak reference, so the delegate lives for the whole run.
        std::mem::forget(delegate);
    }
}

pub fn notify(title: &str, body: &str, pane: u64) {
    if !notifications_available() {
        return;
    }
    let center = center();
    let (Some(content_class), Some(request_class), Some(dict_class), Some(number_class), Some(sound_class)) = (
        class(c"UNMutableNotificationContent"),
        class(c"UNNotificationRequest"),
        class(c"NSDictionary"),
        class(c"NSNumber"),
        class(c"UNNotificationSound"),
    ) else {
        return;
    };
    if center.is_null() {
        return;
    }
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    // SAFETY: each selector belongs to the class it is sent to and gets the argument types it
    // declares: NSStrings, an NSNumber in an NSDictionary, blocks with the documented signatures.
    unsafe {
        if !AUTH_REQUESTED.swap(true, Ordering::Relaxed) {
            let done = block2::RcBlock::new(|_granted: Bool, _error: *mut AnyObject| {});
            let _: () = msg_send![center, requestAuthorizationWithOptions: AUTH_OPTIONS, completionHandler: &*done];
        }
        let content: Retained<AnyObject> = msg_send![content_class, new];
        let content = &*content;
        let _: () = msg_send![content, setTitle: ns_string(title)];
        let _: () = msg_send![content, setBody: ns_string(body)];
        let sound: *mut AnyObject = msg_send![sound_class, defaultSound];
        let _: () = msg_send![content, setSound: sound];
        let number: *mut AnyObject = msg_send![number_class, numberWithUnsignedLongLong: pane];
        let info: *mut AnyObject = msg_send![dict_class, dictionaryWithObject: number, forKey: ns_string("pane")];
        let _: () = msg_send![content, setUserInfo: info];
        let id = ns_string(&format!("purr-{pane}-{millis}"));
        let trigger: *mut AnyObject = std::ptr::null_mut();
        let request: *mut AnyObject = msg_send![request_class, requestWithIdentifier: id, content: content, trigger: trigger];
        let done = block2::RcBlock::new(|_error: *mut AnyObject| {});
        let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: &*done];
    }
}

// ---- menu bar -----------------------------------------------------------

/// `NSEventModifierFlags` for key equivalents.
pub const SHIFT: usize = 1 << 17;
pub const CTRL: usize = 1 << 18;
pub const ALT: usize = 1 << 19;
pub const CMD: usize = 1 << 20;

/// One menu entry. Items with a tag call back into purr; items with a selector are `AppKit`'s own.
pub enum MenuEntry {
    Item { title: String, tag: Option<usize>, selector: Option<&'static CStr>, key: &'static str, mods: usize },
    Separator,
    Submenu { title: String, entries: Vec<MenuEntry> },
}

/// What macOS should know a top-level menu is for.
#[derive(Clone, Copy, PartialEq)]
pub enum MenuRole {
    /// The first menu, titled with the app's name.
    App,
    Plain,
    /// macOS lists the open windows at its end.
    Windows,
    /// macOS adds its search field.
    Help,
}

/// The menu items that carry a checkmark, by tag, as raw `NSMenuItem` pointers.
/// Only touched on the main thread; the menu bar keeps the items alive.
static CHECKABLE: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PurrMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(menuItem:))]
        fn menu_item(&self, sender: &AnyObject) {
            // SAFETY: the sender of `menuItem:` is an NSMenuItem, whose `tag` is an NSInteger.
            let tag: isize = unsafe { msg_send![sender, tag] };
            if let Some(proxy) = PROXY.lock().ok().and_then(|p| p.clone()) {
                let _ = proxy.send_event(UserEvent::Menu(tag.cast_unsigned()));
            }
        }
    }
);

/// Builds an `NSMenu` from `entries`, recording the items whose tag is in `checkable`.
///
/// # Safety
/// Main thread only, and `target` must be a `MenuTarget` that outlives the menu.
unsafe fn build_menu(title: &str, entries: &[MenuEntry], target: &AnyObject, checkable: &[usize]) -> Retained<AnyObject> {
    let menu_class = class(c"NSMenu").expect("NSMenu");
    let item_class = class(c"NSMenuItem").expect("NSMenuItem");
    // SAFETY: NSMenu and NSMenuItem setters with the types they declare; `target` answers `menuItem:`.
    unsafe {
        let menu: Retained<AnyObject> = msg_send![menu_class, new];
        let _: () = msg_send![&*menu, setTitle: ns_string(title)];
        for entry in entries {
            match entry {
                MenuEntry::Separator => {
                    let sep: *mut AnyObject = msg_send![item_class, separatorItem];
                    let _: () = msg_send![&*menu, addItem: sep];
                }
                MenuEntry::Submenu { title, entries } => {
                    let item: Retained<AnyObject> = msg_send![item_class, new];
                    let _: () = msg_send![&*item, setTitle: ns_string(title)];
                    let sub = build_menu(title, entries, target, checkable);
                    let _: () = msg_send![&*item, setSubmenu: &*sub];
                    let _: () = msg_send![&*menu, addItem: &*item];
                }
                MenuEntry::Item { title, tag, selector, key, mods } => {
                    let item: Retained<AnyObject> = msg_send![item_class, new];
                    let _: () = msg_send![&*item, setTitle: ns_string(title)];
                    if let Some(tag) = tag {
                        let _: () = msg_send![&*item, setAction: sel!(menuItem:)];
                        let _: () = msg_send![&*item, setTarget: target];
                        let _: () = msg_send![&*item, setTag: tag.cast_signed()];
                        if checkable.contains(tag)
                            && let Ok(mut list) = CHECKABLE.lock()
                        {
                            list.push((*tag, Retained::as_ptr(&item) as usize));
                        }
                    } else if let Some(sel) = selector {
                        let _: () = msg_send![&*item, setAction: Sel::register(sel)];
                    }
                    if !key.is_empty() {
                        let _: () = msg_send![&*item, setKeyEquivalent: ns_string(key)];
                        let _: () = msg_send![&*item, setKeyEquivalentModifierMask: *mods];
                    }
                    let _: () = msg_send![&*menu, addItem: &*item];
                }
            }
        }
        menu
    }
}

/// Replaces the menu bar. `checkable` are the tags whose checkmark `set_menu_checked` sets.
/// Clicks come back as `UserEvent::Menu(tag)`. Main thread only.
pub fn install_menu(menus: &[(String, Vec<MenuEntry>, MenuRole)], checkable: &[usize], proxy: EventLoopProxy<UserEvent>) {
    if let Ok(mut slot) = PROXY.lock() {
        slot.get_or_insert(proxy);
    }
    let (Some(menu_class), Some(item_class)) = (class(c"NSMenu"), class(c"NSMenuItem")) else { return };
    let app = shared_app();
    if app.is_null() {
        return;
    }
    // SAFETY: main thread (documented above); NSApplication menu setters take NSMenus, and the
    // target is leaked so it outlives the menus that point at it.
    unsafe {
        // Lives as long as the app: menu items only keep a weak reference to their target.
        let target: Retained<AnyObject> = msg_send![MenuTarget::class(), new];
        let bar: Retained<AnyObject> = msg_send![menu_class, new];
        for (title, entries, role) in menus {
            let menu = build_menu(title, entries, &target, checkable);
            let item: Retained<AnyObject> = msg_send![item_class, new];
            let _: () = msg_send![&*item, setSubmenu: &*menu];
            let _: () = msg_send![&*bar, addItem: &*item];
            match role {
                MenuRole::Windows => {
                    let _: () = msg_send![app, setWindowsMenu: &*menu];
                }
                MenuRole::Help => {
                    let _: () = msg_send![app, setHelpMenu: &*menu];
                }
                MenuRole::App | MenuRole::Plain => {}
            }
        }
        let _: () = msg_send![app, setMainMenu: &*bar];
        std::mem::forget(target);
    }
}

/// Sets the checkmark of the item with `tag`. Main thread only.
pub fn set_menu_checked(tag: usize, on: bool) {
    let Ok(list) = CHECKABLE.lock() else { return };
    for &(_, ptr) in list.iter().filter(|(t, _)| *t == tag) {
        let item = ptr as *mut AnyObject;
        // SAFETY: `ptr` is an NSMenuItem recorded by `build_menu`, kept alive by the menu bar;
        // `setState:` takes an NSControlStateValue (NSInteger).
        unsafe {
            let _: () = msg_send![item, setState: isize::from(on)];
        }
    }
}
