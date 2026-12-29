//! `purr hook <agent>`: what the agents call, and `purr hooks install` (see [`install`]).

pub mod install;

use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::HookEvent;
use crate::ipc::{self, Command};
use crate::permission::{self, Decision};

/// What a hook's input turned into.
enum Parsed {
    Event(HookEvent, Option<String>),
    Permission { tool: String, detail: String },
}

/// What the worker thread reports to the main thread.
enum Msg {
    Done,
    /// A permission request is out: the answer may take a while.
    Waiting,
    Decision(Option<Decision>),
}

/// The longest detail the hook sends; the app cleans and cuts it further.
const DETAIL_MAX: usize = 2000;

/// Where and for whom a hook call reports.
struct Call {
    path: PathBuf,
    pane: u64,
    agent: String,
    last_arg: String,
}

/// Always quiet, always quick, always success: an agent must never notice us.
/// The one exception is a permission request, which waits for the banner's answer.
pub fn hook(rest: &[&str], last_arg: &str) {
    let (Some(path), Some(pane)) = (crate::cli::socket(), std::env::var("PURR_PANE").ok().and_then(|p| p.parse::<u64>().ok())) else {
        return;
    };
    let Some(&agent) = rest.first() else { return };
    let call = Call { path, pane, agent: agent.to_string(), last_arg: last_arg.to_string() };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || work(&call, &tx));
    let mut msg = rx.recv_timeout(Duration::from_millis(900));
    if matches!(msg, Ok(Msg::Waiting)) {
        msg = rx.recv_timeout(permission::WAIT + Duration::from_secs(10));
    }
    if let Ok(Msg::Decision(Some(d))) = msg {
        println!("{}", decision_json(d));
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
}

fn work(call: &Call, tx: &Sender<Msg>) {
    let parsed = match call.agent.as_str() {
        "claude" => parse_claude_hook(&read_stdin()),
        "gemini" => parse_gemini_hook(&read_stdin()),
        "codex" => parse_codex_hook(&call.last_arg),
        _ => None,
    };
    match parsed {
        Some(Parsed::Event(event, session)) => {
            let cmd = Command::Hook { pane: call.pane, agent: call.agent.clone(), event, session };
            let _ = ipc::send(&call.path, &cmd);
        }
        Some(Parsed::Permission { tool, detail }) => {
            let _ = tx.send(Msg::Waiting);
            let cmd = Command::Permission { pane: call.pane, agent: call.agent.clone(), tool, detail };
            let reply = ipc::send_timeout(&call.path, &cmd, permission::WAIT + Duration::from_secs(5));
            let _ = tx.send(Msg::Decision(reply.ok().and_then(|r| Decision::parse(&r))));
            return;
        }
        None => {}
    }
    let _ = tx.send(Msg::Done);
}

fn read_stdin() -> String {
    let mut input = String::new();
    let _ = std::io::stdin().take(1 << 20).read_to_string(&mut input);
    input
}

/// What Claude Code reads on stdout to skip its own prompt.
fn decision_json(d: Decision) -> String {
    let mut decision = json!({ "behavior": d.as_str() });
    if d == Decision::Deny {
        decision["message"] = json!("Denied from purr");
    }
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } }).to_string()
}

fn parse_claude_hook(input: &str) -> Option<Parsed> {
    let v: Value = serde_json::from_str(input).ok()?;
    let event = match v.get("hook_event_name")?.as_str()? {
        // An interrupt or an API error ends a turn without a `Stop`.
        "SessionStart" | "Interrupt" | "StopFailure" => HookEvent::Idle,
        "UserPromptSubmit" | "PreToolUse" => HookEvent::Working,
        "Notification" => notification_event(&v)?,
        "Stop" => HookEvent::Done,
        "PermissionRequest" => {
            let tool = v.get("tool_name").and_then(Value::as_str).unwrap_or("").to_string();
            return Some(Parsed::Permission { tool, detail: tool_detail(v.get("tool_input")) });
        }
        _ => return None,
    };
    let session = v.get("session_id").and_then(Value::as_str).map(str::to_string);
    Some(Parsed::Event(event, session))
}

fn parse_gemini_hook(input: &str) -> Option<Parsed> {
    let v: Value = serde_json::from_str(input).ok()?;
    let event = match v.get("hook_event_name")?.as_str()? {
        "SessionStart" => HookEvent::Idle,
        "BeforeAgent" | "BeforeTool" => HookEvent::Working,
        "Notification" => HookEvent::Waiting,
        "AfterAgent" => HookEvent::Done,
        _ => return None,
    };
    let session = v.get("session_id").and_then(Value::as_str).map(str::to_string);
    Some(Parsed::Event(event, session))
}

/// Claude's notifications: a prompt idle for a minute means it's at its prompt, not that it wants you
/// (before 2.1.335 it's also the only sign of an interrupt); a login note is nothing; the rest ask for you.
fn notification_event(v: &Value) -> Option<HookEvent> {
    match v.get("notification_type").and_then(Value::as_str) {
        Some("idle_prompt") => Some(HookEvent::Idle),
        Some("auth_success") => None,
        _ => Some(HookEvent::Waiting),
    }
}

