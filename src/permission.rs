//! Claude Code permission requests held open while a banner offers Allow and Deny.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// How long a request waits for an answer before Claude shows its own prompt.
pub const WAIT: Duration = Duration::from_secs(60);

/// The longest banner text shown, in characters, before it is cut.
pub const SHOWN_MAX: usize = 160;
/// The longest tool name shown.
const TOOL_MAX: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Allow => "allow",
            Decision::Deny => "deny",
        }
    }

    pub fn parse(s: &str) -> Option<Decision> {
        match s {
            "allow" => Some(Decision::Allow),
            "deny" => Some(Decision::Deny),
            _ => None,
        }
    }
}

/// Drops control characters (but keeps newline and tab) and invisible direction marks, then
/// turns line breaks into " ↵ " and tabs into spaces.
fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push_str(" ↵ "),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' => {}
            c => out.push(c),
        }
    }
    out
}

/// The banner's text for a request, and whether all of it fits (so Allow is offered).
/// Both parts come from the agent and the command it wants to run, so they are untrusted.
pub fn banner_text(tool: &str, detail: &str) -> (String, bool) {
    let tool: String = clean(tool).chars().take(TOOL_MAX).collect();
    let detail = clean(detail);
    let text = if detail.is_empty() { tool } else { format!("{tool}: {detail}") };
    if text.chars().count() <= SHOWN_MAX {
        return (text, true);
    }
    let cut: String = text.chars().take(SHOWN_MAX).collect();
    (format!("{cut}… (too long — open purr to review)"), false)
}

struct Pending {
    pane: u64,
    reply: Sender<String>,
    since: Instant,
}

/// Requests whose hook is still waiting for a reply.
#[derive(Default)]
pub struct Requests {
    next: u64,
    open: HashMap<u64, Pending>,
}

impl Requests {
    pub fn add(&mut self, pane: u64, reply: Sender<String>, now: Instant) -> u64 {
        self.next += 1;
        self.open.insert(self.next, Pending { pane, reply, since: now });
        self.next
    }

    /// Replies to a request (`ok` for no decision) and forgets it. Returns whether it was open.
    pub fn answer(&mut self, id: u64, d: Option<Decision>) -> bool {
        let Some(p) = self.open.remove(&id) else { return false };
        let _ = p.reply.send(d.map_or("ok", Decision::as_str).to_string());
        true
    }

    /// Removes and returns the requests that ran out of time, or whose pane is in view or gone.
    /// Those two are answered `ok`; an expired one just loses its sender, since the hook has given up.
    pub fn due(&mut self, now: Instant, in_view: impl Fn(u64) -> bool) -> Vec<u64> {
        let ids: Vec<u64> =
            self.open.iter().filter(|(_, p)| now.duration_since(p.since) >= WAIT || in_view(p.pane)).map(|(id, _)| *id).collect();
        for id in &ids {
            let Some(p) = self.open.remove(id) else { continue };
            if now.duration_since(p.since) < WAIT {
                let _ = p.reply.send("ok".to_string());
            }
        }
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn decisions_parse() {
        assert_eq!(Decision::parse("allow"), Some(Decision::Allow));
        assert_eq!(Decision::parse("deny"), Some(Decision::Deny));
        assert_eq!(Decision::parse("ok"), None);
        assert_eq!(Decision::Deny.as_str(), "deny");
    }

    #[test]
    fn text_is_cleaned() {
        let (t, fits) = banner_text("Ba\u{7}sh", "echo \u{202E}hi\u{200B}\nls\tx\u{1b}[31m");
        assert_eq!(t, "Bash: echo hi ↵ ls x[31m");
        assert!(fits);
        assert_eq!(banner_text("Read", "").0, "Read");
        let tool = "t".repeat(60);
        assert_eq!(banner_text(&tool, "").0.chars().count(), 40);
    }

    #[test]
    fn long_text_is_cut() {
        let (t, fits) = banner_text("Bash", &"x".repeat(500));
        assert!(!fits);
        assert!(t.ends_with("… (too long — open purr to review)"));
        assert!(t.starts_with("Bash: xxx"));
        assert_eq!(t.chars().count(), SHOWN_MAX + "… (too long — open purr to review)".chars().count());
        let (_, fits) = banner_text("Bash", &"x".repeat(SHOWN_MAX - 6));
        assert!(fits);
    }

    #[test]
    fn answers_reach_the_hook() {
        let mut r = Requests::default();
        let (tx, rx) = mpsc::channel();
        let id = r.add(1, tx, Instant::now());
        assert!(r.answer(id, Some(Decision::Allow)));
        assert_eq!(rx.recv().unwrap(), "allow");
        assert!(!r.answer(id, None));
        let (tx, rx) = mpsc::channel();
        let id = r.add(1, tx, Instant::now());
        assert!(r.answer(id, None));
        assert_eq!(rx.recv().unwrap(), "ok");
    }

    #[test]
    fn due_on_timeout_and_in_view() {
        let mut r = Requests::default();
        let t0 = Instant::now();
        let (a, rx_a) = mpsc::channel();
        let (b, rx_b) = mpsc::channel();
        let (c, rx_c) = mpsc::channel();
        let ia = r.add(1, a, t0);
        let ib = r.add(2, b, t0);
        let ic = r.add(3, c, t0);
        assert!(r.due(t0, |_| false).is_empty());
        assert_eq!(r.due(t0, |p| p == 2), vec![ib]);
        assert_eq!(rx_b.recv().unwrap(), "ok");
        let mut late = r.due(t0 + WAIT, |_| false);
        late.sort_unstable();
        assert_eq!(late, vec![ia, ic]);
        assert!(rx_a.recv().is_err());
        assert!(rx_c.recv().is_err());
    }
}
