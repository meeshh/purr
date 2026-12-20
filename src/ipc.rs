//! The control socket: one tab-separated request line per connection, one reply line.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use winit::event_loop::EventLoopProxy;

use crate::agents::HookEvent;
use crate::pane::UserEvent;
use crate::permission;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Agent(bool),
    AgentDefault(bool),
    NewWorkspace {
        name: String,
        dir: PathBuf,
        from_pane: Option<u64>,
    },
    /// A workspace on a git worktree that `purr ws agent` already created, with `agent` typed (not run) in it.
    AgentWorkspace {
        branch: String,
        dir: PathBuf,
        repo: PathBuf,
        base: String,
        agent: String,
        from_pane: Option<u64>,
    },
    Sound(bool),
    Banner(bool),
    Hook {
        pane: u64,
        agent: String,
        event: HookEvent,
        session: Option<String>,
    },
    /// Every pane, one per line of the reply.
    PaneList,
    /// The last `lines` lines of a pane's text (its screen when `None`).
    PaneRead {
        pane: u64,
        lines: Option<usize>,
    },
    /// Types `text` into a pane as a paste, then Return when `enter`.
    PaneSend {
        pane: u64,
        text: String,
        enter: bool,
    },
    /// A pane's agent state and how many turns it has started.
    PaneState {
        pane: u64,
    },
    /// An agent asks to use a tool. The reply (`allow`, `deny` or `ok`) may take up to `permission::WAIT`.
    Permission {
        pane: u64,
        agent: String,
        tool: String,
        detail: String,
    },
}

fn flag(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn parse_flag(s: Option<&str>) -> Result<bool, String> {
    match s {
        Some("on") => Ok(true),
        Some("off") => Ok(false),
        _ => Err("expected on or off".into()),
    }
}

fn event_name(e: &HookEvent) -> &'static str {
    match e {
        HookEvent::Started => "started",
        HookEvent::Working => "working",
        HookEvent::Waiting => "waiting",
        HookEvent::Done => "done",
    }
}

fn parse_event(s: &str) -> Result<HookEvent, String> {
    match s {
        "started" => Ok(HookEvent::Started),
        "working" => Ok(HookEvent::Working),
        "waiting" => Ok(HookEvent::Waiting),
        "done" => Ok(HookEvent::Done),
        _ => Err(format!("unknown hook event {s}")),
    }
}

/// Tabs and newlines would break the framing.
fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// Text that has to keep its tabs and line breaks (what's sent to a pane, what's read from it), as one field:
/// backslash escapes for `\`, tab, newline and carriage return.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// Undoes `escape`. An unknown escape keeps its character.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn parse_pane(f: Option<&str>) -> Result<u64, String> {
    f.and_then(|p| p.parse().ok()).ok_or_else(|| "bad pane id".to_string())
}

fn format_pane(cmd: &Command) -> Option<String> {
    Some(match cmd {
        Command::PaneList => "pane-list".to_string(),
        Command::PaneRead { pane, lines } => format!("pane-read\t{pane}\t{}", lines.map(|n| n.to_string()).unwrap_or_default()),
        Command::PaneSend { pane, text, enter } => format!("pane-send\t{pane}\t{}\t{}", flag(*enter), escape(text)),
        Command::PaneState { pane } => format!("pane-state\t{pane}"),
        _ => return None,
    })
}

fn parse_pane_command<'a>(name: &str, mut f: impl Iterator<Item = &'a str>) -> Option<Result<Command, String>> {
    let cmd = match name {
        "pane-list" => Ok(Command::PaneList),
        "pane-read" => parse_pane(f.next()).and_then(|pane| {
            let lines = f.next().filter(|n| !n.is_empty()).map(|n| n.parse().map_err(|_| "bad line count".to_string())).transpose()?;
            Ok(Command::PaneRead { pane, lines })
        }),
        "pane-send" => parse_pane(f.next()).and_then(|pane| {
            let enter = parse_flag(f.next())?;
            Ok(Command::PaneSend { pane, text: unescape(f.next().unwrap_or("")), enter })
        }),
        "pane-state" => parse_pane(f.next()).map(|pane| Command::PaneState { pane }),
        _ => return None,
    };
    Some(cmd)
}

pub fn format(cmd: &Command) -> String {
    if let Some(line) = format_pane(cmd) {
        return line;
    }
    match cmd {
        Command::Agent(on) => format!("agent\t{}", flag(*on)),
        Command::AgentDefault(on) => format!("agent-default\t{}", flag(*on)),
        Command::NewWorkspace { name, dir, from_pane } => {
            let pane = from_pane.map(|p| p.to_string()).unwrap_or_default();
            format!("ws-new\t{}\t{}\t{}", clean(name), clean(&dir.to_string_lossy()), pane)
        }
        Command::AgentWorkspace { branch, dir, repo, base, agent, from_pane } => {
            let pane = from_pane.map(|p| p.to_string()).unwrap_or_default();
            let (dir, repo) = (dir.to_string_lossy(), repo.to_string_lossy());
            format!("ws-agent\t{}\t{}\t{}\t{}\t{}\t{pane}", clean(branch), clean(&dir), clean(&repo), clean(base), clean(agent))
        }
        Command::Sound(on) => format!("sound\t{}", flag(*on)),
        Command::Banner(on) => format!("banner\t{}", flag(*on)),
        Command::Hook { pane, agent, event, session } => {
            format!("hook\t{pane}\t{}\t{}\t{}", clean(agent), event_name(event), session.as_deref().map(clean).unwrap_or_default())
        }
        Command::Permission { pane, agent, tool, detail } => format!("perm\t{pane}\t{}\t{}\t{}", clean(agent), clean(tool), clean(detail)),
        _ => unreachable!("pane commands are formatted by format_pane"),
    }
}

