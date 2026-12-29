//! Which panes have a process recording from the microphone, for the ☎ mark.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use libc::pid_t;

use crate::pane::PaneId;

/// How long the mark stays after the mic stops, so a brief gap between recordings doesn't flicker it.
pub const HOLD: Duration = Duration::from_secs(3);

/// The most parents to follow from a process before giving up.
const MAX_DEPTH: usize = 64;

/// The panes whose shell is `pid` or an ancestor of it, for each recording process in `mic`.
pub fn owners(mic: &[pid_t], shells: &[(pid_t, PaneId)], parent: impl Fn(pid_t) -> Option<pid_t>) -> HashSet<PaneId> {
    let mut panes = HashSet::new();
    for &start in mic {
        let mut pid = start;
        for _ in 0..MAX_DEPTH {
            if pid <= 1 {
                break;
            }
            if let Some((_, id)) = shells.iter().find(|(shell, _)| *shell == pid) {
                panes.insert(*id);
                break;
            }
            match parent(pid) {
                Some(next) => pid = next,
                None => break,
            }
        }
    }
    panes
}

/// Whether a pane's mark shows: while the mic is live, and for `HOLD` after.
#[derive(Default)]
pub struct Hold {
    last: Option<Instant>,
    pub shown: bool,
}

impl Hold {
    /// Records whether the mic is live at `now`. Returns whether `shown` changed.
    pub fn update(&mut self, live: bool, now: Instant) -> bool {
        if live {
            self.last = Some(now);
        }
        let shown = live || self.last.is_some_and(|t| now.saturating_duration_since(t) < HOLD);
        let changed = shown != self.shown;
        self.shown = shown;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent_of(pid: pid_t) -> Option<pid_t> {
        match pid {
            300 => Some(200),
            200 => Some(100),
            100 => Some(1),
            // A cycle.
            500 => Some(501),
            501 => Some(500),
            _ => None,
        }
    }

    #[test]
    fn a_pid_under_a_shell_maps_to_its_pane() {
        let shells = [(100, 7), (999, 8)];
        assert_eq!(owners(&[300], &shells, parent_of), HashSet::from([7]));
    }

    #[test]
    fn unrelated_pids_map_to_nothing() {
        let shells = [(999, 8)];
        assert!(owners(&[300, 12345], &shells, parent_of).is_empty());
    }

    #[test]
    fn cycles_and_dead_ends_terminate() {
        let shells = [(999, 8)];
        assert!(owners(&[500], &shells, parent_of).is_empty());
        assert!(owners(&[12345], &shells, parent_of).is_empty());
    }

    #[test]
    fn hold_keeps_the_mark_for_three_seconds() {
        let t0 = Instant::now();
        let mut hold = Hold::default();
        assert!(hold.update(true, t0));
        assert!(!hold.update(false, t0 + Duration::from_millis(2900)));
        assert!(hold.shown);
        assert!(hold.update(false, t0 + Duration::from_millis(3100)));
        assert!(!hold.shown);
    }
}
