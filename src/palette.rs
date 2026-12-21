//! Command palette logic: fuzzy ranking of panes, commands and shortcuts, and the
//! query editing state. No drawing here.

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::time::Instant;

use crate::bindings::{Action, keys_for};
use crate::state::State;

#[derive(Clone, Debug)]
pub struct Entry {
    pub pane: u64,
    pub label: String,
    pub detail: String,
    /// Everything searchable: workspace, branch, agent, title, cwd.
    pub haystack: String,
    pub waiting: bool,
    pub last_active: Instant,
    /// When its agent entered its current state.
    pub since: Instant,
}

/// Scores of `items` against `query`, `None` where it doesn't match.
fn scores<'a>(items: impl Iterator<Item = &'a str>, query: &str) -> Vec<Option<u32>> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    items.map(|s| pattern.score(Utf32Str::new(s, &mut buf), &mut matcher)).collect()
}

/// Indices into `entries`, best first. Waiting panes lead, longest-waiting first; an empty query
/// orders by recent activity, otherwise by match score.
pub fn rank(entries: &[Entry], query: &str) -> Vec<usize> {
    let mut hits: Vec<(usize, u32)> = if query.trim().is_empty() {
        (0..entries.len()).map(|i| (i, 0)).collect()
    } else {
        scores(entries.iter().map(|e| e.haystack.as_str()), query).into_iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s))).collect()
    };
    hits.sort_by(|&(a, sa), &(b, sb)| {
        let lead = entries[b].waiting.cmp(&entries[a].waiting).then(sb.cmp(&sa));
        if entries[a].waiting && entries[b].waiting {
            lead.then(entries[a].since.cmp(&entries[b].since))
        } else {
            lead.then(entries[b].last_active.cmp(&entries[a].last_active))
        }
    });
    hits.into_iter().map(|(i, _)| i).collect()
}

/// Where a session is moved to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MoveTarget {
    /// An existing workspace, by id.
    Workspace(u64),
    /// The "Stray" workspace, made on demand.
    Stray,
    /// A new workspace.
    New,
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
    /// Deletes the scrollback saved for the next launch.
    ForgetScrollback,
    /// Slides the quick terminal in or out.
    ToggleQuickTerminal,
    /// Moves a session to another workspace of its window; the process keeps running.
    MoveSession {
        pane: u64,
        to: MoveTarget,
    },
    /// Brings a hidden session back into view.
    ShowSession(u64),
    /// Something the window does itself, as if its shortcut had been pressed.
    Window(Action),
    /// Switches the palette to its `?` list of shortcuts.
    ShowShortcuts,
    /// Opens the release notes of this version.
    WhatsNew,
    /// Does what the sidebar's update line does: download, open the release page or restart.
    Update,
    /// Types a saved snippet into the active pane, then Return when `run`.
    Snippet {
        text: String,
        run: bool,
    },
    /// Asks for a branch name, then makes an agent workspace in a new git worktree.
    AskAgentBranch,
    /// Makes the agent workspace and its worktree on this branch.
    AgentWorkspace(String),
    /// Removes the active workspace's worktree and branch, after checking for unsaved work.
    RemoveWorktree,
    /// Removes the worktree of this workspace (id) without asking again.
    ForceRemoveWorktree(u64),
    /// Closes the palette and does nothing.
    Dismiss,
}

/// What a palette that isn't a search is asking.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// A branch name, typed into the query line.
    Branch,
    /// A question (the message), answered by choosing one of the commands.
    Confirm(String),
}

/// A row of the palette that does something: its label, its shortcut if it has one, and what it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub label: String,
    pub keys: String,
    pub action: PaletteAction,
}

impl Command {
    pub fn new(label: impl Into<String>, action: PaletteAction) -> Self {
        let keys = match &action {
            PaletteAction::Window(a) => keys_for(*a),
            PaletteAction::ToggleAgentMode => keys_for(Action::ToggleAgentMode),
            _ => String::new(),
        };
        Command { label: label.into(), keys, action }
    }
}

