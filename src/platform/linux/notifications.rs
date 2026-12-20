//! Desktop notifications over D-Bus (freedesktop), with a click that jumps to the pane.

use std::sync::Mutex;

use winit::event_loop::EventLoopProxy;

use crate::pane::UserEvent;

static PROXY: Mutex<Option<EventLoopProxy<UserEvent>>> = Mutex::new(None);

/// Keeps the proxy that click events go through.
pub fn init_notifications(proxy: EventLoopProxy<UserEvent>) {
    if let Ok(mut slot) = PROXY.lock() {
        *slot = Some(proxy);
    }
}

/// Shows a desktop notification; clicking it focuses `pane`. Failures are ignored.
pub fn notify(title: &str, body: &str, pane: u64) {
    let title = sanitize(title);
    let body = sanitize(body);
    // `show` talks to D-Bus and can block, so it runs off the UI thread.
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new().appname("purr").summary(&title).body(&body).action("default", "Show").show();
        if let Ok(handle) = shown {
            handle.wait_for_action(|action| {
                if action == "default"
                    && let Ok(slot) = PROXY.lock()
                    && let Some(proxy) = slot.as_ref()
                {
                    let _ = proxy.send_event(UserEvent::NotificationClicked(pane));
                }
            });
        }
    });
}

/// Allow/Deny banners aren't built on Linux yet, so permission requests are never shown.
pub fn notifications_available() -> bool {
    false
}

/// No actionable banners on Linux yet.
pub fn notify_permission(_title: &str, _body: &str, _ids: (u64, u64), _allow: bool) {}

/// No actionable banners on Linux yet.
pub fn withdraw_permission(_request: u64) {}

/// Control characters become spaces, and markup characters are escaped: servers may render the body as
/// markup and terminal titles are untrusted.
fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    #[test]
    fn control_characters_become_spaces() {
        assert_eq!(sanitize("a\x1b[31m\nb\u{7}"), "a [31m b ");
    }

    #[test]
    fn markup_is_escaped() {
        assert_eq!(sanitize("<b>x & y</b>"), "&lt;b&gt;x &amp; y&lt;/b&gt;");
    }
}