fn parse_agent_workspace<'a>(mut f: impl Iterator<Item = &'a str>) -> Result<Command, String> {
    let mut required = |what: &str| f.next().filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| format!("missing {what}"));
    let branch = required("branch")?;
    let dir = PathBuf::from(required("directory")?);
    let repo = PathBuf::from(required("repository")?);
    let base = required("base")?;
    let agent = required("agent")?;
    let from_pane = match f.next().filter(|p| !p.is_empty()) {
        Some(p) => Some(p.parse().map_err(|_| "bad pane id".to_string())?),
        None => None,
    };
    Ok(Command::AgentWorkspace { branch, dir, repo, base, agent, from_pane })
}

pub fn parse(line: &str) -> Result<Command, String> {
    let line = line.trim_end_matches(['\n', '\r']);
    let mut f = line.split('\t');
    let name = f.next().unwrap_or("");
    if let Some(cmd) = parse_pane_command(name, &mut f) {
        return cmd;
    }
    match name {
        "agent" => Ok(Command::Agent(parse_flag(f.next())?)),
        "agent-default" => Ok(Command::AgentDefault(parse_flag(f.next())?)),
        "sound" => Ok(Command::Sound(parse_flag(f.next())?)),
        "banner" => Ok(Command::Banner(parse_flag(f.next())?)),
        "ws-new" => {
            let name = f.next().filter(|n| !n.is_empty()).ok_or("missing workspace name")?.to_string();
            let dir = PathBuf::from(f.next().filter(|d| !d.is_empty()).ok_or("missing directory")?);
            let from_pane = match f.next().filter(|p| !p.is_empty()) {
                Some(p) => Some(p.parse().map_err(|_| "bad pane id".to_string())?),
                None => None,
            };
            Ok(Command::NewWorkspace { name, dir, from_pane })
        }
        "ws-agent" => parse_agent_workspace(f),
        "hook" => {
            let pane = f.next().and_then(|p| p.parse().ok()).ok_or("bad pane id")?;
            let agent = f.next().filter(|a| !a.is_empty()).ok_or("missing agent")?.to_string();
            let event = parse_event(f.next().unwrap_or(""))?;
            let session = f.next().filter(|s| !s.is_empty()).map(str::to_string);
            Ok(Command::Hook { pane, agent, event, session })
        }
        "perm" => {
            let pane = parse_pane(f.next())?;
            let agent = f.next().filter(|a| !a.is_empty()).ok_or("missing agent")?.to_string();
            let tool = f.next().unwrap_or("").to_string();
            let detail = f.next().unwrap_or("").to_string();
            Ok(Command::Permission { pane, agent, tool, detail })
        }
        other => Err(format!("unknown command {other:?}")),
    }
}

/// The longest request line accepted. Most are well under 1 KiB; `purr pane send` carries a prompt.
pub const MAX_REQUEST: u64 = 256 * 1024;

/// `$TMPDIR/purr-<pid>.sock`. On macOS `$TMPDIR` is private to the user. In a Flatpak it is in
/// `$XDG_RUNTIME_DIR/app/<app id>/`, where the host sees it too; the sandbox's pids are not unique
/// across instances, so the name carries the time as well.
pub fn socket_path() -> PathBuf {
    if crate::flatpak::is_flatpak()
        && let Some(dir) = crate::flatpak::socket_dir()
        && std::fs::create_dir_all(&dir).is_ok()
    {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        return dir.join(format!("purr-{}-{nanos}.sock", std::process::id()));
    }
    let dir = std::env::var_os("TMPDIR").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    dir.join(format!("purr-{}.sock", std::process::id()))
}

/// Listens on `path` in a background thread, forwarding each request to the event loop.
pub fn serve(path: PathBuf, proxy: EventLoopProxy<UserEvent>) {
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[purr] cannot bind {}: {e}", path.display());
            return;
        }
    };
    // Owner only, in case `$TMPDIR` is unset and the socket lands in a shared /tmp.
    if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
        eprintln!("[purr] cannot restrict {}: {e}", path.display());
        let _ = std::fs::remove_file(&path);
        return;
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if !same_user(&stream) {
                continue;
            }
            let proxy = proxy.clone();
            std::thread::spawn(move || handle(stream, proxy));
        }
    });
}

/// Whether the process on the other end runs as this user.
fn same_user(stream: &UnixStream) -> bool {
    // SAFETY: getuid has no preconditions.
    peer_uid(stream).is_some_and(|uid| uid == unsafe { libc::getuid() })
}