/// The app's own commands. Workspace actions only make sense in agent mode.
/// `parked` is (workspace id, name) of workspaces whose window closed.
pub fn actions(agent_mode: bool, settings: &State, parked: &[(u64, String)]) -> Vec<Command> {
    let State { agent_default: default, sound, banner, .. } = *settings;
    use PaletteAction::*;
    let mut out = Vec::new();
    if agent_mode {
        out.push(Command::new("New workspace", NewWorkspace));
        out.push(Command::new("New agent workspace", AskAgentBranch));
        out.push(Command::new("Close workspace", CloseWorkspace));
    }
    out.push(Command::new(if agent_mode { "Turn agent mode off" } else { "Turn agent mode on" }, ToggleAgentMode));
    out.push(if default {
        Command::new("Stop making agent mode the default", AgentDefault(false))
    } else {
        Command::new("Make agent mode the default", AgentDefault(true))
    });
    out.push(if sound { Command::new("Mute sounds", Sound(false)) } else { Command::new("Unmute sounds", Sound(true)) });
    out.push(if banner { Command::new("Mute banners", Banner(false)) } else { Command::new("Unmute banners", Banner(true)) });
    if agent_mode {
        for (id, name) in parked {
            out.push(Command::new(format!("Reopen workspace {name}"), Reopen(*id)));
        }
        out.push(Command::new("Forget saved scrollback", ForgetScrollback));
    }
    if settings.quick_terminal.0 && cfg!(target_os = "macos") {
        out.push(Command::new("Toggle quick terminal", ToggleQuickTerminal));
    }
    out.push(Command::new("What's new in purr", WhatsNew));
    out.push(Command::new("Show keyboard shortcuts", ShowShortcuts));
    out
}

/// A palette row for each saved snippet.
pub fn snippet_commands(snippets: &[crate::snippets::Snippet]) -> Vec<Command> {
    snippets
        .iter()
        .map(|s| Command {
            label: crate::snippets::label(s),
            keys: if s.run { "runs".to_string() } else { String::new() },
            action: PaletteAction::Snippet { text: s.text.clone(), run: s.run },
        })
        .collect()
}

/// The `?` list: every shortcut, each runnable.
pub fn shortcuts() -> Vec<Command> {
    crate::bindings::shortcuts()
        .map(|(keys, what, action)| Command { label: what.to_string(), keys: keys.to_string(), action: PaletteAction::Window(action) })
        .collect()
}

fn haystack(c: &Command) -> String {
    format!("{} {}", c.label, c.keys)
}

/// Indices into `list`, best match first; everything in order for an empty query.
pub fn rank_commands(list: &[Command], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..list.len()).collect();
    }
    let hay: Vec<String> = list.iter().map(haystack).collect();
    let mut hits: Vec<(usize, u32)> =
        scores(hay.iter().map(String::as_str), query).into_iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s))).collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.into_iter().map(|(i, _)| i).collect()
}

/// A row of the default view: a pane to jump to, or a command to run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Pane(usize),
    Command(usize),
}

/// Panes and commands together. An empty query lists the panes (waiting first, then
/// recent) and then the commands; a query mixes them by score, waiting panes still first.
pub fn rank_all(entries: &[Entry], commands: &[Command], query: &str) -> Vec<Pick> {
    if query.trim().is_empty() {
        let panes = rank(entries, query).into_iter().map(Pick::Pane);
        return panes.chain((0..commands.len()).map(Pick::Command)).collect();
    }
    let hay: Vec<String> = commands.iter().map(haystack).collect();
    let mut hits: Vec<(Pick, bool, u32)> = Vec::new();
    for (i, s) in scores(entries.iter().map(|e| e.haystack.as_str()), query).into_iter().enumerate() {
        if let Some(s) = s {
            hits.push((Pick::Pane(i), entries[i].waiting, s));
        }
    }
    for (i, s) in scores(hay.iter().map(String::as_str), query).into_iter().enumerate() {
        if let Some(s) = s {
            hits.push((Pick::Command(i), false, s));
        }
    }
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)));
    hits.into_iter().map(|(p, ..)| p).collect()
}

