//! What shortcuts, menu items and the palette make a window do.

use std::time::Instant;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::vte::ansi::{ClearMode, Handler};
use winit::window::Fullscreen;

use crate::agents::Signal;
use crate::bindings::Action;
use crate::config::{self};
use crate::input;
use crate::pane::Pane;

use super::{AppRequest, Clipboard, OsWindow, Spawner};

impl OsWindow {
    /// Does what `action` asks. Returns what the app has to do in turn: open or close an OS window, quit, open
    /// the palette, or save state after a change to the window's workspaces, tabs or panes.
    pub(super) fn perform(&mut self, action: Action, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        use Action::*;
        let request = match action {
            NewOsWindow => Some(AppRequest::NewOsWindow(self.active_cwd())),
            CloseOsWindow => Some(AppRequest::CloseOsWindow),
            Quit => Some(AppRequest::Quit),
            ToggleAgentMode => Some(AppRequest::ToggleAgentMode),
            TogglePalette => self.palette.take().is_none().then_some(AppRequest::OpenPalette),
            Copy | Paste | CopyScrollback | CopySessionId => {
                self.use_clipboard(action, clipboard);
                None
            }
            Search => {
                self.open_search();
                None
            }
            _ if changes_structure(action) => {
                self.close_search();
                self.arrange(action, spawner);
                Some(AppRequest::Changed)
            }
            _ => {
                self.adjust_view(action);
                None
            }
        };
        self.window.request_redraw();
        request
    }

    fn use_clipboard(&mut self, action: Action, clipboard: &mut Clipboard) {
        if action != Action::Paste {
            if let Some(text) = self.active_pane().and_then(|p| copied_text(p, action)) {
                clipboard.set(text);
            }
            return;
        }
        if let (Some(text), Some(pane)) = (clipboard.get(), self.active_pane()) {
            let mode = *pane.term.lock().mode();
            if !input::paste_runs_commands(&text, mode) || confirm_paste(&text) {
                pane.write(input::paste_bytes(&text, mode));
                self.scroll(Scroll::Bottom);
            }
        }
    }

    /// Opens, closes, moves and focuses panes and tabs, and changes layouts.
    fn arrange(&mut self, action: Action, spawner: &mut Spawner) {
        use Action::*;
        match action {
            NewWindow => self.new_pane(spawner, self.active_cwd()),
            // The git tab has no panes: closing its split closes the tab, as closing a tab's last split does.
            CloseWindow if self.in_git_tab() => self.close_git_tab(),
            CloseWindow => {
                if let Some(id) = self.active_pane_id() {
                    self.remove_pane(id);
                }
            }
            NextWindow => self.cycle_pane(1),
            PrevWindow => self.cycle_pane(-1),
            MoveWindowForward => self.move_pane(1),
            MoveWindowBackward => self.move_pane(-1),
            MoveWindowToTop => self.move_pane_to_top(),
            FocusWindow(i) => self.focus_pane(i),
            NewTab => self.new_tab(spawner, self.active_cwd()),
            GitView => self.toggle_git(spawner),
            CloseTab => self.close_tab(),
            NextTab => self.focus_tab((self.active_tab() + 1) % self.tab_count().max(1)),
            PrevTab => self.focus_tab((self.active_tab() + self.tab_count().max(1) - 1) % self.tab_count().max(1)),
            FocusTab(i) => self.focus_tab(i),
            MoveTabForward => self.move_tab(1),
            MoveTabBackward => self.move_tab(-1),
            NextLayout | GotoLayout(_) => self.change_layout(action),
            ToggleZoom => self.toggle_zoom(),
            _ => {}
        }
    }

    fn move_pane_to_top(&mut self) {
        if let Some(tab) = self.tab_mut()
            && tab.active > 0
        {
            let id = tab.panes.remove(tab.active);
            tab.panes.insert(0, id);
            tab.active = 0;
            self.relayout();
        }
    }

    /// Everything that changes what you see but nothing worth saving: fonts, scrolling, focus and the window.
    fn adjust_view(&mut self, action: Action) {
        use Action::*;
        match action {
            SendText(bytes) => self.write_to_active(bytes),
            FontBigger => self.set_font_size(self.font_size + config::FONT_SIZE_STEP),
            FontSmaller => self.set_font_size(self.font_size - config::FONT_SIZE_STEP),
            FontReset => self.set_font_size(config::FONT_SIZE),
            ScrollLineUp => self.scroll(Scroll::Delta(1)),
            ScrollLineDown => self.scroll(Scroll::Delta(-1)),
            ScrollPageUp => self.scroll(Scroll::PageUp),
            ScrollPageDown => self.scroll(Scroll::PageDown),
            ScrollTop => self.scroll(Scroll::Top),
            ScrollBottom => self.scroll(Scroll::Bottom),
            PrevPrompt | NextPrompt | SelectOutput => self.prompt_action(action),
            ResetTerminal => {
                if let Some(pane) = self.active_pane() {
                    let mut term = pane.term.lock();
                    crate::term_tools::reset_modes(&mut term);
                    term.scroll_display(Scroll::Bottom);
                }
            }
            ClearToCursor => {
                if let Some(pane) = self.active_pane() {
                    pane.term.lock().clear_screen(ClearMode::Saved);
                    // The shell redraws its prompt at the top.
                    pane.write(&b"\x0c"[..]);
                }
            }
            ToggleFullscreen => {
                let fs = self.window.fullscreen().is_none().then_some(Fullscreen::Borderless(None));
                self.window.set_fullscreen(fs);
            }
            Minimize => self.window.set_minimized(true),
            Hide => crate::platform::hide_app(),
            FocusWorkspace(i) if self.agent_mode => self.focus_workspace(i),
            NextWorkspace if self.agent_mode => self.cycle_workspace(1),
            PrevWorkspace if self.agent_mode => self.cycle_workspace(-1),
            FocusPanel(p) => self.focus_panel(p),
            _ => {}
        }
    }

