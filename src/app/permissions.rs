//! Claude Code permission requests: a banner with Allow and Deny while the hook waits.

use std::sync::mpsc::Sender;
use std::time::Instant;

use crate::ipc::Command;
use crate::permission::{self, Decision};
use crate::{agents, platform};

use super::App;

impl App {
    /// A hook asks for permission. Banners are only for a pane you aren't looking at; in any other
    /// case the hook is told "no decision" at once and Claude shows its own prompt.
    pub(super) fn permission_request(&mut self, cmd: Command, reply: Sender<String>) {
        let Command::Permission { pane, agent, tool, detail } = cmd else { return };
        if !self.agent_mode || !self.state.banner || !platform::notifications_available() {
            let _ = reply.send("ok".to_string());
            return;
        }
        let sound = self.state.sound;
        let Some(w) = self.window_of(pane).filter(|w| !w.seen(pane)) else {
            let _ = reply.send("ok".to_string());
            return;
        };
        if let Some(p) = w.pane_mut(pane)
            && p.agent.kind.is_none()
        {
            p.agent.kind = agents::by_key(&agent);
        }
        let source = w.alert_source(pane);
        let (text, fits) = permission::banner_text(&tool, &detail);
        let id = self.permissions.add(pane, reply, Instant::now());
        if sound {
            platform::play_sound("Glass");
        }
        platform::notify_permission(&source, &text, (pane, id), fits);
    }

    /// A banner was answered, dismissed or opened.
    pub(super) fn permission_answer(&mut self, id: u64, d: Option<Decision>) {
        self.permissions.answer(id, d);
        platform::withdraw_permission(id);
    }

    /// Answers "no decision" to requests whose pane is now in view or gone, and drops the ones that
    /// ran out of time, taking their banners down.
    pub(super) fn expire_permissions(&mut self, now: Instant) {
        let windows = &self.windows;
        let in_view = |p| windows.values().find(|w| w.has_pane(p)).is_none_or(|w| w.seen(p));
        for id in self.permissions.due(now, in_view) {
            platform::withdraw_permission(id);
        }
    }
}
