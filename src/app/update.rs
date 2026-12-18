//! Updates: the sidebar line, the palette entry, and what a click on either does.

use std::time::Instant;

use winit::event_loop::ActiveEventLoop;

use crate::palette::{Command, PaletteAction};
use crate::update::{Event, Footer, Status};
use crate::{platform, whats_new};

use super::App;

impl App {
    /// Shows the updater's current line in every window.
    pub(super) fn push_footer(&mut self) {
        let footer = self.updater.footer();
        for w in self.windows.values_mut() {
            w.set_update_footer(Footer { text: footer.text.clone(), clickable: footer.clickable });
        }
    }

    pub(super) fn update_event(&mut self, event: Event) {
        if self.updater.on_event(event) {
            self.push_footer();
        }
    }

    /// Starts the daily check when it is due.
    pub(super) fn check_for_update(&mut self, now: Instant) {
        if self.updater.next_check().is_some_and(|at| at <= now) {
            self.updater.start_check(&self.spawner.proxy, now);
        }
    }

    /// The palette's entry for the update, when there is something to do.
    pub(super) fn update_command(&self) -> Option<Command> {
        match self.updater.status() {
            Status::Available { .. } | Status::LinkOnly { .. } | Status::Ready { .. } => {
                Some(Command::new(self.updater.footer().text, PaletteAction::Update))
            }
            _ => None,
        }
    }

    /// The line (or its palette entry) was clicked.
    pub(super) fn update_clicked(&mut self, event_loop: &ActiveEventLoop) {
        match self.updater.status() {
            Status::Available { .. } => {
                self.updater.start_download(&self.spawner.proxy);
                self.push_footer();
            }
            Status::LinkOnly { version } => platform::open_url(&whats_new::release_url(version)),
            Status::Ready { version } => {
                let version = version.clone();
                if self.confirm_restart(&version) {
                    self.relaunch = true;
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    /// Asks whether to restart now, saying what a restart would close.
    fn confirm_restart(&self, version: &str) -> bool {
        let (mut programs, mut agents) = (0, 0);
        for (p, a) in self.windows.values().map(crate::window::OsWindow::busy_counts) {
            programs += p;
            agents += a;
        }
        let message = format!("Restart purr to update to {version}?");
        platform::ask_with(&message, &busy_detail(programs, agents), "Restart", "Later")
    }
}

fn busy_detail(programs: usize, agents: usize) -> String {
    if programs == 0 && agents == 0 {
        return "Nothing is running besides shells.".to_string();
    }
    let s = |n: usize| if n == 1 { "" } else { "s" };
    format!("Every shell closes. Running now: {programs} program{}, {agents} agent{}.", s(programs), s(agents))
}

#[cfg(test)]
mod tests {
    use super::busy_detail;

    #[test]
    fn detail_counts() {
        assert_eq!(busy_detail(0, 0), "Nothing is running besides shells.");
        assert_eq!(busy_detail(1, 2), "Every shell closes. Running now: 1 program, 2 agents.");
    }
}
