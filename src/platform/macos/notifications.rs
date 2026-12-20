//! Banners through `UNUserNotificationCenter`, and sending their clicks back to the app.
//! Every `msg_send!` here uses a documented `UserNotifications` selector with its declared types.

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{ClassType, define_class, msg_send};
use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;
use crate::permission::Decision;

use super::{PROXY, class, ns_string};

static AUTH_REQUESTED: AtomicBool = AtomicBool::new(false);

const CATEGORY_PERMISSION: &str = "purr.permission";
const CATEGORY_PERMISSION_LONG: &str = "purr.permission.long";
const ACTION_ALLOW: &str = "purr.allow";
const ACTION_DENY: &str = "purr.deny";
/// The action of a click on the banner itself.
const ACTION_DEFAULT: &str = "com.apple.UNNotificationDefaultActionIdentifier";
const KEY_PANE: &str = "pane";
const KEY_REQUEST: &str = "request";
/// `UNNotificationActionOptionDestructive`.
const ACTION_DESTRUCTIVE: usize = 1 << 1;
/// `UNNotificationCategoryOptionCustomDismissAction`: a dismiss reaches the delegate.
const CATEGORY_DISMISS: usize = 1 << 0;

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
            // SAFETY: `response` is a UNNotificationResponse, which `read_response` reads with documented getters.
            let (action, pane, request) = unsafe { read_response(std::ptr::from_ref(response).cast_mut()) };
            handle_response(&action, pane, request);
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
    register_categories(center);
}

/// An autoreleased `NSArray` of `items`, built with `NSMutableArray`'s `array` and `addObject:`.
///
/// # Safety
/// Every pointer must be a valid Objective-C object, and an autorelease pool must be in place.
unsafe fn ns_array(items: &[*mut AnyObject]) -> *mut AnyObject {
    let Some(class) = class(c"NSMutableArray") else { return std::ptr::null_mut() };
    // SAFETY: `array` returns an empty mutable array; `addObject:` takes a non-nil object, which the caller guarantees.
    unsafe {
        let array: *mut AnyObject = msg_send![class, array];
        for item in items {
            let _: () = msg_send![array, addObject: *item];
        }
        array
    }
}

/// `UNNotificationAction` with `identifier`, `title` and `options`.
///
/// # Safety
/// Call with an autorelease pool in place.
unsafe fn make_action(identifier: &str, title: &str, options: usize) -> *mut AnyObject {
    let Some(class) = class(c"UNNotificationAction") else { return std::ptr::null_mut() };
    // SAFETY: `actionWithIdentifier:title:options:` takes two NSStrings and an
    // `UNNotificationActionOptions` (NSUInteger).
    unsafe { msg_send![class, actionWithIdentifier: ns_string(identifier), title: ns_string(title), options: options] }
}

/// `UNNotificationCategory` with `identifier` and `actions`, no intents, and the dismiss action reported.
///
/// # Safety
/// Call with an autorelease pool in place; `actions` are valid `UNNotificationAction`s.
unsafe fn make_category(identifier: &str, actions: &[*mut AnyObject]) -> *mut AnyObject {
    let Some(class) = class(c"UNNotificationCategory") else { return std::ptr::null_mut() };
    // SAFETY: `categoryWithIdentifier:actions:intentIdentifiers:options:` takes an NSString, two
    // NSArrays and an `UNNotificationCategoryOptions` (NSUInteger).
    unsafe {
        let actions = ns_array(actions);
        let intents = ns_array(&[]);
        msg_send![class, categoryWithIdentifier: ns_string(identifier), actions: actions, intentIdentifiers: intents, options: CATEGORY_DISMISS]
    }
}

/// Registers the banner categories: Allow and Deny, and Deny alone for long requests.
fn register_categories(center: *mut AnyObject) {
    let Some(set_class) = class(c"NSSet") else { return };
    // SAFETY: the helpers build documented UserNotifications objects; `setWithArray:` takes an
    // NSArray and `setNotificationCategories:` an NSSet of `UNNotificationCategory`.
    unsafe {
        let allow = make_action(ACTION_ALLOW, "Allow", 0);
        let deny = make_action(ACTION_DENY, "Deny", ACTION_DESTRUCTIVE);
        let full = make_category(CATEGORY_PERMISSION, &[allow, deny]);
        let long = make_category(CATEGORY_PERMISSION_LONG, &[deny]);
        let array = ns_array(&[full, long]);
        let set: *mut AnyObject = msg_send![set_class, setWithArray: array];
        let _: () = msg_send![center, setNotificationCategories: set];
    }
}

