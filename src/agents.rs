//! Coding-agent knowledge: which programs are agents, a per-pane state tracker
//! fed by signals (output, input, bells, hooks, foreground process), resume
//! commands, and git branch lookup. Pure logic, no windowing.

use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// No output for this long while working means the agent is done.
pub const QUIET: Duration = Duration::from_secs(3);
/// A Waiting/Done state must hold this long before it alerts.
pub const SETTLE: Duration = Duration::from_millis(1500);
/// Minimum gap between two alerts of one tracker.
pub const COOLDOWN: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AgentState {
    Shell,
    Working,
    Waiting,
    Done,
}

impl AgentState {
    /// The state as the sidebar and the `purr pane` command show it.
    pub fn name(self) -> &'static str {
        match self {
            AgentState::Shell => "shell",
            AgentState::Working => "working",
            AgentState::Waiting => "waiting",
            AgentState::Done => "done",
        }
    }
}

#[derive(Debug)]
pub struct AgentKind {
    pub key: &'static str,
    pub label: &'static str,
    /// Executable basenames that identify this agent.
    pub names: &'static [&'static str],
}

impl PartialEq for AgentKind {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

pub static REGISTRY: &[AgentKind] = &[
    AgentKind { key: "claude", label: "Claude Code", names: &["claude"] },
    AgentKind { key: "codex", label: "Codex", names: &["codex"] },
    AgentKind { key: "gemini", label: "Gemini", names: &["gemini"] },
    AgentKind { key: "opencode", label: "OpenCode", names: &["opencode"] },
    AgentKind { key: "aider", label: "Aider", names: &["aider"] },
    AgentKind { key: "amp", label: "Amp", names: &["amp"] },
    AgentKind { key: "goose", label: "Goose", names: &["goose"] },
    AgentKind { key: "cursor-agent", label: "Cursor Agent", names: &["cursor-agent"] },
    AgentKind { key: "copilot", label: "Copilot", names: &["copilot"] },
    AgentKind { key: "qwen", label: "Qwen Code", names: &["qwen", "qwen-code"] },
];

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

/// Match the executable's basename, or the basename of any argv element
/// (`node …/claude`, `python -m aider`, npx shims).
pub fn identify(name: &str, argv: &[String]) -> Option<&'static AgentKind> {
    let matches = |s: &str| {
        let b = basename(s);
        REGISTRY.iter().find(|k| k.names.contains(&b))
    };
    matches(name).or_else(|| argv.iter().find_map(|a| matches(a)))
}

pub fn by_key(key: &str) -> Option<&'static AgentKind> {
    REGISTRY.iter().find(|k| k.key == key)
}

/// What the sessions panel calls an agent's pane: the title the agent gave its terminal when that says what it's
/// doing (Claude Code titles it after the task), otherwise the agent's name. Spinners and other symbols agents
/// put in front of the title are dropped.
pub fn session_label(kind: &AgentKind, title: &str) -> String {
    let topic = title.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end();
    let generic = |t: &str| {
        let t = t.to_lowercase();
        t.is_empty() || t == kind.key || t == kind.label.to_lowercase() || kind.names.contains(&t.as_str()) || t == "purr"
    };
    if generic(topic) { kind.label.to_string() } else { topic.chars().filter(|c| !c.is_control()).collect() }
}