/// What the palette is showing, picked by the query's first character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Panes and commands.
    All,
    /// `>`: commands only.
    Commands,
    /// `?`: every keyboard shortcut.
    Shortcuts,
    /// A branch name is being typed.
    Input,
    /// A question with choices.
    Confirm,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette {
    pub query: String,
    pub selected: usize,
    /// Set while the palette asks something instead of searching.
    pub ask: Option<Ask>,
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

    pub fn mode(&self) -> Mode {
        match self.ask {
            Some(Ask::Branch) => return Mode::Input,
            Some(Ask::Confirm(_)) => return Mode::Confirm,
            None => {}
        }
        match self.query.trim_start().chars().next() {
            Some('>') => Mode::Commands,
            Some('?') => Mode::Shortcuts,
            _ => Mode::All,
        }
    }

    /// The query without a leading `>` or `?` and the spaces around it.
    pub fn needle(&self) -> &str {
        let q = self.query.trim_start();
        q.strip_prefix(['>', '?']).unwrap_or(q).trim_start()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The key label purr shows on the platform the tests run on.
    fn keys(mac: &'static str, linux: &'static str) -> &'static str {
        if crate::bindings::Platform::current() == crate::bindings::Platform::Mac { mac } else { linux }
    }

    fn entry(pane: u64, hay: &str, waiting: bool, t: Instant) -> Entry {
        Entry { pane, label: hay.into(), detail: String::new(), haystack: hay.into(), waiting, last_active: t, since: t }
    }

    #[test]
    fn longest_waiting_leads() {
        let t = Instant::now() + Duration::from_secs(1000);
        let mut recent = entry(1, "recent", true, t);
        recent.since = t - Duration::from_secs(60);
        let mut old = entry(2, "old", true, t - Duration::from_secs(5));
        old.since = t - Duration::from_secs(660);
        let list = vec![recent, old];
        let order: Vec<u64> = rank(&list, "").into_iter().map(|i| list[i].pane).collect();
        assert_eq!(order, vec![2, 1]);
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
        let list = vec![entry(1, "api feat/login claude", false, t), entry(2, "api feat/logout claude", true, t)];
        let order = rank(&list, "api");
        assert_eq!(order, vec![1, 0]);
    }

    #[test]
    fn partial_branch_matches() {
        let t = Instant::now();
        let list = vec![entry(1, "web main Claude Code ~/web", false, t), entry(2, "api feature/payments Codex ~/api", false, t)];
        assert_eq!(rank(&list, "payme"), vec![1]);
        assert_eq!(rank(&list, "zzzz"), Vec::<usize>::new());
    }

    #[test]
    fn actions_and_ranking() {
        let parked = vec![(4, "api".to_string())];
        let list = actions(true, &State::default(), &parked);
        let labels: Vec<&str> = list.iter().map(|c| c.label.as_str()).collect();
        assert!(labels.contains(&"Turn agent mode off"));
        assert!(labels.contains(&"Make agent mode the default"));
        assert!(labels.contains(&"Mute sounds"));
        assert!(labels.contains(&"Reopen workspace api"));
        assert!(labels.contains(&"Forget saved scrollback"));
        assert!(labels.contains(&"Show keyboard shortcuts"));
        assert!(labels.contains(&"What's new in purr"));
        let hit = rank_commands(&list, "reopen");
        assert_eq!(list[hit[0]].action, PaletteAction::Reopen(4));
        assert_eq!(rank_commands(&list, "").len(), list.len());
        let toggle = list.iter().find(|c| c.action == PaletteAction::ToggleAgentMode).unwrap();
        assert_eq!(toggle.keys, keys("cmd+shift+a", "ctrl+shift+alt+a"));
        let off = actions(false, &State { agent_default: true, sound: false, banner: false, ..State::default() }, &parked);
        assert!(off.iter().any(|c| c.action == PaletteAction::Sound(true)));
        assert!(!off.iter().any(|c| matches!(c.action, PaletteAction::Reopen(_) | PaletteAction::NewWorkspace)));
    }

    #[test]
    fn panes_and_commands_mix() {
        let t = Instant::now();
        let entries = vec![entry(1, "api main claude", false, t), entry(2, "web main codex", true, t)];
        let commands = vec![
            Command::new("New tab", PaletteAction::Window(Action::NewTab)),
            Command::new("Next layout", PaletteAction::Window(Action::NextLayout)),
        ];
        assert_eq!(rank_all(&entries, &commands, ""), vec![Pick::Pane(1), Pick::Pane(0), Pick::Command(0), Pick::Command(1)]);
        assert_eq!(rank_all(&entries, &commands, "new tab")[0], Pick::Command(0));
        assert_eq!(rank_all(&entries, &commands, "codex"), vec![Pick::Pane(1)]);
        assert_eq!(commands[0].keys, keys("cmd+t", "ctrl+shift+t"));
    }

    #[test]
    fn shortcut_list_is_searchable() {
        let list = shortcuts();
        let hit = rank_commands(&list, "fullscreen");
        assert_eq!(list[hit[0]].action, PaletteAction::Window(Action::ToggleFullscreen));
        assert_eq!(list[rank_commands(&list, keys("cmd+t", "ctrl+shift+t"))[0]].label, "New tab");
    }

    #[test]
    fn palette_editing() {
        let mut p = Palette::default();
        assert_eq!(p.mode(), Mode::All);
        p.insert("> mu");
        assert_eq!(p.mode(), Mode::Commands);
        assert_eq!(p.needle(), "mu");
        p.selected = 3;
        p.backspace();
        assert_eq!(p.selected, 0);
        assert_eq!(p.needle(), "m");
        p.query = "api".into();
        assert_eq!(p.needle(), "api");
        p.query = "? tab".into();
        assert_eq!((p.mode(), p.needle()), (Mode::Shortcuts, "tab"));
        p.move_selection(-1, 3);
        assert_eq!(p.selected, 2);
        p.move_selection(1, 3);
        assert_eq!(p.selected, 0);
        p.move_selection(1, 0);
        assert_eq!(p.selected, 0);
    }

    #[test]
    fn asking_overrides_the_query_prefix() {
        let mut p = Palette { query: ">x".into(), ..Palette::default() };
        assert_eq!(p.mode(), Mode::Commands);
        p.ask = Some(Ask::Branch);
        assert_eq!(p.mode(), Mode::Input);
        p.ask = Some(Ask::Confirm("sure?".into()));
        p.query = "?".into();
        assert_eq!(p.mode(), Mode::Confirm);
    }

    #[test]
    fn quick_terminal_is_listed_unless_off() {
        let has = |s: &State| actions(false, s, &[]).iter().any(|c| c.action == PaletteAction::ToggleQuickTerminal);
        assert_eq!(has(&State::default()), cfg!(target_os = "macos"));
        assert!(!has(&State { quick_terminal: crate::state::On(false), ..State::default() }));
    }

    #[test]
    fn agent_workspace_is_listed_in_agent_mode_only() {
        let on = actions(true, &State::default(), &[]);
        let pos = |l: &[Command], a: PaletteAction| l.iter().position(|c| c.action == a);
        assert_eq!(pos(&on, PaletteAction::AskAgentBranch), pos(&on, PaletteAction::NewWorkspace).map(|i| i + 1));
        assert_eq!(pos(&actions(false, &State::default(), &[]), PaletteAction::AskAgentBranch), None);
    }
}