/// The one string of a tool's input worth showing: its command, file, address or search.
fn tool_detail(input: Option<&Value>) -> String {
    let keys = ["command", "file_path", "notebook_path", "url", "pattern", "query"];
    let found = keys.iter().find_map(|k| input?.get(k)?.as_str());
    found.unwrap_or("").chars().take(DETAIL_MAX).collect()
}

fn parse_codex_hook(arg: &str) -> Option<Parsed> {
    let v: Value = serde_json::from_str(arg).ok()?;
    if v.get("type")?.as_str()? != "agent-turn-complete" {
        return None;
    }
    let session = v.get("thread-id").and_then(Value::as_str).map(str::to_string);
    Some(Parsed::Event(HookEvent::Done, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_hook_events() {
        let Some(Parsed::Event(e, s)) = parse_claude_hook(r#"{"hook_event_name":"Stop","session_id":"s1"}"#) else {
            panic!("not an event");
        };
        assert_eq!((e, s.as_deref()), (HookEvent::Done, Some("s1")));
        assert!(parse_claude_hook(r#"{"hook_event_name":"Other"}"#).is_none());
    }

    #[test]
    fn gemini_hook_events() {
        let cases = [
            ("SessionStart", HookEvent::Idle),
            ("BeforeAgent", HookEvent::Working),
            ("BeforeTool", HookEvent::Working),
            ("Notification", HookEvent::Waiting),
            ("AfterAgent", HookEvent::Done),
        ];
        for (name, want) in cases {
            let input = format!(r#"{{"hook_event_name":"{name}","session_id":"g1"}}"#);
            let Some(Parsed::Event(e, s)) = parse_gemini_hook(&input) else { panic!("{name}: not an event") };
            assert_eq!((e, s.as_deref()), (want, Some("g1")), "{name}");
        }
        assert!(parse_gemini_hook(r#"{"hook_event_name":"AfterTool"}"#).is_none());
        assert!(parse_gemini_hook("not json").is_none());
    }

    fn event_of(input: &str) -> Option<HookEvent> {
        match parse_claude_hook(input) {
            Some(Parsed::Event(e, _)) => Some(e),
            _ => None,
        }
    }

    #[test]
    fn idle_prompts_and_restarts_are_not_waiting() {
        let n = |t: &str| event_of(&format!(r#"{{"hook_event_name":"Notification","notification_type":"{t}"}}"#));
        assert_eq!(n("idle_prompt"), Some(HookEvent::Idle));
        assert_eq!(n("permission_prompt"), Some(HookEvent::Waiting));
        assert_eq!(n("auth_success"), None);
        assert_eq!(event_of(r#"{"hook_event_name":"Notification"}"#), Some(HookEvent::Waiting));
        assert_eq!(event_of(r#"{"hook_event_name":"SessionStart","source":"clear"}"#), Some(HookEvent::Idle));
    }

    #[test]
    fn turns_cut_short_go_idle() {
        let interrupt = r#"{"hook_event_name":"Interrupt","session_id":"s","source":"user","reason":"stop","via":"terminal"}"#;
        assert_eq!(event_of(interrupt), Some(HookEvent::Idle));
        let failure = r#"{"hook_event_name":"StopFailure","session_id":"s","error":"rate_limit"}"#;
        assert_eq!(event_of(failure), Some(HookEvent::Idle));
    }

    fn permission_of(input: &str) -> (String, String) {
        match parse_claude_hook(input) {
            Some(Parsed::Permission { tool, detail }) => (tool, detail),
            _ => panic!("not a permission request"),
        }
    }

    #[test]
    fn permission_request_details() {
        let bash = r#"{"hook_event_name":"PermissionRequest","session_id":"s","tool_name":"Bash","tool_input":{"command":"rm -rf x","description":"d"}}"#;
        assert_eq!(permission_of(bash), ("Bash".into(), "rm -rf x".into()));
        let edit = r#"{"hook_event_name":"PermissionRequest","tool_name":"Edit","tool_input":{"file_path":"/a/b.rs","old_string":"x"}}"#;
        assert_eq!(permission_of(edit), ("Edit".into(), "/a/b.rs".into()));
        let other = r#"{"hook_event_name":"PermissionRequest","tool_name":"mcp__x","tool_input":{"n":1}}"#;
        assert_eq!(permission_of(other), ("mcp__x".into(), String::new()));
    }

    #[test]
    fn permission_detail_is_capped() {
        let long =
            format!(r#"{{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{{"command":"{}"}}}}"#, "a".repeat(5000));
        assert_eq!(permission_of(&long).1.chars().count(), DETAIL_MAX);
    }

    #[test]
    fn decision_json_for_both_decisions() {
        let allow: Value = serde_json::from_str(&decision_json(Decision::Allow)).unwrap();
        assert_eq!(allow["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        assert_eq!(allow["hookSpecificOutput"]["decision"]["behavior"], "allow");
        let deny: Value = serde_json::from_str(&decision_json(Decision::Deny)).unwrap();
        assert_eq!(deny["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        assert_eq!(deny["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(deny["hookSpecificOutput"]["decision"]["message"], "Denied from purr");
    }

    #[test]
    fn codex_hook() {
        assert!(matches!(parse_codex_hook(r#"{"type":"agent-turn-complete"}"#), Some(Parsed::Event(..))));
        assert!(parse_codex_hook(r#"{"type":"x"}"#).is_none());
    }
}
