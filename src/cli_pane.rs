//! `purr pane list|read|send|wait`: other panes, from a script or an agent in one of them.

use std::io::Read;
use std::time::{Duration, Instant};

use crate::cli::request;
use crate::ipc::{self, Command};

/// How often `wait` asks for the pane's state.
const POLL: Duration = Duration::from_millis(500);
/// How long `send --wait` gives the agent to start on the prompt before taking the state as it is.
const START_GRACE: Duration = Duration::from_secs(10);

const USAGE: &str = "usage: purr pane list
       purr pane read <id> [lines]
       purr pane send <id> [--enter] [--wait] [--timeout <seconds>] <text>…   (text - reads stdin)
       purr pane wait <id> [--timeout <seconds>]";

/// The options `send` and `wait` take, and the words left over.
#[derive(Debug, Default, PartialEq)]
struct Options {
    enter: bool,
    wait: bool,
    timeout: Option<Duration>,
    words: Vec<String>,
}

fn parse_options(args: &[&str]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(&a) = it.next() {
        match a {
            "--enter" => o.enter = true,
            "--wait" => o.wait = true,
            "--timeout" => {
                let secs: f64 =
                    it.next().and_then(|s| s.parse().ok()).filter(|s: &f64| *s > 0.0).ok_or("--timeout needs a number of seconds")?;
                o.timeout = Some(Duration::from_secs_f64(secs));
            }
            "--" => {
                o.words.extend(it.by_ref().map(|s| (*s).to_string()));
            }
            _ => o.words.push(a.to_string()),
        }
    }
    Ok(o)
}

fn pane_id(s: &str) -> Result<u64, String> {
    s.parse().map_err(|_| format!("{s}: not a pane id (see `purr pane list`)"))
}

pub fn dispatch(rest: &[&str]) -> Result<String, String> {
    match rest {
        ["list"] => Ok(ipc::unescape(&request(Command::PaneList)?)),
        ["read", id] => read(id, None),
        ["read", id, lines] => read(id, Some(lines.parse().map_err(|_| "lines must be a number".to_string())?)),
        ["send", id, args @ ..] => send(pane_id(id)?, &parse_options(args)?),
        ["wait", id, args @ ..] => {
            let o = parse_options(args)?;
            if !o.words.is_empty() || o.enter || o.wait {
                return Err(USAGE.to_string());
            }
            wait(pane_id(id)?, None, o.timeout)
        }
        _ => Err(USAGE.to_string()),
    }
}

fn read(id: &str, lines: Option<usize>) -> Result<String, String> {
    Ok(ipc::unescape(&request(Command::PaneRead { pane: pane_id(id)?, lines })?))
}

fn send(pane: u64, o: &Options) -> Result<String, String> {
    let text = if o.words == ["-"] {
        let mut text = String::new();
        std::io::stdin().take(ipc::MAX_REQUEST / 2).read_to_string(&mut text).map_err(|e| format!("cannot read stdin: {e}"))?;
        text.trim_end_matches('\n').to_string()
    } else {
        o.words.join(" ")
    };
    let before = if o.wait { Some(state(pane)?.1) } else { None };
    request(Command::PaneSend { pane, text, enter: o.enter })?;
    match before {
        Some(turns) => wait(pane, Some(turns), o.timeout),
        None => Ok(String::new()),
    }
}

/// The pane's agent state and its turn count.
fn state(pane: u64) -> Result<(String, u64), String> {
    let reply = request(Command::PaneState { pane })?;
    let (name, turns) = reply.split_once(' ').ok_or("unexpected reply from purr")?;
    Ok((name.to_string(), turns.parse().map_err(|_| "unexpected reply from purr")?))
}

/// Whether a wait is over: the agent isn't working, and when waiting for a new turn (`after`), it started one
/// or had `START_GRACE` to.
fn settled(state: &str, turns: u64, after: Option<u64>, waited: Duration) -> bool {
    let started = after.is_none_or(|t| turns > t);
    state != "working" && (started || waited >= START_GRACE)
}

/// Waits until the pane's agent stops working, then prints the state it settled in.
fn wait(pane: u64, after: Option<u64>, timeout: Option<Duration>) -> Result<String, String> {
    let start = Instant::now();
    loop {
        let (name, turns) = state(pane)?;
        if settled(&name, turns, after, start.elapsed()) {
            return Ok(name);
        }
        if timeout.is_some_and(|t| start.elapsed() >= t) {
            return Err(format!("timed out; pane {pane} is still {name}"));
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_words() {
        let o = parse_options(&["--enter", "fix", "the", "--timeout", "2.5", "tests"]).unwrap();
        assert_eq!(
            o,
            Options {
                enter: true,
                wait: false,
                timeout: Some(Duration::from_millis(2500)),
                words: vec!["fix".into(), "the".into(), "tests".into()]
            }
        );
        let o = parse_options(&["--wait", "--", "--enter", "is text"]).unwrap();
        assert!(o.wait && !o.enter);
        assert_eq!(o.words, ["--enter", "is text"]);
        assert!(parse_options(&["--timeout"]).is_err());
        assert!(parse_options(&["--timeout", "0"]).is_err());
    }

    #[test]
    fn usage_errors_need_no_purr() {
        assert!(dispatch(&[]).is_err());
        assert!(dispatch(&["read", "x"]).is_err());
        assert!(dispatch(&["wait", "3", "extra"]).is_err());
    }

    #[test]
    fn waits_for_the_new_turn_to_end() {
        let s = Duration::from_secs;
        // Plain wait: anything but working ends it.
        assert!(settled("done", 3, None, s(0)));
        assert!(settled("waiting", 3, None, s(0)));
        assert!(!settled("working", 3, None, s(100)));
        // After a send: the earlier turn's "done" doesn't count...
        assert!(!settled("done", 3, Some(3), s(1)));
        // ...the new turn's does...
        assert!(!settled("working", 4, Some(3), s(1)));
        assert!(settled("done", 4, Some(3), s(1)));
        // ...and an agent that never starts is taken as it is after the grace period.
        assert!(settled("done", 3, Some(3), START_GRACE));
    }
}
