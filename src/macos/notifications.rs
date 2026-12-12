//! Banners through `UNUserNotificationCenter`, and sending their clicks back to the app.
//! Every `msg_send!` here uses a documented `UserNotifications` selector with its declared types.

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{ClassType, define_class, msg_send};
use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;

use super::{PROXY, class, ns_string};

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
