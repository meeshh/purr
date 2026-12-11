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

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Agent(bool),
    AgentDefault(bool),
    NewWorkspace { name: String, dir: PathBuf, from_pane: Option<u64> },
    Sound(bool),
    Banner(bool),
    Hook { pane: u64, agent: String, event: HookEvent, session: Option<String> },
}

fn flag(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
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

pub fn format(cmd: &Command) -> String {
    match cmd {
        Command::Agent(on) => format!("agent\t{}", flag(*on)),
        Command::AgentDefault(on) => format!("agent-default\t{}", flag(*on)),
        Command::NewWorkspace { name, dir, from_pane } => {
            let pane = from_pane.map(|p| p.to_string()).unwrap_or_default();
            format!("ws-new\t{}\t{}\t{}", clean(name), clean(&dir.to_string_lossy()), pane)
        }
        Command::Sound(on) => format!("sound\t{}", flag(*on)),
        Command::Banner(on) => format!("banner\t{}", flag(*on)),
        Command::Hook { pane, agent, event, session } => {
            format!("hook\t{pane}\t{}\t{}\t{}", clean(agent), event_name(event), session.as_deref().map(clean).unwrap_or_default())
        }
    }
}

pub fn parse(line: &str) -> Result<Command, String> {
    let line = line.trim_end_matches(['\n', '\r']);
    let mut f = line.split('\t');
    match f.next().unwrap_or("") {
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
        "hook" => {
            let pane = f.next().and_then(|p| p.parse().ok()).ok_or("bad pane id")?;
            let agent = f.next().filter(|a| !a.is_empty()).ok_or("missing agent")?.to_string();
            let event = parse_event(f.next().unwrap_or(""))?;
            let session = f.next().filter(|s| !s.is_empty()).map(str::to_string);
            Ok(Command::Hook { pane, agent, event, session })
        }
        other => Err(format!("unknown command {other:?}")),
    }
}

/// The longest request line accepted; real ones are well under 1 KiB.
const MAX_REQUEST: u64 = 16 * 1024;

/// `$TMPDIR/purr-<pid>.sock`. On macOS `$TMPDIR` is private to the user.
pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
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
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: the fd is a connected socket owned by `stream`, and both out-pointers are valid.
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    // SAFETY: getuid has no preconditions.
    rc == 0 && uid == unsafe { libc::getuid() }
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
                let (tx, rx) = mpsc::channel();
                if proxy.send_event(UserEvent::Control(cmd, tx)).is_err() {
                    "error\tpurr is shutting down".to_string()
                } else {
                    rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| "error\ttimed out".to_string())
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
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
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
            Command::Hook { pane: 3, agent: "claude".into(), event: HookEvent::Waiting, session: Some("abc".into()) },
            Command::Hook { pane: 3, agent: "codex".into(), event: HookEvent::Done, session: None },
        ];
        for cmd in cmds {
            assert_eq!(parse(&format(&cmd)), Ok(cmd));
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("nope").is_err());
        assert!(parse("agent\tmaybe").is_err());
        assert!(parse("hook\tx\tclaude\tdone").is_err());
    }
}
