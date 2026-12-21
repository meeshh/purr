//! The quick terminal's `AppKit` and Carbon calls: the global hotkey, finding the screen under the
//! mouse, and sliding a borderless window in and out. Each `msg_send!` uses a documented selector
//! with the types it declares, and everything runs on the main thread.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use winit::window::Window;

use super::{class, ns_window, shared_app};
use crate::pane::UserEvent;
use crate::quick_terminal::{Frame, HotKey, SLIDE_SECS, pick_screen};

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        n: u32,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> i32;
}

/// `'keyb'`.
const CLASS_KEYBOARD: u32 = 0x6B65_7962;
/// `kEventHotKeyPressed`.
const KIND_HOTKEY_PRESSED: u32 = 5;
/// `'purr'`.
const SIGNATURE: u32 = 0x7075_7272;

static HANDLER_INSTALLED: AtomicBool = AtomicBool::new(false);
/// The registered hotkey, kept for the app's lifetime.
static HOTKEY_REF: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Bumped by every slide in, so a slide out that finishes late doesn't hide a window shown since.
static GENERATION: AtomicU64 = AtomicU64::new(0);

extern "C" fn on_hotkey(_next: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    // Never panics: a poisoned lock or a closed loop just drops the press.
    if let Some(proxy) = super::PROXY.lock().ok().and_then(|p| p.clone()) {
        let _ = proxy.send_event(UserEvent::QuickTerminal);
    }
    0
}

/// Registers `key` as a system-wide hotkey. Main thread only; false when macOS refuses it.
pub fn register_hotkey(key: HotKey) -> bool {
    let spec = EventTypeSpec { event_class: CLASS_KEYBOARD, event_kind: KIND_HOTKEY_PRESSED };
    // SAFETY: the Carbon calls take the declared types; `spec` outlives the call (Carbon copies it),
    // `on_hotkey` has the `EventHandlerProcPtr` signature, and the out pointers are valid locals.
    let status = unsafe {
        let target = GetApplicationEventTarget();
        if !HANDLER_INSTALLED.swap(true, Ordering::SeqCst) {
            let mut handler_ref: *mut c_void = std::ptr::null_mut();
            InstallEventHandler(target, on_hotkey, 1, &raw const spec, std::ptr::null_mut(), &raw mut handler_ref);
        }
        let mut hotkey_ref: *mut c_void = std::ptr::null_mut();
        let id = EventHotKeyID { signature: SIGNATURE, id: 1 };
        let status = RegisterEventHotKey(key.key_code, key.modifiers, id, target, 0, &raw mut hotkey_ref);
        if status == 0 {
            HOTKEY_REF.store(hotkey_ref, Ordering::SeqCst);
        }
        status
    };
    if status != 0 {
        eprintln!("[purr] could not register the quick terminal key (status {status})");
    }
    status == 0
}

fn to_frame(r: NSRect) -> Frame {
    Frame { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height }
}

fn to_rect(f: Frame) -> NSRect {
    NSRect::new(NSPoint::new(f.x, f.y), NSSize::new(f.w, f.h))
}

/// The visible frame of the screen under the mouse (the first screen if none is).
pub fn mouse_screen() -> Option<Frame> {
    let event = class(c"NSEvent")?;
    let screen_class = class(c"NSScreen")?;
    // SAFETY: `mouseLocation` returns an NSPoint; `screens` an NSArray whose `count` is an NSUInteger and
    // whose `objectAtIndex:` (index < count) returns an NSScreen; `frame` and `visibleFrame` return NSRect.
    let screens = unsafe {
        let mouse: NSPoint = msg_send![event, mouseLocation];
        let array: *mut AnyObject = msg_send![screen_class, screens];
        if array.is_null() {
            return None;
        }
        let count: usize = msg_send![array, count];
        let mut screens = Vec::with_capacity(count);
        for i in 0..count {
            let screen: *mut AnyObject = msg_send![array, objectAtIndex: i];
            let full: NSRect = msg_send![screen, frame];
            let visible: NSRect = msg_send![screen, visibleFrame];
            screens.push((to_frame(full), to_frame(visible)));
        }
        (mouse, screens)
    };
    pick_screen((screens.0.x, screens.0.y), &screens.1)
}

/// Whether the user asked macOS to reduce motion.
pub fn reduce_motion() -> bool {
    let Some(workspace) = class(c"NSWorkspace") else { return false };
    // SAFETY: `sharedWorkspace` returns the singleton; `accessibilityDisplayShouldReduceMotion` is a BOOL getter.
    let reduce: Bool = unsafe {
        let shared: *mut AnyObject = msg_send![workspace, sharedWorkspace];
        msg_send![shared, accessibilityDisplayShouldReduceMotion]
    };
    reduce.as_bool()
}

