//! The native menu bar: building `NSMenu`s from purr's entries and sending choices back to the app.
//! Every `msg_send!` here uses a documented `AppKit` selector with its declared types, on the main thread.

use std::ffi::CStr;
use std::sync::Mutex;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{ClassType, define_class, msg_send, sel};
use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;

use super::{PROXY, class, ns_string, shared_app};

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
