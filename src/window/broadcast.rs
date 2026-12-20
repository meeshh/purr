//! Broadcasting input: what you type in the focused pane also goes to the other shell panes of the tab.

use std::time::Instant;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermMode;

use crate::agents::Signal;
use crate::config::BROADCAST_ESC_WINDOW;
use crate::pane::{PaneId, Program};

use super::{OsWindow, Tab};

/// A tab's broadcast state: when the last bare esc was typed, for the double-esc that stops it.
pub(super) struct Broadcast {
    last_esc: Option<Instant>,
}

impl Tab {
    /// Starts broadcasting, or stops. Does nothing in the git tab.
    pub(super) fn toggle_broadcast(&mut self) {
        if self.git.is_some() {
            return;
        }
        self.broadcast = if self.broadcast.is_some() { None } else { Some(Broadcast { last_esc: None }) };
    }

    pub(super) fn is_broadcasting(&self) -> bool {
        self.broadcast.is_some()
    }

    /// Notes a key press. True when it was the second bare esc within the window, which stops broadcasting.
    pub(super) fn esc_pressed(&mut self, is_esc: bool, now: Instant) -> bool {
        let Some(b) = self.broadcast.as_mut() else { return false };
        if !is_esc {
            b.last_esc = None;
            return false;
        }
        if b.last_esc.is_some_and(|t| now.saturating_duration_since(t) <= BROADCAST_ESC_WINDOW) {
            self.broadcast = None;
            return true;
        }
        b.last_esc = Some(now);
        false
    }

    /// A pane was added or removed: ends any zoom and any broadcast.
    pub(super) fn panes_changed(&mut self) {
        self.unzoom();
        self.broadcast = None;
    }
}

/// The panes that get a key typed in `active`: it first, then (when `on`) every other shell.
fn receivers(panes: &[(PaneId, Program)], active: PaneId, on: bool) -> Vec<PaneId> {
    let mut ids = vec![active];
    if on {
        ids.extend(panes.iter().filter(|(id, program)| *id != active && *program == Program::Shell).map(|(id, _)| *id));
    }
    ids
}

impl OsWindow {
    pub(super) fn toggle_broadcast(&mut self) {
        if let Some(tab) = self.tab_mut() {
            tab.toggle_broadcast();
            // The tab bar may appear or go.
            self.relayout();
        }
    }

    /// The panes that receive input: the focused one, then the rest of the tab's shells while broadcasting.
    pub(super) fn input_targets(&self) -> Vec<PaneId> {
        let (Some(tab), Some(active)) = (self.tab(), self.active_pane_id()) else { return Vec::new() };
        let panes: Vec<(PaneId, Program)> = tab.panes.iter().filter_map(|id| self.panes.get(id).map(|p| (*id, p.program))).collect();
        receivers(&panes, active, tab.is_broadcasting())
    }

    /// Writes into each of `targets` what `bytes` makes of that pane's terminal mode, and shows the bottom.
    pub(super) fn type_into(&mut self, targets: &[PaneId], bytes: impl Fn(TermMode) -> Option<Vec<u8>>) {
        for id in targets {
            let Some(pane) = self.panes.get_mut(id) else { continue };
            let mut term = pane.term.lock();
            let mode = *term.mode();
            term.scroll_display(Scroll::Bottom);
            drop(term);
            if let Some(b) = bytes(mode) {
                pane.write(b);
                pane.agent.on(Signal::Input, Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::layout::Layout;

    use super::*;

    fn tab() -> Tab {
        Tab { panes: vec![1, 2, 3], active: 0, layout: Layout::Grid, git: None, zoomed_from: None, broadcast: None }
    }

    #[test]
    fn toggle_round_trips() {
        let mut t = tab();
        t.toggle_broadcast();
        assert!(t.is_broadcasting());
        t.toggle_broadcast();
        assert!(!t.is_broadcasting());
    }

    #[test]
    fn two_quick_escs_stop_it() {
        let mut t = tab();
        t.toggle_broadcast();
        let now = Instant::now();
        assert!(!t.esc_pressed(true, now));
        assert!(t.esc_pressed(true, now + Duration::from_millis(100)));
        assert!(!t.is_broadcasting());
    }

    #[test]
    fn another_key_between_escs_resets_it() {
        let mut t = tab();
        t.toggle_broadcast();
        let now = Instant::now();
        t.esc_pressed(true, now);
        t.esc_pressed(false, now + Duration::from_millis(50));
        assert!(!t.esc_pressed(true, now + Duration::from_millis(100)));
        assert!(t.is_broadcasting());
    }

    #[test]
    fn slow_escs_do_not_stop_it() {
        let mut t = tab();
        t.toggle_broadcast();
        let now = Instant::now();
        t.esc_pressed(true, now);
        assert!(!t.esc_pressed(true, now + Duration::from_secs(1)));
        assert!(t.is_broadcasting());
    }

    #[test]
    fn esc_does_nothing_when_off() {
        let mut t = tab();
        let now = Instant::now();
        assert!(!t.esc_pressed(true, now));
        assert!(!t.esc_pressed(true, now));
    }

    #[test]
    fn changing_panes_stops_it_and_unzooms() {
        let mut t = tab();
        t.toggle_zoom();
        t.toggle_broadcast();
        t.panes_changed();
        assert!(!t.is_broadcasting());
        assert_eq!(t.layout, Layout::Grid);
    }

    #[test]
    fn receivers_are_the_active_pane_then_the_other_shells() {
        let panes = [(1, Program::Shell), (2, Program::GitCommit), (3, Program::Shell), (4, Program::Shell)];
        assert_eq!(receivers(&panes, 3, true), vec![3, 1, 4]);
        assert_eq!(receivers(&panes, 3, false), vec![3]);
    }
}