/// Makes the window float over full-screen apps and every Space, and stay when purr deactivates.
pub fn prepare_quick_window(window: &Window) {
    /// `canJoinAllSpaces | transient | fullScreenAuxiliary`.
    const BEHAVIOR: usize = (1 << 0) | (1 << 6) | (1 << 8);
    let win = ns_window(window);
    if win.is_null() {
        return;
    }
    // SAFETY: `win` is the live NSWindow; these setters take an NSUInteger or a BOOL.
    unsafe {
        let _: () = msg_send![win, setCollectionBehavior: BEHAVIOR];
        let _: () = msg_send![win, setHidesOnDeactivate: Bool::NO];
        let _: () = msg_send![win, setExcludedFromWindowsMenu: Bool::YES];
    }
}

/// Moves the window to `to` with `AppKit`'s animator, or at once.
fn move_to(win: *mut AnyObject, to: Frame, animate: bool, done: RcBlock<dyn Fn()>) {
    if !animate {
        // SAFETY: `setFrame:display:` takes an NSRect and a BOOL; `win` is a live NSWindow.
        unsafe {
            let _: () = msg_send![win, setFrame: to_rect(to), display: Bool::YES];
        }
        done.call(());
        return;
    }
    let Some(context) = class(c"NSAnimationContext") else { return done.call(()) };
    // The window outlives the animation through this retain.
    // SAFETY: `win` is a live NSWindow, and `retain` balances with the release when the block is dropped.
    let Some(held) = (unsafe { Retained::retain(win) }) else { return };
    let step = RcBlock::new(move |ctx: *mut AnyObject| {
        // SAFETY: `ctx` is the NSAnimationContext AppKit passes in; `setDuration:` takes an NSTimeInterval,
        // `animator` returns a proxy that accepts the window's setters, `setFrame:display:` an NSRect and a BOOL.
        unsafe {
            let _: () = msg_send![ctx, setDuration: SLIDE_SECS];
            let proxy: *mut AnyObject = msg_send![&*held, animator];
            let _: () = msg_send![proxy, setFrame: to_rect(to), display: Bool::YES];
        }
    });
    // SAFETY: `runAnimationGroup:completionHandler:` takes a block with one object argument and a void block;
    // AppKit copies both, so they may be dropped after the call.
    unsafe {
        let _: () = msg_send![context, runAnimationGroup: &*step, completionHandler: &*done];
    }
}

/// Puts the window at `from`, shows it, takes focus and slides it to `to`.
pub fn slide_in(window: &Window, from: Frame, to: Frame, animate: bool) {
    let win = ns_window(window);
    if win.is_null() {
        return;
    }
    GENERATION.fetch_add(1, Ordering::SeqCst);
    let app = shared_app();
    // SAFETY: `win` is a live NSWindow; `setFrame:display:` takes an NSRect and a BOOL, `makeKeyAndOrderFront:`
    // an optional sender, and `activateIgnoringOtherApps:` a BOOL (`app` is checked for null).
    unsafe {
        let _: () = msg_send![win, setFrame: to_rect(from), display: Bool::YES];
        let _: () = msg_send![win, makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()];
        if !app.is_null() {
            let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
        }
    }
    move_to(win, to, animate, RcBlock::new(|| {}));
}

/// Slides the window to `to`, then hides it unless it was shown again in the meantime.
pub fn slide_out(window: &Window, to: Frame, animate: bool) {
    let win = ns_window(window);
    if win.is_null() {
        return;
    }
    let generation = GENERATION.load(Ordering::SeqCst);
    // SAFETY: `win` is a live NSWindow; the retain is released when the block is dropped.
    let Some(held) = (unsafe { Retained::retain(win) }) else { return };
    let done = RcBlock::new(move || {
        if GENERATION.load(Ordering::SeqCst) == generation {
            // SAFETY: `orderOut:` takes an optional sender; `held` is a live NSWindow.
            unsafe {
                let _: () = msg_send![&*held, orderOut: std::ptr::null_mut::<AnyObject>()];
            }
        }
    });
    move_to(win, to, animate, done);
}

/// The app that was in front before the quick terminal took focus.
pub struct PreviousApp(Retained<AnyObject>);

impl PreviousApp {
    /// Brings that app back to the front.
    pub fn activate(self) {
        // SAFETY: `activateWithOptions:` takes an NSApplicationActivationOptions (NSUInteger); 0 is none.
        unsafe {
            let _: Bool = msg_send![&*self.0, activateWithOptions: 0usize];
        }
    }
}

/// The frontmost app, unless that is purr.
pub fn frontmost_other_app() -> Option<PreviousApp> {
    let workspace = class(c"NSWorkspace")?;
    // SAFETY: `sharedWorkspace` returns the singleton; `frontmostApplication` an NSRunningApplication or nil,
    // whose `processIdentifier` is a pid_t.
    unsafe {
        let shared: *mut AnyObject = msg_send![workspace, sharedWorkspace];
        let app: *mut AnyObject = msg_send![shared, frontmostApplication];
        if app.is_null() {
            return None;
        }
        let pid: i32 = msg_send![app, processIdentifier];
        if u32::try_from(pid).is_ok_and(|p| p == std::process::id()) {
            return None;
        }
        Retained::retain(app).map(PreviousApp)
    }
}
