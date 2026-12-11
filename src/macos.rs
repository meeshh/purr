//! The bits of AppKit that winit doesn't expose.

use std::ffi::c_void;

use objc2::msg_send;
use objc2::runtime::AnyObject;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    // Private, but what kitty and Alacritty use for `background_blur`.
    fn CGSMainConnectionID() -> *mut c_void;
    fn CGSSetWindowBackgroundBlurRadius(connection: *mut c_void, window: isize, radius: i64) -> i32;
}

pub fn set_blur(window: &Window, radius: i32) {
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    unsafe {
        let view = handle.ns_view.as_ptr() as *mut AnyObject;
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        let number: isize = msg_send![ns_window, windowNumber];
        CGSSetWindowBackgroundBlurRadius(CGSMainConnectionID(), number, radius as i64);
    }
}

pub fn hide_app() {
    unsafe {
        let Some(class) = objc2::runtime::AnyClass::get(c"NSApplication") else { return };
        let app: *mut AnyObject = msg_send![class, sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, hide: std::ptr::null_mut::<AnyObject>()];
        }
    }
}

/// Opens a URL with the default app. Only text starting with a URL scheme
/// reaches here (see `input::url_at`), never something `open` reads as a flag.
pub fn open_url(url: &str) {
    let _ = std::process::Command::new("/usr/bin/open").arg(url).spawn();
}

// ---- sound and notifications ----

use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use objc2::runtime::{AnyClass, Bool, NSObject};
use objc2::rc::Retained;
use objc2::{define_class, ClassType};
use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

static PROXY: Mutex<Option<EventLoopProxy<UserEvent>>> = Mutex::new(None);
static AUTH_REQUESTED: AtomicBool = AtomicBool::new(false);

/// `UNNotificationPresentationOptionBanner | List | Sound`.
const PRESENT_ALL: usize = (1 << 4) | (1 << 3) | (1 << 1);
/// `UNAuthorizationOptionSound | Alert`.
const AUTH_OPTIONS: usize = (1 << 1) | (1 << 2);

unsafe fn class(name: &std::ffi::CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

unsafe fn ns_string(s: &str) -> *mut AnyObject {
    let Some(class) = class(c"NSString") else { return std::ptr::null_mut() };
    let c = CString::new(s.replace('\0', " ")).unwrap_or_default();
    msg_send![class, stringWithUTF8String: c.as_ptr()]
}

pub fn play_sound(name: &str) {
    unsafe {
        let Some(class) = class(c"NSSound") else { return };
        let sound: *mut AnyObject = msg_send![class, soundNamed: ns_string(name)];
        if !sound.is_null() {
            let _: Bool = msg_send![sound, play];
        }
    }
}

pub fn app_is_active() -> bool {
    unsafe {
        let Some(class) = class(c"NSApplication") else { return false };
        let app: *mut AnyObject = msg_send![class, sharedApplication];
        if app.is_null() {
            return false;
        }
        let active: Bool = msg_send![app, isActive];
        active.as_bool()
    }
}

/// UNUserNotificationCenter aborts the process in an app without a bundle,
/// so a plain `cargo run` binary gets no banners.
pub fn notifications_available() -> bool {
    unsafe {
        let Some(class) = class(c"NSBundle") else { return false };
        let bundle: *mut AnyObject = msg_send![class, mainBundle];
        if bundle.is_null() {
            return false;
        }
        let id: *mut AnyObject = msg_send![bundle, bundleIdentifier];
        !id.is_null()
    }
}

unsafe fn center() -> *mut AnyObject {
    let Some(class) = class(c"UNUserNotificationCenter") else { return std::ptr::null_mut() };
    msg_send![class, currentNotificationCenter]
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
    unsafe {
        let center = center();
        if center.is_null() {
            return;
        }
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
    unsafe {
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
        let id = ns_string(&format!("purr-{pane}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
        let trigger: *mut AnyObject = std::ptr::null_mut();
        let request: *mut AnyObject = msg_send![request_class, requestWithIdentifier: id, content: content, trigger: trigger];
        let done = block2::RcBlock::new(|_error: *mut AnyObject| {});
        let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: &*done];
    }
}
