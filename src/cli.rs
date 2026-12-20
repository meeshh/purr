//! `purr agent|ws|sound|banner|hooks|hook|pane|snippet|--version …`: the command line side of the running app.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::HookEvent;
use crate::ipc::{self, Command};

const SUBCOMMANDS: &[&str] = &["agent", "ws", "sound", "banner", "hooks", "hook", "rebase-todo", "pane", "snippet"];

/// Runs a subcommand and returns its exit code, or None when the args are
/// not a purr subcommand (so `-psn_…` and no args still launch the GUI).
pub fn run(args: &[String]) -> Option<i32> {
    let sub = args.get(1)?.as_str();
    if matches!(sub, "--version" | "-V" | "version") {
        println!("purr {} · made by {}", env!("CARGO_PKG_VERSION"), env!("CARGO_PKG_AUTHORS"));
        return Some(0);
    }
    if !SUBCOMMANDS.contains(&sub) {
        return None;
    }
    let rest: Vec<&str> = args[2..].iter().map(String::as_str).collect();
    if sub == "hook" {
        hook(&rest, args.last().map_or("", String::as_str));
        return Some(0);
    }
    // git runs this as the sequence editor for the git view's history edits.
    if sub == "rebase-todo" {
        return Some(crate::git::todo::cli(&rest).map_or_else(
            |e| {
                eprintln!("purr: {e}");
                1
            },
            |()| 0,
        ));
    }
    Some(match dispatch(sub, &rest) {
        Ok(msg) => {
            if !msg.is_empty() {
                println!("{msg}");
            }
            0
        }
        Err(msg) => {
            eprintln!("purr: {msg}");
            1
        }
    })
}

fn dispatch(sub: &str, rest: &[&str]) -> Result<String, String> {
    match (sub, rest) {
        ("agent", ["on"]) => request(Command::Agent(true)),
        ("agent", ["off"]) => request(Command::Agent(false)),
        ("agent", ["default", v @ ("on" | "off")]) => setting(Command::AgentDefault(*v == "on")),
        ("sound", [v @ ("on" | "off")]) => setting(Command::Sound(*v == "on")),
        ("banner", [v @ ("on" | "off")]) => setting(Command::Banner(*v == "on")),
        ("ws", ["new", name]) => new_workspace(name, None),
        ("ws", ["new", name, dir]) => new_workspace(name, Some(dir)),
        ("ws", ["agent", branch]) => agent_workspace(branch, "claude"),
        ("ws", ["agent", branch, "--agent", key]) => agent_workspace(branch, key),
        ("hooks", ["install", which]) => install(which),
        ("pane", rest) => crate::cli_pane::dispatch(rest),
        ("snippet", rest) => crate::snippets::cli(rest),
        _ => Err(usage(sub)),
    }
}

fn usage(sub: &str) -> String {
    match sub {
        "agent" => "usage: purr agent on|off | purr agent default on|off",
        "ws" => "usage: purr ws new <name> [dir] | purr ws agent <branch> [--agent <key>]",
        "sound" => "usage: purr sound on|off",
        "banner" => "usage: purr banner on|off",
        _ => "usage: purr hooks install claude|codex|gemini",
    }
    .to_string()
}

fn socket() -> Option<PathBuf> {
    std::env::var_os("PURR_SOCKET").filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// Sends to the running purr and turns the reply line into a result.
pub(crate) fn request(cmd: Command) -> Result<String, String> {
    let path = socket().ok_or("run this inside purr")?;
    reply(ipc::send(&path, &cmd).map_err(|e| format!("cannot reach purr: {e}"))?)
}

fn reply(line: String) -> Result<String, String> {
    match line.strip_prefix("error\t") {
        Some(msg) => Err(msg.to_string()),
        None if line == "ok" => Ok(String::new()),
        None => Ok(line),
    }
}

/// Settings go to the running app if there is one, else straight into state.toml.
fn setting(cmd: Command) -> Result<String, String> {
    if socket().is_some() {
        return request(cmd);
    }
    let mut state = crate::state::load();
    match cmd {
        Command::AgentDefault(v) => state.agent_default = v,
        Command::Sound(v) => state.sound = v,
        Command::Banner(v) => state.banner = v,
        _ => unreachable!(),
    }
    crate::state::save(&state).map_err(|e| format!("cannot save state: {e}"))?;
    Ok(String::new())
}

fn new_workspace(name: &str, dir: Option<&str>) -> Result<String, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let dir = match dir {
        Some(d) => cwd.join(d),
        None => cwd,
    };
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let from_pane = std::env::var("PURR_PANE").ok().and_then(|p| p.parse().ok());
    request(Command::NewWorkspace { name: name.to_string(), dir, from_pane })
}

