//! Persistent app state (`state.toml`): agent-mode settings and saved workspaces.
//! This is state, not config: purr writes it, the user doesn't edit it.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn yes() -> bool {
    true
}

/// A setting that is on unless the file says otherwise. A newtype, so `State` keeps to three plain bools.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct On(pub bool);

fn on() -> On {
    On(true)
}

fn quick_key() -> String {
    crate::quick_terminal::DEFAULT_KEY.into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub agent_default: bool,
    #[serde(default = "yes")]
    pub sound: bool,
    #[serde(default = "yes")]
    pub banner: bool,
    /// Keep macOS secure keyboard entry on whenever purr is focused, not only at password prompts.
    pub secure_keyboard: On,
    /// Whether to look for a newer release once a day (`update_check = false` turns it off).
    #[serde(default = "on")]
    pub update_check: On,
    /// The macOS Quick Terminal on a global hotkey (`quick_terminal = false` turns it off). Read at launch.
    #[serde(default = "on")]
    pub quick_terminal: On,
    /// The Quick Terminal's hotkey, such as `cmd+shift+space`. Read at launch.
    #[serde(default = "quick_key")]
    pub quick_terminal_key: String,
    /// Whether zsh and bash panes load purr's prompt marks on their own (`shell_integration = false` turns it off).
    #[serde(default = "on")]
    pub shell_integration: On,
    /// Whether to draw font ligatures for punctuation such as `->` (`ligatures = false` turns them off).
    #[serde(default = "on")]
    pub ligatures: On,
    pub next_workspace_id: u64,
    pub workspaces: Vec<SavedWorkspace>,
    /// The purr version that last ran; a different one means an update. Absent in older state files.
    pub last_seen_version: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        State {
            agent_default: false,
            sound: true,
            banner: true,
            secure_keyboard: On(false),
            update_check: on(),
            quick_terminal: on(),
            quick_terminal_key: quick_key(),
            shell_integration: on(),
            ligatures: on(),
            next_workspace_id: 0,
            workspaces: Vec::new(),
            last_seen_version: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWorkspace {
    pub id: u64,
    pub name: String,
    /// Whether `name` was given by the user; otherwise it follows the project in use.
    /// Absent in older state files.
    pub named: Option<bool>,
    pub root: PathBuf,
    pub window: Option<u32>,
    pub active_tab: usize,
    pub tabs: Vec<SavedTab>,
    /// The git worktree this workspace owns, removed with it.
    pub worktree: Option<crate::git::worktree::Worktree>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub layout: String,
    pub active: usize,
    pub panes: Vec<SavedPane>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedPane {
    pub cwd: Option<PathBuf>,
    /// Registry key of the agent that was running.
    pub agent: Option<String>,
    pub session_id: Option<String>,
    /// The commit the folder was at when the session started, for "review changes".
    pub session_base: Option<String>,
    /// Key of the file in `scrollback/` holding this pane's last output (see `scrollback`).
    pub scrollback: Option<String>,
    /// Hidden from view; comes back hidden.
    pub hidden: bool,
    /// The pane's output on its way to that file; never written to state.toml.
    #[serde(skip)]
    pub history: Option<String>,
}

/// Every scrollback key the state refers to.
pub fn history_keys(state: &State) -> std::collections::HashSet<String> {
    state.workspaces.iter().flat_map(|w| &w.tabs).flat_map(|t| &t.panes).filter_map(|p| p.scrollback.clone()).collect()
}

pub fn path() -> Option<PathBuf> {
    Some(crate::dirs::state_dir()?.join("state.toml"))
}

/// Whether a state file exists; without one this is a fresh install.
pub fn exists() -> bool {
    path().is_some_and(|p| p.exists())
}

pub fn to_toml(state: &State) -> String {
    toml::to_string_pretty(state).unwrap_or_default()
}

pub fn from_toml(text: &str) -> Result<State, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

pub fn load() -> State {
    let Some(path) = path() else { return State::default() };
    let Ok(text) = std::fs::read_to_string(&path) else { return State::default() };
    match from_toml(&text) {
        Ok(state) => state,
        Err(err) => {
            let bad = path.with_extension("toml.bad");
            eprintln!("[purr] {}: {err}; moved to {}", path.display(), bad.display());
            let _ = std::fs::rename(&path, &bad);
            State::default()
        }
    }
}

pub fn save(state: &State) -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no HOME"))?;
    crate::files::write_atomic(&path, &to_toml(state), 0o600)
}

/// Debounces saves: due one second after the first change since the last save.
#[derive(Debug, Default)]
pub struct Saver {
    dirty: Option<Instant>,
}

impl Saver {
    const DELAY: Duration = Duration::from_secs(1);

    pub fn mark(&mut self, now: Instant) {
        self.dirty.get_or_insert(now);
    }

    pub fn due(&self, now: Instant) -> bool {
        self.dirty.is_some_and(|t| now.duration_since(t) >= Self::DELAY)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty.is_some()
    }

    pub fn clear(&mut self) {
        self.dirty = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_default() {
        let s = from_toml("").unwrap();
        assert_eq!(s, State::default());
        assert!(s.sound && s.banner && !s.agent_default);
        assert_eq!(s.quick_terminal, On(true));
        assert_eq!(s.quick_terminal_key, "ctrl+`");
    }

    #[test]
    fn round_trip() {
        let s = State {
            agent_default: true,
            sound: false,
            banner: true,
            secure_keyboard: On(true),
            update_check: On(false),
            quick_terminal: On(false),
            quick_terminal_key: "cmd+shift+space".into(),
            shell_integration: On(false),
            ligatures: On(true),
            next_workspace_id: 7,
            last_seen_version: Some("0.1.9".into()),
            workspaces: vec![SavedWorkspace {
                id: 3,
                name: "api".into(),
                named: Some(true),
                root: "/tmp/api".into(),
                window: Some(1),
                active_tab: 1,
                tabs: vec![
                    SavedTab {
                        layout: "grid".into(),
                        active: 1,
                        panes: vec![
                            SavedPane {
                                cwd: Some("/tmp/api".into()),
                                agent: Some("claude".into()),
                                session_id: Some("abc".into()),
                                session_base: Some("a".repeat(40)),
                                scrollback: Some("3-0-0".into()),
                                hidden: false,
                                history: None,
                            },
                            SavedPane::default(),
                        ],
                    },
                    SavedTab::default(),
                ],
                worktree: Some(crate::git::worktree::Worktree {
                    path: "/tmp/worktrees/api/x".into(),
                    branch: "feat/x".into(),
                    repo: "/tmp/api".into(),
                    base: "abc123".into(),
                }),
            }],
        };
        assert_eq!(from_toml(&to_toml(&s)).unwrap(), s);
    }

    #[test]
    fn history_keys_collects_every_scrollback_key() {
        let pane = |key: Option<&str>| SavedPane { scrollback: key.map(String::from), ..SavedPane::default() };
        let tab = |panes| SavedTab { panes, ..SavedTab::default() };
        let ws = |tabs| SavedWorkspace { tabs, ..SavedWorkspace::default() };
        let s = State {
            workspaces: vec![
                ws(vec![tab(vec![pane(Some("1-0-0")), pane(None)]), tab(vec![pane(Some("1-1-0"))])]),
                ws(vec![tab(vec![pane(Some("2-0-0"))])]),
            ],
            ..State::default()
        };
        let keys = history_keys(&s);
        assert_eq!(keys.len(), 3);
        assert!(keys.contains("1-1-0") && keys.contains("2-0-0"));
        assert!(history_keys(&State::default()).is_empty());
    }

    #[test]
    fn saver_debounce() {
        let t = Instant::now();
        let mut s = Saver::default();
        assert!(!s.due(t));
        s.mark(t);
        s.mark(t + Duration::from_millis(900));
        assert!(!s.due(t + Duration::from_millis(900)));
        assert!(s.due(t + Duration::from_secs(1)));
        s.clear();
        assert!(!s.due(t + Duration::from_secs(5)));
    }
}
