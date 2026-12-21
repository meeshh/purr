//! Starting panes: every shell (or `git commit`) a window opens goes through here.

use std::collections::HashMap;
use std::path::PathBuf;

use alacritty_terminal::event::WindowSize;
use winit::event_loop::EventLoopProxy;

use crate::pane::{EventProxy, Launch, Pane, PaneId, Program, UserEvent};

/// What the window needs to create panes.
pub struct Spawner {
    pub proxy: EventLoopProxy<UserEvent>,
    pub next_id: PaneId,
    pub socket: PathBuf,
    pub next_workspace: u64,
    /// Where the shell integration files are, when it is on and they could be written.
    pub shell_integration: Option<PathBuf>,
}

/// What programs look at to learn which terminal they run in. `TERM` and `COLORTERM` come from
/// alacritty's `setup_env`; these replace whatever the app inherited from the terminal that launched it.
fn terminal_env() -> HashMap<String, String> {
    HashMap::from([
        ("TERM_PROGRAM".to_string(), "purr".to_string()),
        ("TERM_PROGRAM_VERSION".to_string(), env!("CARGO_PKG_VERSION").to_string()),
        // purr opens OSC 8 links (cmd+click), so tools may print them without checking.
        ("FORCE_HYPERLINK".to_string(), "1".to_string()),
    ])
}

/// Only shells get the integration; `git commit` runs its editor and needs no marks.
fn integration_for(program: Program, dir: Option<&PathBuf>) -> Option<PathBuf> {
    dir.filter(|_| program == Program::Shell).cloned()
}

impl Spawner {
    pub(super) fn new_workspace_id(&mut self) -> u64 {
        let id = self.next_workspace;
        self.next_workspace += 1;
        id
    }

    /// A pane running the user's shell.
    pub(super) fn spawn(&mut self, size: WindowSize, cwd: Option<PathBuf>) -> Option<Pane> {
        self.spawn_program(size, cwd, Program::Shell)
    }

    pub(super) fn spawn_program(&mut self, size: WindowSize, cwd: Option<PathBuf>, program: Program) -> Option<Pane> {
        self.launch(size, Launch { cwd, env: HashMap::new(), program, history: None, integration: None })
    }

    /// A shell that starts with `history` (saved scrollback, already sanitized) above its prompt.
    pub(super) fn spawn_restored(&mut self, size: WindowSize, cwd: Option<PathBuf>, history: Option<Vec<u8>>) -> Option<Pane> {
        self.launch(size, Launch { cwd, env: HashMap::new(), program: Program::Shell, history, integration: None })
    }

    /// Fills in the environment every pane gets and starts it.
    fn launch(&mut self, size: WindowSize, mut launch: Launch) -> Option<Pane> {
        self.next_id += 1;
        let mut env = terminal_env();
        env.insert("PURR_SOCKET".to_string(), self.socket.to_string_lossy().into_owned());
        env.insert("PURR_PANE".to_string(), self.next_id.to_string());
        launch.env = env;
        launch.integration = integration_for(launch.program, self.shell_integration.as_ref());
        let program = launch.program;
        match Pane::spawn(EventProxy::new(self.proxy.clone(), self.next_id), size, launch) {
            Ok(pane) => Some(pane),
            Err(e) => {
                eprintln!("[purr] could not start {program:?}: {e}");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shells_get_the_integration() {
        let dir = PathBuf::from("/state/shell-integration");
        assert_eq!(integration_for(Program::Shell, Some(&dir)), Some(dir.clone()));
        assert_eq!(integration_for(Program::GitCommit, Some(&dir)), None);
        assert_eq!(integration_for(Program::Shell, None), None);
    }

    #[test]
    fn panes_say_they_run_in_purr() {
        let env = super::terminal_env();
        assert_eq!(env.get("TERM_PROGRAM").map(String::as_str), Some("purr"));
        assert_eq!(env.get("TERM_PROGRAM_VERSION").map(String::as_str), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(env.get("FORCE_HYPERLINK").map(String::as_str), Some("1"));
    }
}