/// The command that resumes a session, to be typed (not run) in a fresh shell.
pub fn resume_command(key: &str, session: Option<&str>) -> Option<String> {
    // The id ends up on a shell command line: only accept plain tokens.
    let session = session.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
    match (key, session) {
        ("claude", Some(id)) => Some(format!("claude --resume {id}")),
        ("claude", None) => Some("claude --continue".into()),
        ("codex", Some(id)) => Some(format!("codex resume {id}")),
        ("codex", None) => Some("codex resume --last".into()),
        ("gemini", Some(id)) => Some(format!("gemini --resume {id}")),
        ("gemini", None) => Some("gemini --resume latest".into()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Foreground {
    Shell,
    Program,
    Agent(&'static AgentKind),
}

#[derive(Clone, Debug, PartialEq)]
pub enum HookEvent {
    /// At its prompt with nothing to report: a session (re)started, or a prompt left idle. Never alerts.
    Idle,
    Working,
    Waiting,
    Done,
}

#[derive(Clone, Debug)]
pub enum Signal {
    Output,
    Input,
    Bell,
    Notify,
    Title,
    Foreground(Foreground),
    Hook(HookEvent, Option<String>),
    Tick,
}

#[derive(Clone, Debug)]
pub struct Tracker {
    pub kind: Option<&'static AgentKind>,
    pub state: AgentState,
    pub session_id: Option<String>,
    pub hooked: bool,
    /// Done, and you haven't looked at the pane since.
    pub unseen: bool,
    /// How many times the agent started working, so `purr pane send --wait` can tell its prompt's turn from an
    /// earlier one.
    pub turns: u64,
    pub last_output: Instant,
    pub last_active: Instant,
    /// When the current state began.
    pub since: Instant,
    /// Waiting/Done state entered at this time and not yet alerted.
    pending: Option<Instant>,
    last_alert: Option<Instant>,
    /// The commit the folder was at when the session started: what "review changes" compares against.
    pub base: Option<String>,
    base_record: BaseRecord,
}

/// Where the session's base stands between starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BaseRecord {
    /// Nothing to do.
    Settled,
    /// The agent just left the shell and nobody has recorded its base yet.
    Needed,
    /// The base came from a saved state: the first start is a resume and keeps it.
    Restored,
}

impl Tracker {
    pub fn new(now: Instant) -> Self {
        Tracker {
            kind: None,
            state: AgentState::Shell,
            session_id: None,
            hooked: false,
            unseen: false,
            turns: 0,
            last_output: now,
            last_active: now,
            since: now,
            pending: None,
            last_alert: None,
            base: None,
            base_record: BaseRecord::Settled,
        }
    }

    /// True once per session start (the tracker left the shell state).
    pub fn take_start(&mut self) -> bool {
        let needed = self.base_record == BaseRecord::Needed;
        if needed {
            self.base_record = BaseRecord::Settled;
        }
        needed
    }

    /// Adopt the base saved with a pane; it survives the first start, which is the resume.
    pub fn restore_base(&mut self, base: Option<String>) {
        self.base = base.filter(|b| crate::git::is_commit_hash(b));
        self.base_record = if self.base.is_some() { BaseRecord::Restored } else { BaseRecord::Settled };
    }

    fn set(&mut self, state: AgentState, now: Instant) -> bool {
        if self.state == state {
            return false;
        }
        if self.state == AgentState::Shell {
            self.base_record = match self.base_record {
                BaseRecord::Restored => BaseRecord::Settled,
                _ => BaseRecord::Needed,
            };
        }
        self.state = state;
        self.unseen = state == AgentState::Done;
        if state == AgentState::Working {
            self.turns += 1;
        }
        self.last_active = now;
        self.since = now;
        self.pending = matches!(state, AgentState::Waiting | AgentState::Done).then_some(now);
        true
    }

    /// Feed a signal; true if the state changed.
    pub fn on(&mut self, s: Signal, now: Instant) -> bool {
        match s {
            Signal::Foreground(Foreground::Shell) => {
                self.hooked = false;
                self.set(AgentState::Shell, now)
            }
            Signal::Foreground(Foreground::Agent(k)) => {
                self.kind = Some(k);
                if self.state == AgentState::Shell { self.set(AgentState::Working, now) } else { false }
            }
            Signal::Foreground(Foreground::Program) => false,
            Signal::Output | Signal::Title => {
                self.last_output = now;
                if !self.hooked && self.kind.is_some() && self.state == AgentState::Done {
                    self.set(AgentState::Working, now)
                } else {
                    false
                }
            }
            Signal::Input => {
                self.last_active = now;
                if self.state == AgentState::Waiting { self.set(AgentState::Working, now) } else { false }
            }
            Signal::Bell | Signal::Notify => {
                if self.kind.is_some() || self.state != AgentState::Shell {
                    self.set(AgentState::Waiting, now)
                } else {
                    false
                }
            }
            Signal::Tick => {
                if !self.hooked && self.state == AgentState::Working && now.duration_since(self.last_output) >= QUIET {
                    self.set(AgentState::Done, now)
                } else {
                    false
                }
            }
            Signal::Hook(event, sid) => {
                self.hooked = true;
                if sid.is_some() {
                    self.session_id = sid;
                }
                match event {
                    HookEvent::Idle => self.idle(now),
                    HookEvent::Working => self.set(AgentState::Working, now),
                    HookEvent::Waiting => self.set(AgentState::Waiting, now),
                    HookEvent::Done => self.set(AgentState::Done, now),
                }
            }
        }
    }

    /// Done without news: no `●` and no alert. Ends a turn that `Stop` never closed (an interrupt, `/clear`).
    fn idle(&mut self, now: Instant) -> bool {
        let changed = self.state != AgentState::Done && self.set(AgentState::Done, now);
        if changed {
            self.unseen = false;
            self.pending = None;
        }
        changed
    }

    /// You looked at the pane: a finished agent is no longer news.
    pub fn mark_seen(&mut self) {
        self.unseen = false;
    }

    /// Waiting or Done once it has held for SETTLE, once per entry, and not
    /// within COOLDOWN of the previous alert.
    pub fn take_alert(&mut self, now: Instant) -> Option<AgentState> {
        let since = self.pending?;
        if now.duration_since(since) < SETTLE {
            return None;
        }
        if self.last_alert.is_some_and(|t| now.duration_since(t) < COOLDOWN) {
            return None;
        }
        self.pending = None;
        self.last_alert = Some(now);
        Some(self.state)
    }
}

/// A short age: whole seconds, minutes, hours or days, rounded down.
pub fn compact_duration(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

/// "2 waiting · 3 working" over the given states; empty when none is either.
pub fn summary(states: impl IntoIterator<Item = AgentState>) -> String {
    let (mut waiting, mut working) = (0, 0);
    for s in states {
        match s {
            AgentState::Waiting => waiting += 1,
            AgentState::Working => working += 1,
            _ => {}
        }
    }
    let parts: Vec<String> =
        [(waiting, "waiting"), (working, "working")].iter().filter(|(n, _)| *n > 0).map(|(n, l)| format!("{n} {l}")).collect();
    parts.join(" · ")
}

/// What a folder is part of, for naming a workspace: the git repository holding it, or the
/// folder itself. A repository at the home folder (dotfiles) doesn't count as a project.
pub fn project_name(dir: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let repo = dir.ancestors().find(|d| d.join(".git").exists()).filter(|d| home.as_deref() != Some(*d));
    let at = repo.unwrap_or(dir);
    at.file_name().map_or_else(|| String::from("~"), |n| n.to_string_lossy().into_owned())
}

/// Current git branch (or short hash when detached) for a directory, walking
/// up to `.git`. Handles worktrees, where `.git` is a `gitdir: …` file.
pub fn git_branch(dir: &Path) -> Option<String> {
    for d in dir.ancestors() {
        let dot = d.join(".git");
        if dot.is_dir() {
            return read_head(&dot);
        }
        if dot.is_file() {
            let text = read_small(&dot)?;
            let target = PathBuf::from(text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim());
            return read_head(&if target.is_absolute() { target } else { d.join(target) });
        }
    }
    None
}

fn read_head(gitdir: &Path) -> Option<String> {
    let head = read_small(&gitdir.join("HEAD"))?;
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref:") {
        let r = r.trim();
        return Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_string());
    }
    (!head.is_empty()).then(|| head.chars().take(7).collect())
}

/// Reads the start of a regular file. This runs on the UI thread for whatever
/// directory a pane is in, so a FIFO or a link to `/dev/zero` named `HEAD` in
/// an untrusted folder must not hang or exhaust it.
fn read_small(path: &Path) -> Option<String> {
    const LIMIT: u64 = 4096;
    // Opening a FIFO for reading blocks until a writer shows up, unless non-blocking.
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(LIMIT).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(std::string::ToString::to_string).collect()
    }

    fn claude() -> &'static AgentKind {
        by_key("claude").unwrap()
    }

    #[test]
    fn since_moves_with_the_state_only() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        let t1 = t0 + Duration::from_secs(5);
        assert!(t.on(Signal::Foreground(Foreground::Agent(claude())), t1));
        assert_eq!(t.since, t1);
        let t2 = t1 + Duration::from_secs(5);
        assert!(!t.on(Signal::Output, t2));
        assert_eq!(t.since, t1);
        let t3 = t2 + Duration::from_secs(5);
        assert!(t.on(Signal::Hook(HookEvent::Done, None), t3));
        assert_eq!(t.since, t3);
        assert!(!t.on(Signal::Input, t3 + Duration::from_secs(5)));
        assert_eq!(t.since, t3);
    }

    #[test]
    fn durations_round_down() {
        let c = |s| compact_duration(Duration::from_secs(s));
        assert_eq!(c(0), "0s");
        assert_eq!(c(59), "59s");
        assert_eq!(c(60), "1m");
        assert_eq!(c(3599), "59m");
        assert_eq!(c(3600), "1h");
        assert_eq!(c(86400), "1d");
    }

    #[test]
    fn summary_counts_waiting_and_working() {
        use AgentState::{Done, Shell, Waiting, Working};
        assert_eq!(summary([Waiting, Working, Waiting, Done, Working, Working]), "2 waiting · 3 working");
        assert_eq!(summary([Working, Shell]), "1 working");
        assert_eq!(summary([Done, Shell]), "");
        assert_eq!(summary([]), "");
    }

    #[test]
    fn a_session_start_is_reported_once() {
        let now = Instant::now();
        let mut t = Tracker::new(now);
        assert!(t.on(Signal::Foreground(Foreground::Agent(claude())), now));
        assert!(t.take_start());
        assert!(!t.take_start());
        let mut h = Tracker::new(now);
        h.on(Signal::Hook(HookEvent::Idle, None), now);
        assert!(h.take_start());
    }

    #[test]
    fn a_restored_base_survives_the_resume_only() {
        let now = Instant::now();
        let hash = "a".repeat(40);
        let mut t = Tracker::new(now);
        t.restore_base(Some(hash.clone()));
        t.on(Signal::Foreground(Foreground::Agent(claude())), now);
        assert!(!t.take_start());
        assert_eq!(t.base.as_deref(), Some(hash.as_str()));
        t.on(Signal::Foreground(Foreground::Shell), now);
        t.on(Signal::Foreground(Foreground::Agent(claude())), now);
        assert!(t.take_start());
    }

    #[test]
    fn an_invalid_base_is_dropped() {
        let mut t = Tracker::new(Instant::now());
        t.restore_base(Some("--output=x".into()));
        assert_eq!(t.base, None);
    }

    #[test]
    fn identify_cases() {
        assert_eq!(identify("node", &s(&["node", "/usr/lib/bin/claude"])).map(|k| k.key), Some("claude"));
        assert_eq!(identify("zsh", &s(&["-zsh"])), None);
        assert_eq!(identify("codex", &[]).map(|k| k.key), Some("codex"));
        assert_eq!(identify("/opt/bin/codex", &[]).map(|k| k.key), Some("codex"));
        assert_eq!(identify("python3", &s(&["python3", "-m", "aider"])).map(|k| k.key), Some("aider"));
    }

    #[test]
    fn sessions_are_named_after_their_task() {
        assert_eq!(session_label(claude(), "✳ Fix the login redirect"), "Fix the login redirect");
        assert_eq!(session_label(claude(), "⠐ Fix the login redirect "), "Fix the login redirect");
        assert_eq!(session_label(claude(), "✳ Claude Code"), "Claude Code");
        assert_eq!(session_label(claude(), "claude"), "Claude Code");
        assert_eq!(session_label(claude(), ""), "Claude Code");
        assert_eq!(session_label(claude(), "✳ "), "Claude Code");
        assert_eq!(session_label(claude(), "purr"), "Claude Code");
        assert_eq!(session_label(claude(), "a\u{7}b"), "ab");
    }

    #[test]
    fn resume() {
        assert_eq!(resume_command("claude", Some("abc-1")).as_deref(), Some("claude --resume abc-1"));
        assert_eq!(resume_command("claude", None).as_deref(), Some("claude --continue"));
        assert_eq!(resume_command("codex", None).as_deref(), Some("codex resume --last"));
        assert_eq!(resume_command("gemini", Some("x")).as_deref(), Some("gemini --resume x"));
        assert_eq!(resume_command("aider", None), None);
        assert_eq!(resume_command("claude", Some("a; rm -rf")).as_deref(), Some("claude --continue"));
    }

    #[test]
    fn quiet_output_means_done() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert!(t.on(Signal::Foreground(Foreground::Agent(claude())), t0));
        assert_eq!(t.state, AgentState::Working);
        t.on(Signal::Output, t0);
        assert!(!t.on(Signal::Tick, t0 + Duration::from_secs(2)));
        assert!(t.on(Signal::Tick, t0 + Duration::from_secs(3)));
        assert_eq!(t.state, AgentState::Done);
        assert!(t.on(Signal::Output, t0 + Duration::from_secs(4)));
        assert_eq!(t.state, AgentState::Working);
    }

    #[test]
    fn bell_waits_and_input_resumes() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        t.on(Signal::Foreground(Foreground::Agent(claude())), t0);
        assert!(t.on(Signal::Bell, t0 + Duration::from_secs(5)));
        assert_eq!(t.state, AgentState::Waiting);
        assert!(t.on(Signal::Input, t0 + Duration::from_secs(6)));
        assert_eq!(t.state, AgentState::Working);
        assert!(t.on(Signal::Foreground(Foreground::Shell), t0 + Duration::from_secs(7)));
        assert_eq!(t.state, AgentState::Shell);
        assert_eq!(t.kind, Some(claude()));
        assert!(t.on(Signal::Bell, t0 + Duration::from_secs(8)));
    }

    #[test]
    fn bell_in_plain_shell_is_ignored() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert!(!t.on(Signal::Bell, t0));
        assert_eq!(t.state, AgentState::Shell);
        assert!(!t.on(Signal::Foreground(Foreground::Program), t0));
    }

    #[test]
    fn hooks_override_heuristics() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert!(t.on(Signal::Hook(HookEvent::Idle, Some("sid".into())), t0));
        assert!(t.hooked);
        assert_eq!(t.session_id.as_deref(), Some("sid"));
        assert!(t.on(Signal::Hook(HookEvent::Working, None), t0));
        // Quiet output does not end a hooked turn.
        assert!(!t.on(Signal::Tick, t0 + Duration::from_secs(10)));
        assert!(t.on(Signal::Hook(HookEvent::Done, None), t0 + Duration::from_secs(11)));
        assert_eq!(t.session_id.as_deref(), Some("sid"));
        // Output after Done does not flip it back when hooked.
        assert!(!t.on(Signal::Output, t0 + Duration::from_secs(12)));
        assert_eq!(t.state, AgentState::Done);
        assert!(t.on(Signal::Foreground(Foreground::Shell), t0 + Duration::from_secs(13)));
        assert!(!t.hooked);
        assert_eq!(t.session_id.as_deref(), Some("sid"));
    }

    #[test]
    fn idle_ends_a_stuck_turn_quietly() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        t.on(Signal::Hook(HookEvent::Idle, None), t0);
        assert_eq!((t.state, t.unseen), (AgentState::Done, false));
        // Typed at a permission prompt, then interrupted or `/clear`ed: no Stop comes.
        t.on(Signal::Hook(HookEvent::Waiting, None), t0);
        t.on(Signal::Input, t0);
        assert_eq!(t.state, AgentState::Working);
        assert!(t.on(Signal::Hook(HookEvent::Idle, None), t0));
        assert_eq!((t.state, t.unseen), (AgentState::Done, false));
        assert_eq!(t.take_alert(t0 + Duration::from_secs(60)), None);
        // A finished turn keeps its `●` when the prompt goes idle.
        t.on(Signal::Hook(HookEvent::Working, None), t0);
        t.on(Signal::Hook(HookEvent::Done, None), t0);
        assert!(!t.on(Signal::Hook(HookEvent::Idle, None), t0));
        assert!(t.unseen);
    }

    #[test]
    fn done_stays_unseen_until_looked_at() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        t.on(Signal::Hook(HookEvent::Working, None), t0);
        assert!(!t.unseen);
        t.on(Signal::Hook(HookEvent::Done, None), t0);
        assert!(t.unseen);
        t.mark_seen();
        assert!(!t.unseen);
        // A new turn that finishes is news again.
        t.on(Signal::Hook(HookEvent::Working, None), t0);
        t.on(Signal::Hook(HookEvent::Done, None), t0);
        assert!(t.unseen);
        // Leaving Done drops it, seen or not.
        t.on(Signal::Foreground(Foreground::Shell), t0);
        assert!(!t.unseen);
    }

    #[test]
    fn turns_count_each_start() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert_eq!(t.turns, 0);
        t.on(Signal::Hook(HookEvent::Working, None), t0);
        t.on(Signal::Hook(HookEvent::Working, None), t0);
        assert_eq!(t.turns, 1);
        t.on(Signal::Hook(HookEvent::Done, None), t0);
        t.on(Signal::Hook(HookEvent::Working, None), t0);
        assert_eq!(t.turns, 2);
        assert_eq!(t.state.name(), "working");
    }

    #[test]
    fn alert_settle_and_cooldown() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut t = Tracker::new(t0);
        t.on(Signal::Hook(HookEvent::Waiting, None), t0);
        assert_eq!(t.take_alert(t0 + ms(1000)), None);
        assert_eq!(t.take_alert(t0 + ms(1500)), Some(AgentState::Waiting));
        // Once per entry.
        assert_eq!(t.take_alert(t0 + ms(2000)), None);
        // New entry inside the cooldown: suppressed while it holds.
        t.on(Signal::Hook(HookEvent::Working, None), t0 + ms(3000));
        t.on(Signal::Hook(HookEvent::Done, None), t0 + ms(4000));
        assert_eq!(t.take_alert(t0 + ms(6000)), None);
        // After the cooldown, a new entry alerts again.
        t.on(Signal::Hook(HookEvent::Working, None), t0 + ms(40_000));
        t.on(Signal::Hook(HookEvent::Done, None), t0 + ms(41_000));
        assert_eq!(t.take_alert(t0 + ms(41_500)), None);
        assert_eq!(t.take_alert(t0 + ms(42_500)), Some(AgentState::Done));
    }

    #[test]
    fn branch_from_head() {
        let dir = std::env::temp_dir().join(format!("purr-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::create_dir_all(dir.join("sub/deep")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/feat/x\n").unwrap();
        assert_eq!(git_branch(&dir.join("sub/deep")).as_deref(), Some("feat/x"));
        std::fs::write(dir.join(".git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(git_branch(&dir).as_deref(), Some("0123456"));
        // Worktree: .git is a file pointing at the real gitdir.
        let wt = dir.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("HEAD"), "ref: refs/heads/wt-branch\n").unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("wt-branch"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_is_the_repo_or_the_folder() {
        let dir = std::env::temp_dir().join(format!("purr-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = dir.join("lisa");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        std::fs::create_dir_all(dir.join("purr")).unwrap();
        assert_eq!(project_name(&repo.join("src/deep")), "lisa");
        assert_eq!(project_name(&repo), "lisa");
        assert_eq!(project_name(&dir.join("purr")), "purr");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn branch_ignores_special_files() {
        let dir = std::env::temp_dir().join(format!("purr-git-special-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        // A HEAD that is a device would hang or exhaust a plain read.
        std::os::unix::fs::symlink("/dev/zero", dir.join(".git/HEAD")).unwrap();
        assert_eq!(git_branch(&dir), None);
        // A FIFO would block the open itself.
        std::fs::remove_file(dir.join(".git/HEAD")).unwrap();
        let fifo = std::ffi::CString::new(dir.join(".git/HEAD").into_os_string().into_encoded_bytes()).unwrap();
        // SAFETY: `fifo` is a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(git_branch(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
