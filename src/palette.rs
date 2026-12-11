//! Command palette logic: fuzzy ranking of panes and actions, and the query
//! editing state. No drawing here.

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Entry {
    pub pane: u64,
    pub label: String,
    pub detail: String,
    /// Everything searchable: workspace, branch, agent, title, cwd.
    pub haystack: String,
    pub waiting: bool,
    pub last_active: Instant,
}

/// Scores of `items` against `query`, `None` where it doesn't match.
fn scores<'a>(items: impl Iterator<Item = &'a str>, query: &str) -> Vec<Option<u32>> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    items.map(|s| pattern.score(Utf32Str::new(s, &mut buf), &mut matcher)).collect()
}

/// Indices into `entries`, best first. Waiting panes lead; an empty query
/// orders by recent activity, otherwise by match score.
pub fn rank(entries: &[Entry], query: &str) -> Vec<usize> {
    let mut hits: Vec<(usize, u32)> = if query.trim().is_empty() {
        (0..entries.len()).map(|i| (i, 0)).collect()
    } else {
        scores(entries.iter().map(|e| e.haystack.as_str()), query)
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|s| (i, s)))
            .collect()
    };
    hits.sort_by(|&(a, sa), &(b, sb)| {
        entries[b]
            .waiting
            .cmp(&entries[a].waiting)
            .then(sb.cmp(&sa))
            .then(entries[b].last_active.cmp(&entries[a].last_active))
    });
    hits.into_iter().map(|(i, _)| i).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaletteAction {
    NewWorkspace,
    CloseWorkspace,
    ToggleAgentMode,
    AgentDefault(bool),
    Sound(bool),
    Banner(bool),
    Reopen(u64),
}

/// The actions offered after `>`. Workspace actions only make sense in agent
/// mode. `parked` is (workspace id, name) of workspaces whose window closed.
pub fn actions(
    agent_mode: bool,
    default: bool,
    sound: bool,
    banner: bool,
    parked: &[(u64, String)],
) -> Vec<(String, PaletteAction)> {
    let mut out = Vec::new();
    if agent_mode {
        out.push(("New workspace".to_string(), PaletteAction::NewWorkspace));
        out.push(("Close workspace".to_string(), PaletteAction::CloseWorkspace));
    }
    let toggle = if agent_mode { "Turn agent mode off" } else { "Turn agent mode on" };
    out.push((toggle.to_string(), PaletteAction::ToggleAgentMode));
    if default {
        out.push(("Stop making agent mode the default".to_string(), PaletteAction::AgentDefault(false)));
    } else {
        out.push(("Make agent mode the default".to_string(), PaletteAction::AgentDefault(true)));
    }
    if sound {
        out.push(("Mute sounds".to_string(), PaletteAction::Sound(false)));
    } else {
        out.push(("Unmute sounds".to_string(), PaletteAction::Sound(true)));
    }
    if banner {
        out.push(("Mute banners".to_string(), PaletteAction::Banner(false)));
    } else {
        out.push(("Unmute banners".to_string(), PaletteAction::Banner(true)));
    }
    if agent_mode {
        for (id, name) in parked {
            out.push((format!("Reopen workspace {name}"), PaletteAction::Reopen(*id)));
        }
    }
    out
}

/// Indices into `list`, best match first; everything in order for an empty query.
pub fn rank_actions(list: &[(String, PaletteAction)], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..list.len()).collect();
    }
    let mut hits: Vec<(usize, u32)> = scores(list.iter().map(|(l, _)| l.as_str()), query)
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| s.map(|s| (i, s)))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.into_iter().map(|(i, _)| i).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette {
    pub query: String,
    pub selected: usize,
}

impl Palette {
    pub fn insert(&mut self, text: &str) {
        self.query.push_str(text);
        self.selected = 0;
    }

    pub fn backspace(&mut self) {
        self.query.pop();
        self.selected = 0;
    }

    /// Move the selection by `delta`, wrapping around `len` rows.
    pub fn move_selection(&mut self, delta: isize, len: usize) {
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = (self.selected as isize + delta).rem_euclid(len as isize) as usize;
    }

    /// A leading `>` switches from panes to actions.
    pub fn actions_mode(&self) -> bool {
        self.query.starts_with('>')
    }

    /// The query without a leading `>` and the spaces around it.
    pub fn needle(&self) -> &str {
        let q = self.query.trim_start();
        q.strip_prefix('>').unwrap_or(q).trim_start()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn entry(pane: u64, hay: &str, waiting: bool, t: Instant) -> Entry {
        Entry { pane, label: hay.into(), detail: String::new(), haystack: hay.into(), waiting, last_active: t }
    }

    #[test]
    fn empty_query_order() {
        let t = Instant::now();
        let list = vec![
            entry(1, "old", false, t),
            entry(2, "new", false, t + Duration::from_secs(5)),
            entry(3, "wait", true, t + Duration::from_secs(1)),
        ];
        let order: Vec<u64> = rank(&list, "").into_iter().map(|i| list[i].pane).collect();
        assert_eq!(order, vec![3, 2, 1]);
    }

    #[test]
    fn waiting_sorts_first_with_query() {
        let t = Instant::now();
        let list = vec![
            entry(1, "api feat/login claude", false, t),
            entry(2, "api feat/logout claude", true, t),
        ];
        let order = rank(&list, "api");
        assert_eq!(order, vec![1, 0]);
    }

    #[test]
    fn partial_branch_matches() {
        let t = Instant::now();
        let list = vec![
            entry(1, "web main Claude Code ~/web", false, t),
            entry(2, "api feature/payments Codex ~/api", false, t),
        ];
        assert_eq!(rank(&list, "payme"), vec![1]);
        assert_eq!(rank(&list, "zzzz"), Vec::<usize>::new());
    }

    #[test]
    fn actions_and_ranking() {
        let parked = vec![(4, "api".to_string())];
        let list = actions(true, false, true, true, &parked);
        let labels: Vec<&str> = list.iter().map(|(l, _)| l.as_str()).collect();
        assert!(labels.contains(&"Turn agent mode off"));
        assert!(labels.contains(&"Make agent mode the default"));
        assert!(labels.contains(&"Mute sounds"));
        assert!(labels.contains(&"Reopen workspace api"));
        let hit = rank_actions(&list, "reopen");
        assert_eq!(list[hit[0]].1, PaletteAction::Reopen(4));
        assert_eq!(rank_actions(&list, "").len(), list.len());
        let off = actions(false, true, false, false, &parked);
        assert!(off.iter().any(|(_, a)| *a == PaletteAction::ToggleAgentMode));
        assert!(off.iter().any(|(_, a)| *a == PaletteAction::Sound(true)));
        assert!(!off.iter().any(|(_, a)| matches!(a, PaletteAction::Reopen(_) | PaletteAction::NewWorkspace)));
    }

    #[test]
    fn palette_editing() {
        let mut p = Palette::default();
        assert!(!p.actions_mode());
        p.insert("> mu");
        assert!(p.actions_mode());
        assert_eq!(p.needle(), "mu");
        p.selected = 3;
        p.backspace();
        assert_eq!(p.selected, 0);
        assert_eq!(p.needle(), "m");
        p.query = "api".into();
        assert_eq!(p.needle(), "api");
        p.move_selection(-1, 3);
        assert_eq!(p.selected, 2);
        p.move_selection(1, 3);
        assert_eq!(p.selected, 0);
        p.move_selection(1, 0);
        assert_eq!(p.selected, 0);
    }
}
