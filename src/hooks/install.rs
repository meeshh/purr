//! `purr hooks install claude|codex|gemini`: adds purr's hook to the agent's own config.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub fn install(which: &str) -> Result<String, String> {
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
        _ => Err("usage: purr hooks install claude|codex|gemini".to_string()),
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

/// The events purr hooks, each with the hook timeout in seconds where it needs one. The permission request
/// waits for the user, so it outlives Claude's default.
const CLAUDE_EVENTS: &[(&str, Option<u64>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", None),
    ("PreToolUse", None),
    ("Notification", None),
    ("Stop", None),
    ("PermissionRequest", Some(90)),
];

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
    for (event, timeout) in CLAUDE_EVENTS {
        let list = hooks.entry(*event).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        merge_event(list.as_array_mut().expect("array"), (&command, &legacy), *timeout);
    }
    settings
}

/// Makes sure one event's entries hold purr's command (with `timeout`, when it has one) exactly once.
fn merge_event(list: &mut Vec<Value>, (command, legacy): (&str, &str), timeout: Option<u64>) {
    let mut present = false;
    let hooks = list.iter_mut().filter_map(|entry| entry.get_mut("hooks")?.as_array_mut()).flatten();
    for hook in hooks {
        let Some(cmd) = hook.get("command").and_then(Value::as_str) else { continue };
        if cmd != command && cmd != legacy {
            continue;
        }
        present = true;
        hook["command"] = json!(command);
        if let Some(secs) = timeout.filter(|&secs| hook.get("timeout") != Some(&json!(secs))) {
            hook["timeout"] = json!(secs);
        }
    }
    if present {
        return;
    }
    let mut hook = json!({ "type": "command", "command": command });
    if let Some(secs) = timeout {
        hook["timeout"] = json!(secs);
    }
    list.push(json!({ "matcher": "", "hooks": [hook] }));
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
        for (e, _) in CLAUDE_EVENTS {
            assert!(once["hooks"][*e].is_array());
        }
    }

    #[test]
    fn merge_adds_permission_request_once_with_timeout() {
        let existing =
            json!({ "hooks": { "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": "'/x/purr' hook claude" }] }] } });
        let once = merge_claude_hooks(existing, "/x/purr");
        let list = once["hooks"]["PermissionRequest"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["hooks"][0]["command"], "'/x/purr' hook claude");
        assert_eq!(list[0]["hooks"][0]["timeout"], 90);
        assert!(once["hooks"]["Stop"][0]["hooks"][0].get("timeout").is_none());
        assert_eq!(merge_claude_hooks(once.clone(), "/x/purr"), once);
    }

    #[test]
    fn merge_sets_a_missing_timeout_without_duplicating() {
        let old = json!({ "hooks": { "PermissionRequest": [{ "matcher": "", "hooks": [{ "type": "command", "command": "/x/purr hook claude" }] }] } });
        let merged = merge_claude_hooks(old, "/x/purr");
        let list = merged["hooks"]["PermissionRequest"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["hooks"][0]["command"], "'/x/purr' hook claude");
        assert_eq!(list[0]["hooks"][0]["timeout"], 90);
        let wrong = json!({ "hooks": { "PermissionRequest": [{ "matcher": "", "hooks": [{ "type": "command", "command": "'/x/purr' hook claude", "timeout": 5 }] }] } });
        assert_eq!(merge_claude_hooks(wrong, "/x/purr")["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 90);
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
    fn codex_line() {
        let t: toml::Table = codex_notify_line("/a b/purr").parse().unwrap();
        assert_eq!(t["notify"].as_array().unwrap().len(), 3);
    }
}
