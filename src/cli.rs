//! `purr agent|ws|sound|banner|hooks|hook|pane|snippet|--version …`: the command line side of the running app.

use std::path::PathBuf;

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
        crate::hooks::hook(&rest, args.last().map_or("", String::as_str));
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
        ("hooks", ["install", which]) => crate::hooks::install::install(which),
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

pub(crate) fn socket() -> Option<PathBuf> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_subcommands_launch_the_gui() {
        assert_eq!(run(&["purr".into(), "-psn_0_1".into()]), None);
        assert_eq!(run(&["purr".into()]), None);
    }
}