/// What differs between a plain banner and a permission banner.
struct Extra {
    pane: u64,
    identifier: String,
    /// The request id and the category of a permission banner.
    permission: Option<(u64, &'static str)>,
}

pub fn notify(title: &str, body: &str, pane: u64) {
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    deliver(title, body, &Extra { pane, identifier: format!("purr-{pane}-{millis}"), permission: None });
}

/// A banner with Allow and Deny buttons (Deny only when `allow` is false), identified by `request`.
/// `ids` is `(pane, request)`.
pub fn notify_permission(title: &str, body: &str, ids: (u64, u64), allow: bool) {
    let (pane, request) = ids;
    let category = if allow { CATEGORY_PERMISSION } else { CATEGORY_PERMISSION_LONG };
    deliver(title, body, &Extra { pane, identifier: permission_id(request), permission: Some((request, category)) });
}

fn permission_id(request: u64) -> String {
    format!("purr-perm-{request}")
}

/// Takes a permission banner off the screen and out of the queue.
pub fn withdraw_permission(request: u64) {
    if !notifications_available() {
        return;
    }
    let center = center();
    if center.is_null() {
        return;
    }
    // SAFETY: both selectors take an NSArray of NSString identifiers.
    unsafe {
        let ids = ns_array(&[ns_string(&permission_id(request))]);
        let _: () = msg_send![center, removeDeliveredNotificationsWithIdentifiers: ids];
        let _: () = msg_send![center, removePendingNotificationRequestsWithIdentifiers: ids];
    }
}

/// Builds the content, with the pane (and request) in `userInfo`, and hands the request to the center.
fn deliver(title: &str, body: &str, extra: &Extra) {
    if !notifications_available() {
        return;
    }
    let center = center();
    let (Some(content_class), Some(request_class), Some(dict_class), Some(number_class), Some(sound_class)) = (
        class(c"UNMutableNotificationContent"),
        class(c"UNNotificationRequest"),
        class(c"NSMutableDictionary"),
        class(c"NSNumber"),
        class(c"UNNotificationSound"),
    ) else {
        return;
    };
    if center.is_null() {
        return;
    }
    // SAFETY: each selector belongs to the class it is sent to and gets the argument types it
    // declares: NSStrings, NSNumbers in an NSMutableDictionary, blocks with the documented signatures.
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
        let info: *mut AnyObject = msg_send![dict_class, dictionary];
        let pane: *mut AnyObject = msg_send![number_class, numberWithUnsignedLongLong: extra.pane];
        let _: () = msg_send![info, setObject: pane, forKey: ns_string(KEY_PANE)];
        if let Some((request, category)) = extra.permission {
            let number: *mut AnyObject = msg_send![number_class, numberWithUnsignedLongLong: request];
            let _: () = msg_send![info, setObject: number, forKey: ns_string(KEY_REQUEST)];
            let _: () = msg_send![content, setCategoryIdentifier: ns_string(category)];
        }
        let _: () = msg_send![content, setUserInfo: info];
        let id = ns_string(&extra.identifier);
        let trigger: *mut AnyObject = std::ptr::null_mut();
        let request: *mut AnyObject = msg_send![request_class, requestWithIdentifier: id, content: content, trigger: trigger];
        let done = block2::RcBlock::new(|_error: *mut AnyObject| {});
        let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: &*done];
    }
}

/// A Rust copy of an `NSString`, or `None` for nil.
///
/// # Safety
/// `string` is nil or an `NSString`.
unsafe fn rust_string(string: *mut AnyObject) -> Option<String> {
    if string.is_null() {
        return None;
    }
    // SAFETY: `UTF8String` returns a NUL-terminated buffer owned by the string, or null.
    unsafe {
        let chars: *const std::ffi::c_char = msg_send![string, UTF8String];
        (!chars.is_null()).then(|| std::ffi::CStr::from_ptr(chars).to_string_lossy().into_owned())
    }
}

/// The unsigned number under `key` in `info`, or `None`.
///
/// # Safety
/// `info` is nil or an `NSDictionary`; a value under `key` is an `NSNumber`.
unsafe fn info_number(info: *mut AnyObject, key: &str) -> Option<u64> {
    if info.is_null() {
        return None;
    }
    // SAFETY: `objectForKey:` returns the object or nil; `unsignedLongLongValue` is an NSNumber getter.
    unsafe {
        let value: *mut AnyObject = msg_send![info, objectForKey: ns_string(key)];
        (!value.is_null()).then(|| msg_send![value, unsignedLongLongValue])
    }
}

/// The action's identifier and the "pane" and "request" numbers of a `UNNotificationResponse`.
///
/// # Safety
/// `response` is a `UNNotificationResponse`.
unsafe fn read_response(response: *mut AnyObject) -> (String, Option<u64>, Option<u64>) {
    // SAFETY: each step is a documented getter; `userInfo` holds the NSNumbers stored by `deliver`.
    unsafe {
        let action: *mut AnyObject = msg_send![response, actionIdentifier];
        let notification: *mut AnyObject = msg_send![response, notification];
        let request: *mut AnyObject = msg_send![notification, request];
        let content: *mut AnyObject = msg_send![request, content];
        let info: *mut AnyObject = msg_send![content, userInfo];
        (rust_string(action).unwrap_or_default(), info_number(info, KEY_PANE), info_number(info, KEY_REQUEST))
    }
}

/// The answer a banner action stands for; the default click and a dismiss decide nothing.
fn decision_for(action: &str) -> Option<Decision> {
    match action {
        ACTION_ALLOW => Some(Decision::Allow),
        ACTION_DENY => Some(Decision::Deny),
        _ => None,
    }
}

fn send_event(event: UserEvent) {
    if let Some(proxy) = PROXY.lock().ok().and_then(|p| p.clone()) {
        let _ = proxy.send_event(event);
    }
}

/// Sends what a click on a banner, or one of its buttons, means to the app.
fn handle_response(action: &str, pane: Option<u64>, request: Option<u64>) {
    if let Some(request) = request {
        send_event(UserEvent::PermissionAnswer(request, decision_for(action)));
    }
    if action == ACTION_DEFAULT
        && let Some(pane) = pane
    {
        send_event(UserEvent::NotificationClicked(pane));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_map_to_decisions() {
        assert_eq!(decision_for("purr.allow"), Some(Decision::Allow));
        assert_eq!(decision_for("purr.deny"), Some(Decision::Deny));
        assert_eq!(decision_for(ACTION_DEFAULT), None);
        assert_eq!(decision_for("com.apple.UNNotificationDismissActionIdentifier"), None);
    }

    #[test]
    fn permission_banners_have_their_own_identifier() {
        assert_eq!(permission_id(7), "purr-perm-7");
    }
}