    /// Debug builds only: `PURR_DEMO="new_window,new_tab,..."` replays actions at
    /// startup and `PURR_DEMO_TYPE` types into every pane, to check layouts without a keyboard.
    /// `palette` opens the palette with `PURR_DEMO_QUERY` typed in.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, spawner: &mut Spawner, clipboard: &mut Clipboard) {
        use crate::bindings::Panel;
        use crate::layout::Layout;
        let Ok(script) = std::env::var("PURR_DEMO") else { return };
        let typed = std::env::var("PURR_DEMO_TYPE").unwrap_or_default();
        for step in script.split(',') {
            let action = match step.trim() {
                "new_window" => Action::NewWindow,
                "new_tab" => Action::NewTab,
                "git" => Action::GitView,
                "next_layout" => Action::NextLayout,
                "zoom" => Action::ToggleZoom,
                "stack" => Action::GotoLayout(Layout::Stack),
                "prev_tab" => Action::PrevTab,
                "next_window" => Action::NextWindow,
                "bigger" => Action::FontBigger,
                "workspaces_panel" => Action::FocusPanel(Panel::Workspaces),
                // `click:x,y` in physical pixels, after a first frame has placed the sidebar rows.
                click if click.starts_with("click:") => {
                    let xy: Vec<f64> = click[6..].split(';').filter_map(|v| v.parse().ok()).collect();
                    if let [x, y] = xy[..] {
                        self.demo_clicks.push((x, y));
                    }
                    continue;
                }
                "palette" => {
                    self.open_palette(self.palette_entries(), Vec::new());
                    if let (Some(st), Ok(q)) = (self.palette.as_mut(), std::env::var("PURR_DEMO_QUERY")) {
                        st.p.query = q;
                    }
                    continue;
                }
                _ => continue,
            };
            self.perform(action, spawner, clipboard);
        }
        if !typed.is_empty() {
            for pane in self.panes.values() {
                pane.write(format!("{typed}\r").into_bytes());
            }
        }
    }

    /// Types `text` into the active pane as a paste (bracketed when the program asked), then Return when `enter`.
    pub fn type_text(&mut self, text: &str, enter: bool) {
        let Some(pane) = self.active_pane() else { return };
        let mode = *pane.term.lock().mode();
        pane.write(input::paste_bytes(text, mode));
        if enter {
            pane.write(&b"\r"[..]);
        }
        self.scroll(Scroll::Bottom);
        self.note_input();
    }

    fn write_to_active(&mut self, bytes: &'static [u8]) {
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(Scroll::Bottom);
            pane.write(bytes);
            self.note_input();
        }
    }

    /// Tells the active pane's tracker that you typed.
    pub(super) fn note_input(&mut self) {
        if let Some(id) = self.active_pane_id()
            && let Some(p) = self.panes.get_mut(&id)
        {
            p.agent.on(Signal::Input, Instant::now());
        }
    }

    fn scroll(&self, scroll: Scroll) {
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(scroll);
            self.window.request_redraw();
        }
    }
}

/// What a copy action takes from `pane`: the selection, all of its text, or its agent's session id.
fn copied_text(pane: &Pane, action: Action) -> Option<String> {
    match action {
        Action::Copy => pane.term.lock().selection_to_string(),
        Action::CopyScrollback => Some(crate::term_tools::all_text(&pane.term.lock())).filter(|t| !t.is_empty()),
        Action::CopySessionId => pane.agent.session_id.clone(),
        _ => None,
    }
}

/// Asks before a paste whose line breaks would each run a command.
fn confirm_paste(text: &str) -> bool {
    const PREVIEW_CHARS: usize = 300;
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count().max(1);
    let mut preview: String = text.chars().take(PREVIEW_CHARS).collect();
    if text.chars().count() > PREVIEW_CHARS {
        preview.push('…');
    }
    let message = if lines == 1 { "Paste and run 1 line?".to_string() } else { format!("Paste and run {lines} lines?") };
    let detail = format!("The program in this pane didn't ask for bracketed paste, so each line break runs a command.\n\n{preview}");
    crate::platform::ask(&message, &detail, "Paste")
}

/// Whether `action` changes the window's tabs, panes or layouts, so the saved state needs writing.
fn changes_structure(action: Action) -> bool {
    use Action::*;
    matches!(
        action,
        NewWindow
            | CloseWindow
            | ToggleZoom
            | NextWindow
            | PrevWindow
            | MoveWindowForward
            | MoveWindowBackward
            | MoveWindowToTop
            | FocusWindow(_)
            | NewTab
            | GitView
            | CloseTab
            | NextTab
            | PrevTab
            | FocusTab(_)
            | MoveTabForward
            | MoveTabBackward
            | NextLayout
            | GotoLayout(_)
    )
}
