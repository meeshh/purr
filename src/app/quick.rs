//! The quick terminal: a borderless window that a global hotkey slides down from under the menu bar.

use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::palette::PaletteAction;
use crate::quick_terminal::{self, Frame};
use crate::window::OsWindow;
use crate::{platform, window};

use super::App;

/// The quick terminal's window (an ordinary one in `App::windows`, flagged quick) and what hiding it needs.
pub(super) struct Quick {
    id: WindowId,
    shown: bool,
    /// The app that was in front when it slid in, to give focus back to.
    previous: Option<platform::PreviousApp>,
    /// The visible area of the screen it slid in on.
    visible: Frame,
}

impl App {
    /// Registers the global hotkey, unless the setting is off or the key is not valid.
    pub(super) fn register_quick_key(&self) {
        if !self.state.quick_terminal.0 {
            return;
        }
        match quick_terminal::parse_key(&self.state.quick_terminal_key) {
            Ok(key) => {
                platform::register_hotkey(key);
            }
            Err(e) => eprintln!("[purr] quick_terminal_key: {e}"),
        }
    }

    /// Slides the quick terminal in, or out when it is shown and has the keyboard.
    pub(super) fn toggle_quick(&mut self, event_loop: &ActiveEventLoop) {
        if !self.state.quick_terminal.0 {
            return;
        }
        let shown = self.quick.as_ref().filter(|q| q.shown);
        let focused = shown.and_then(|q| self.windows.get(&q.id)).is_some_and(OsWindow::is_focused);
        if focused {
            self.hide_quick(true);
        } else {
            self.show_quick(event_loop);
        }
    }

    fn show_quick(&mut self, event_loop: &ActiveEventLoop) {
        let Some(visible) = platform::mouse_screen() else { return };
        let previous = platform::frontmost_other_app();
        let shown = quick_terminal::shown_frame(visible);
        if self.quick.is_none() && !self.create_quick(event_loop, shown) {
            return;
        }
        let Some(q) = self.quick.as_mut() else { return };
        q.previous = previous;
        q.visible = visible;
        q.shown = true;
        if let Some(w) = self.windows.get(&q.id) {
            let from = quick_terminal::hidden_frame(visible);
            platform::slide_in(&w.window, from, shown, !platform::reduce_motion());
            w.window.request_redraw();
        }
    }

    /// Makes the (hidden) window with its shell; false when either could not be made.
    fn create_quick(&mut self, event_loop: &ActiveEventLoop, shown: Frame) -> bool {
        let attrs = window::quick_attributes(LogicalSize::new(shown.w, shown.h));
        let Some(window) = window::create(event_loop, attrs) else { return false };
        platform::prepare_quick_window(&window);
        let blank = self.blank_window(window);
        let Some(mut w) = blank.with_shell(&mut self.spawner, None) else { return false };
        w.set_quick();
        w.relayout();
        self.quick = Some(Quick { id: w.id(), shown: false, previous: None, visible: shown });
        self.windows.insert(w.id(), w);
        true
    }

    /// Slides the window up and away; with `restore`, the app that was in front comes back.
    pub(super) fn hide_quick(&mut self, restore: bool) {
        let Some(q) = self.quick.as_mut() else { return };
        q.shown = false;
        if let Some(w) = self.windows.get(&q.id) {
            platform::slide_out(&w.window, quick_terminal::hidden_frame(q.visible), !platform::reduce_motion());
        }
        if restore && let Some(previous) = q.previous.take() {
            previous.activate();
        }
    }

    /// Hides the quick terminal when it loses focus, without taking focus from where the user went.
    pub(super) fn quick_focus_lost(&mut self, id: WindowId) {
        if self.quick.as_ref().is_some_and(|q| q.id == id && q.shown) {
            self.hide_quick(false);
        }
    }

    /// Drops the quick terminal's window if `id` is it; the next toggle makes a fresh one.
    pub(super) fn close_quick(&mut self, id: WindowId) -> bool {
        if !self.is_quick(id) {
            return false;
        }
        self.windows.remove(&id);
        if let Some(q) = self.quick.take()
            && q.shown
            && let Some(previous) = q.previous
        {
            previous.activate();
        }
        true
    }

    pub(super) fn is_quick(&self, id: WindowId) -> bool {
        self.quick.as_ref().is_some_and(|q| q.id == id)
    }

    /// Whether `action` is about workspaces, which the quick terminal (one tab, no agent mode) doesn't have.
    pub(super) fn quick_ignores(&self, id: WindowId, action: &PaletteAction) -> bool {
        use PaletteAction::*;
        self.is_quick(id)
            && matches!(
                action,
                NewWorkspace | AskAgentBranch | AgentWorkspace(_) | RemoveWorktree | ForceRemoveWorktree(_) | CloseWorkspace | Reopen(_)
            )
    }
}