/// Makes a git worktree for `branch` and asks the running purr to open a workspace in it.
fn agent_workspace(branch: &str, agent: &str) -> Result<String, String> {
    if crate::agents::by_key(agent).is_none() {
        return Err(format!("unknown agent {agent}"));
    }
    let path = socket().ok_or("run this inside purr")?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let wt = crate::git::worktree::create(&cwd, branch)?;
    let from_pane = std::env::var("PURR_PANE").ok().and_then(|p| p.parse().ok());
    let cmd = Command::AgentWorkspace {
        branch: wt.branch.clone(),
        dir: wt.path.clone(),
        repo: wt.repo,
        base: wt.base,
        agent: agent.to_string(),
        from_pane,
    };
    let sent = ipc::send(&path, &cmd).map_err(|e| format!("cannot reach purr: {e}")).and_then(reply);
    match sent {
        Ok(_) => Ok(format!("worktree at {}", wt.path.display())),
        Err(e) => Err(format!("{e} (worktree left at {})", wt.path.display())),
    }
}

// ---- hooks (called by the agents) ----

/// Always quiet, always quick, always success: an agent must never notice us.
fn hook(rest: &[&str], last_arg: &str) {
    let (Some(path), Some(pane)) = (socket(), std::env::var("PURR_PANE").ok().and_then(|p| p.parse::<u64>().ok())) else {
        return;
    };
    let Some(&which) = rest.first() else { return };
    let which = which.to_string();
    let last_arg = last_arg.to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let parsed = match which.as_str() {
            "claude" => {
                let mut input = String::new();
                let _ = std::io::stdin().take(1 << 20).read_to_string(&mut input);
                parse_claude_hook(&input)
            }
            "codex" => parse_codex_hook(&last_arg),
            _ => None,
        };
        if let Some((event, session)) = parsed {
            let _ = ipc::send(&path, &Command::Hook { pane, agent: which, event, session });
        }
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(Duration::from_millis(900));
}

fn parse_claude_hook(input: &str) -> Option<(HookEvent, Option<String>)> {
    let v: Value = serde_json::from_str(input).ok()?;
    let event = match v.get("hook_event_name")?.as_str()? {
        "SessionStart" => HookEvent::Started,
        "UserPromptSubmit" | "PreToolUse" => HookEvent::Working,
        "Notification" => HookEvent::Waiting,
        "Stop" => HookEvent::Done,
        _ => return None,
    };
    let session = v.get("session_id").and_then(Value::as_str).map(str::to_string);
    Some((event, session))
}

fn parse_codex_hook(arg: &str) -> Option<(HookEvent, Option<String>)> {
    let v: Value = serde_json::from_str(arg).ok()?;
    if v.get("type")?.as_str()? != "agent-turn-complete" {
        return None;
    }
    let session = v.get("thread-id").and_then(Value::as_str).map(str::to_string);
    Some((HookEvent::Done, session))
}

// ---- hooks install ----

fn install(which: &str) -> Result<String, String> {
    let exe = if crate::flatpak::is_flatpak() {
        // The agent runs on the host, where the binary's path inside the sandbox means nothing.
        crate::flatpak::HOOK_COMMAND.to_string()
    } else {
        std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy().into_owned()
    };
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
    match which {
        "claude" => install_claude(&home.join(".claude/settings.json"), &exe),
        "codex" => install_codex(&home.join(".codex/config.toml"), &exe),
        "gemini" => Err("gemini hooks are not supported yet".to_string()),
        _ => Err(usage("hooks")),
    }
}

/// Copies `path` to `<path>.purr-bak-<unix time>` before purr changes it.
fn backup(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let bak = crate::files::sibling(path, &format!(".purr-bak-{secs}"));
    std::fs::copy(path, &bak).map_err(|e| format!("cannot back up {}: {e}", path.display()))?;
    Ok(())
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    crate::files::write_atomic(path, text, 0o600).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn install_claude(path: &Path, exe: &str) -> Result<String, String> {
    let current = match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => {
            serde_json::from_str(&text).map_err(|e| format!("{} is not valid JSON: {e}", path.display()))?
        }
        _ => json!({}),
    };
    let merged = merge_claude_hooks(current.clone(), exe);
    if merged == current && path.exists() {
        return Ok(format!("claude hooks already installed in {}", path.display()));
    }
    backup(path)?;
    let text = serde_json::to_string_pretty(&merged).map_err(|e| e.to_string())?;
    write_file(path, &format!("{text}\n"))?;
    Ok(format!("installed claude hooks in {}", path.display()))
}

const CLAUDE_EVENTS: &[&str] = &["SessionStart", "UserPromptSubmit", "PreToolUse", "Notification", "Stop"];

/// Quotes `s` for a POSIX shell: Claude Code runs hook commands through one.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The hook command for Claude Code, with the binary's path quoted. The Flatpak's `flatpak run <id>`
/// is a command with arguments, not a path, and is left as it is.
fn claude_hook_command(exe: &str) -> String {
    if exe == crate::flatpak::HOOK_COMMAND { format!("{exe} hook claude") } else { format!("{} hook claude", shell_quote(exe)) }
}

