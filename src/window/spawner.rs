//! Starting panes: every shell (or lazygit) a window opens goes through here.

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
        self.next_id += 1;
        let env = HashMap::from([
            ("PURR_SOCKET".to_string(), self.socket.to_string_lossy().into_owned()),
            ("PURR_PANE".to_string(), self.next_id.to_string()),
        ]);
        match Pane::spawn(EventProxy::new(self.proxy.clone(), self.next_id), size, Launch { cwd, env, program }) {
            Ok(pane) => Some(pane),
            Err(e) => {
                eprintln!("[purr] could not start {program:?}: {e}");
                None
            }
        }
    }
}