/// The user id of the process on the other end of the socket.
#[cfg(target_os = "macos")]
fn peer_uid(stream: &UnixStream) -> Option<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: the fd is a connected socket owned by `stream`, and both out-pointers are valid.
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &raw mut uid, &raw mut gid) };
    (rc == 0).then_some(uid)
}

/// The user id of the process on the other end of the socket.
#[cfg(target_os = "linux")]
fn peer_uid(stream: &UnixStream) -> Option<libc::uid_t> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the fd is a connected socket owned by `stream`, and `cred` and `len` are valid for `len` bytes.
    let rc = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast::<libc::c_void>(), &raw mut len)
    };
    (rc == 0 && len as usize == std::mem::size_of::<libc::ucred>()).then_some(cred.uid)
}

fn handle(mut stream: UnixStream, proxy: EventLoopProxy<UserEvent>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    // Capped, so a client can't grow the buffer by trickling bytes in under the timeout.
    let read = match stream.try_clone() {
        Ok(s) => BufReader::new(s.take(MAX_REQUEST)).read_line(&mut line),
        Err(e) => Err(e),
    };
    let reply = match read {
        Ok(0) => "error\tempty request".to_string(),
        Ok(_) if !line.ends_with('\n') => "error\trequest too long or incomplete".to_string(),
        Ok(_) => match parse(&line) {
            Ok(cmd) => {
                let wait = if matches!(cmd, Command::Permission { .. }) {
                    permission::WAIT + Duration::from_secs(2)
                } else {
                    Duration::from_secs(2)
                };
                let (tx, rx) = mpsc::channel();
                if proxy.send_event(UserEvent::Control(cmd, tx)).is_err() {
                    "error\tpurr is shutting down".to_string()
                } else {
                    rx.recv_timeout(wait).unwrap_or_else(|_| "error\ttimed out".to_string())
                }
            }
            Err(msg) => format!("error\t{msg}"),
        },
        Err(e) => format!("error\tcannot read request: {e}"),
    };
    let _ = writeln!(stream, "{}", reply.replace('\n', " "));
}

/// Sends one command and returns the reply line (`ok` or `error\t…`).
pub fn send(path: &Path, cmd: &Command) -> io::Result<String> {
    send_timeout(path, cmd, Duration::from_secs(3))
}

/// Like `send`, waiting up to `timeout` for the reply.
pub fn send_timeout(path: &Path, cmd: &Command, timeout: Duration) -> io::Result<String> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    writeln!(stream, "{}", format(cmd))?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    Ok(reply.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let cmds = [
            Command::Agent(true),
            Command::AgentDefault(false),
            Command::Sound(false),
            Command::Banner(true),
            Command::NewWorkspace { name: "api".into(), dir: "/tmp/x y".into(), from_pane: Some(4) },
            Command::NewWorkspace { name: "api".into(), dir: "/tmp".into(), from_pane: None },
            Command::AgentWorkspace {
                branch: "feat/search".into(),
                dir: "/tmp/worktrees/x y/search".into(),
                repo: "/tmp/x y".into(),
                base: "abc123".into(),
                agent: "claude".into(),
                from_pane: Some(2),
            },
            Command::AgentWorkspace {
                branch: "fix".into(),
                dir: "/w/fix".into(),
                repo: "/r".into(),
                base: "def".into(),
                agent: "codex".into(),
                from_pane: None,
            },
            Command::Hook { pane: 3, agent: "claude".into(), event: HookEvent::Waiting, session: Some("abc".into()) },
            Command::Hook { pane: 3, agent: "codex".into(), event: HookEvent::Done, session: None },
            Command::PaneList,
            Command::PaneRead { pane: 2, lines: Some(40) },
            Command::PaneRead { pane: 2, lines: None },
            Command::PaneSend { pane: 5, text: "fix it\n\tthen \\n test".into(), enter: true },
            Command::PaneSend { pane: 5, text: String::new(), enter: false },
            Command::PaneState { pane: 9 },
            Command::Permission { pane: 4, agent: "claude".into(), tool: "Bash".into(), detail: "rm -rf /tmp/x".into() },
            Command::Permission { pane: 4, agent: "claude".into(), tool: "Task".into(), detail: String::new() },
        ];
        for cmd in cmds {
            assert_eq!(parse(&format(&cmd)), Ok(cmd));
        }
    }

    #[test]
    fn escapes_round_trip() {
        for s in ["", "plain", "a\tb\nc\r\n", "back\\slash \\n literal", "trailing\\"] {
            let e = escape(s);
            assert!(!e.contains(['\t', '\n', '\r']));
            assert_eq!(unescape(&e), s);
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("pane-read\tx").is_err());
        assert!(parse("pane-send\t1\tmaybe\thi").is_err());
        assert!(parse("nope").is_err());
        assert!(parse("ws-agent\tb\t/d\t/r\tsha\tclaude\tx").is_err());
        assert!(parse("ws-agent\tb\t/d\t/r\t\tclaude\t").is_err());
        assert!(parse("agent\tmaybe").is_err());
        assert!(parse("hook\tx\tclaude\tdone").is_err());
    }
}