/// Adds purr's hook to each event, keeping whatever is already there. Idempotent.
/// An entry from an older purr, with the path unquoted, is updated in place.
pub fn merge_claude_hooks(mut settings: Value, exe: &str) -> Value {
    let command = claude_hook_command(exe);
    let legacy = format!("{exe} hook claude");
    if !settings.is_object() {
        settings = json!({});
    }
    let root = settings.as_object_mut().expect("object");
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    let hooks = hooks.as_object_mut().expect("object");
    for event in CLAUDE_EVENTS {
        let list = hooks.entry(*event).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let list = list.as_array_mut().expect("array");
        let mut present = false;
        let commands = list.iter_mut().filter_map(|entry| entry.get_mut("hooks")?.as_array_mut()).flatten();
        for cmd in commands.filter_map(|h| h.get_mut("command")) {
            if cmd.as_str() == Some(legacy.as_str()) {
                *cmd = json!(command);
            }
            present |= cmd.as_str() == Some(command.as_str());
        }
        if !present {
            list.push(json!({ "matcher": "", "hooks": [{ "type": "command", "command": command }] }));
        }
    }
    settings
}

fn install_codex(path: &Path, exe: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let line = codex_notify_line(exe);
    let table: toml::Table = text.parse().map_err(|e| format!("{} is not valid TOML: {e}", path.display()))?;
    if let Some(existing) = table.get("notify") {
        let ours: toml::Table = line.parse().expect("valid toml");
        return if Some(existing) == ours.get("notify") {
            Ok(format!("codex notify already set in {}", path.display()))
        } else {
            Err(format!("{} already sets `notify`; not touching it", path.display()))
        };
    }
    backup(path)?;
    // A top-level key has to come before the first [table].
    write_file(path, &format!("{line}\n{text}"))?;
    Ok(format!("set codex notify in {}", path.display()))
}

fn codex_notify_line(exe: &str) -> String {
    let quoted = |s: &str| serde_json::to_string(s).expect("string");
    let program = if exe == crate::flatpak::HOOK_COMMAND { exe.split(' ').map(quoted).collect() } else { vec![quoted(exe)] };
    format!("notify = [{}, \"hook\", \"codex\"]", program.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_is_idempotent_and_keeps_existing() {
        let existing = json!({
            "theme": "dark",
            "hooks": { "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": "say done" }] }] }
        });
        let once = merge_claude_hooks(existing, "/x/purr");
        let twice = merge_claude_hooks(once.clone(), "/x/purr");
        assert_eq!(once, twice);
        assert_eq!(once["theme"], "dark");
        let stop = once["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["hooks"][0]["command"], "say done");
        assert_eq!(stop[1]["hooks"][0]["command"], "'/x/purr' hook claude");
        for e in CLAUDE_EVENTS {
            assert!(once["hooks"][*e].is_array());
        }
    }

    #[test]
    fn hook_path_is_shell_quoted() {
        assert_eq!(claude_hook_command("/Users/J Smith/bin/purr"), "'/Users/J Smith/bin/purr' hook claude");
        assert_eq!(claude_hook_command("/a/it's;x/purr"), r"'/a/it'\''s;x/purr' hook claude");
    }

    #[test]
    fn flatpak_hook_command_is_not_quoted_as_one_program() {
        let run = crate::flatpak::HOOK_COMMAND;
        assert_eq!(claude_hook_command(run), "flatpak run io.github.meeshh.purr hook claude");
        let t: toml::Table = codex_notify_line(run).parse().unwrap();
        let argv: Vec<&str> = t["notify"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(argv, ["flatpak", "run", "io.github.meeshh.purr", "hook", "codex"]);
    }

    #[test]
    fn merge_upgrades_unquoted_hooks() {
        let old = json!({ "hooks": { "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": "/x/purr hook claude" }] }] } });
        let merged = merge_claude_hooks(old, "/x/purr");
        let stop = merged["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 1);
        assert_eq!(stop[0]["hooks"][0]["command"], "'/x/purr' hook claude");
    }

    #[test]
    fn claude_hook_events() {
        let (e, s) = parse_claude_hook(r#"{"hook_event_name":"Stop","session_id":"s1"}"#).unwrap();
        assert_eq!((e, s.as_deref()), (HookEvent::Done, Some("s1")));
        assert!(parse_claude_hook(r#"{"hook_event_name":"Other"}"#).is_none());
    }

    #[test]
    fn codex_hook_and_line() {
        assert!(parse_codex_hook(r#"{"type":"agent-turn-complete"}"#).is_some());
        assert!(parse_codex_hook(r#"{"type":"x"}"#).is_none());
        let t: toml::Table = codex_notify_line("/a b/purr").parse().unwrap();
        assert_eq!(t["notify"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn non_subcommands_launch_the_gui() {
        assert_eq!(run(&["purr".into(), "-psn_0_1".into()]), None);
        assert_eq!(run(&["purr".into()]), None);
    }
}
