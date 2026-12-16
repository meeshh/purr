//! `purr pane list|read|send|wait`: the panes of every window, driven from the control socket.

use crate::ipc::{self, Command};
use crate::window::{OsWindow, PaneInfo};

use super::App;

fn no_pane() -> String {
    String::from("error\tno such pane")
}

impl App {
    /// Answers a pane command. Text comes back escaped (`ipc::escape`) so the reply stays one line.
    pub(super) fn pane_command(&mut self, command: Command) -> String {
        match command {
            Command::PaneList => {
                let mut infos: Vec<_> = self.windows.values().flat_map(OsWindow::pane_infos).collect();
                infos.sort_by_key(|i| i.id);
                let lines: Vec<String> = infos.iter().map(PaneInfo::line).collect();
                ipc::escape(&lines.join("\n"))
            }
            Command::PaneRead { pane, lines } => {
                self.window_of(pane).and_then(|w| w.read_pane(pane, lines)).map_or_else(no_pane, |text| ipc::escape(&text))
            }
            Command::PaneSend { pane, text, enter } => {
                let sent = self.window_of(pane).is_some_and(|w| w.send_to_pane(pane, &text, enter));
                if sent { String::from("ok") } else { no_pane() }
            }
            Command::PaneState { pane } => match self.window_of(pane).and_then(|w| w.pane_mut(pane)) {
                Some(p) => format!("{} {}", p.agent.state.name(), p.agent.turns),
                None => no_pane(),
            },
            _ => String::from("error\tnot a pane command"),
        }
    }
}
