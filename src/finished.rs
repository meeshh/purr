//! Long commands that end in a pane you aren't looking at: which ones are worth an alert, and
//! what the alert says. Pure logic; the window decides who is looking.

use std::time::{Duration, Instant};

use crate::pane::PaneId;

/// A command that ran at least this long gets an alert when it ends out of sight.
pub const LONG_COMMAND: Duration = Duration::from_secs(10);
/// The most characters of a command's name shown in the banner.
const LABEL_MAX: usize = 24;

/// A command between its output starting (`133;C`) and its end (`133;D`).
#[derive(Debug)]
pub struct Run {
    pub since: Instant,
    /// The command line, read from where the prompt ended (`133;B`) to where Enter was pressed.
    pub line: String,
    /// Whether the alternate screen was on at any point.
    pub alt_screen: bool,
}

/// A command that has just ended, as the PTY reader saw it.
#[derive(Debug)]
pub struct Ended {
    pub ran: Duration,
    pub line: String,
    pub exit: Option<i32>,
    pub alt_screen: bool,
}

/// The command's name: its first word past any `NAME=value` prefixes, without its folder.
/// Control characters are dropped, since a command line is untrusted text.
pub fn command_label(line: &str) -> Option<String> {
    let word = line.split_whitespace().find(|w| !is_assignment(w))?;
    let name = word.rsplit('/').next().unwrap_or(word);
    let label: String = name.chars().filter(|c| !c.is_control()).take(LABEL_MAX).collect();
    (!label.is_empty()).then_some(label)
}

/// `NAME=value`: an `=` before any `/`.
fn is_assignment(word: &str) -> bool {
    word.find('=').is_some_and(|eq| word.find('/').is_none_or(|slash| eq < slash))
}

/// What decides whether a finished command is announced.
pub struct Verdict {
    pub ran: Duration,
    /// You are looking at the pane.
    pub seen: bool,
    /// An agent ran it (agents have their own alerts).
    pub agent: bool,
    pub alt_screen: bool,
}

pub fn should_alert(v: &Verdict) -> bool {
    v.ran >= LONG_COMMAND && !v.seen && !v.agent && !v.alt_screen
}

/// A banner and sound for a finished command.
#[derive(Debug, PartialEq, Eq)]
pub struct CommandAlert {
    pub pane: PaneId,
    pub label: String,
    pub exit: Option<i32>,
    /// The workspace, and its branch when there is one: "workspace" or "workspace / branch".
    pub place: String,
}

impl CommandAlert {
    pub fn failed(&self) -> bool {
        self.exit.is_some_and(|c| c != 0)
    }

    pub fn sound(&self) -> &'static str {
        if self.failed() { "Basso" } else { "Pop" }
    }

    pub fn title(&self) -> String {
        format!("{} {}", self.label, if self.failed() { "failed" } else { "finished" })
    }

    pub fn body(&self) -> String {
        match self.exit {
            Some(code) => format!("exit {code} · {}", self.place),
            None => self.place.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(ran: Duration) -> Verdict {
        Verdict { ran, seen: false, agent: false, alt_screen: false }
    }

    fn alert(exit: Option<i32>, place: &str) -> CommandAlert {
        CommandAlert { pane: 1, label: "cargo".into(), exit, place: place.into() }
    }

    #[test]
    fn threshold() {
        assert!(!should_alert(&verdict(Duration::from_millis(9900))));
        assert!(should_alert(&verdict(Duration::from_secs(10))));
    }

    #[test]
    fn skips_seen_agents_and_full_screen() {
        let long = Duration::from_secs(60);
        assert!(!should_alert(&Verdict { seen: true, ..verdict(long) }));
        assert!(!should_alert(&Verdict { agent: true, ..verdict(long) }));
        assert!(!should_alert(&Verdict { alt_screen: true, ..verdict(long) }));
    }

    #[test]
    fn labels() {
        assert_eq!(command_label("cargo test").as_deref(), Some("cargo"));
        assert_eq!(command_label("FOO=1 /usr/bin/npm i").as_deref(), Some("npm"));
        assert_eq!(command_label("./run.sh a=b").as_deref(), Some("run.sh"));
        assert_eq!(command_label("ec\x1bho hi").as_deref(), Some("echo"));
        assert_eq!(command_label(&"x".repeat(50)).map(|l| l.chars().count()), Some(LABEL_MAX));
        assert_eq!(command_label(""), None);
        assert_eq!(command_label("   "), None);
        assert_eq!(command_label("FOO=1"), None);
    }

    #[test]
    fn titles_and_bodies() {
        assert_eq!(alert(Some(0), "api").title(), "cargo finished");
        assert_eq!(alert(Some(0), "api").body(), "exit 0 · api");
        assert_eq!(alert(Some(1), "api / main").title(), "cargo failed");
        assert_eq!(alert(Some(1), "api / main").body(), "exit 1 · api / main");
        assert_eq!(alert(None, "api").title(), "cargo finished");
        assert_eq!(alert(None, "api / main").body(), "api / main");
    }

    #[test]
    fn sounds() {
        assert_eq!(alert(Some(0), "").sound(), "Pop");
        assert_eq!(alert(Some(1), "").sound(), "Basso");
        assert_eq!(alert(None, "").sound(), "Pop");
    }
}
