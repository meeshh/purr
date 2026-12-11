//! purr: a small terminal for macOS with kitty's tabs, windows and layouts.

mod bindings;
mod config;
mod glyphs;
mod gpu;
mod input;
mod layout;
mod macos;
mod pane;
mod window;

use std::collections::HashMap;
use std::path::PathBuf;

use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::vte::ansi::Rgb;
use winit::application::ApplicationHandler;
use winit::event::{Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use gpu::Gpu;
use pane::{PaneId, UserEvent};
use window::{AppRequest, Clipboard, OsWindow, Spawner};

struct App {
    gpu: Option<Gpu>,
    windows: HashMap<WindowId, OsWindow>,
    spawner: Spawner,
    clipboard: Clipboard,
}

impl App {
    fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        App { gpu: None, windows: HashMap::new(), spawner: Spawner { proxy, next_id: 0 }, clipboard: Clipboard::new() }
    }

    fn open_window(&mut self, event_loop: &ActiveEventLoop, cwd: Option<PathBuf>) {
        let Some(window) = window::create(event_loop) else { return };
        let surface = match &self.gpu {
            Some(gpu) => gpu.instance.create_surface(window.clone()).expect("create surface"),
            None => {
                let (gpu, surface) = Gpu::new(window.clone());
                self.gpu = Some(gpu);
                surface
            }
        };
        let gpu = self.gpu.as_ref().expect("gpu");
        match OsWindow::new(window, gpu, surface, &mut self.spawner, cwd) {
            Some(mut w) => {
                #[cfg(debug_assertions)]
                w.demo(&mut self.spawner, &mut self.clipboard);
                w.relayout();
                self.windows.insert(w.id(), w);
            }
            None if self.windows.is_empty() => event_loop.exit(),
            None => {}
        }
    }

    fn close_window(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        self.windows.remove(&id);
        if self.windows.is_empty() {
            event_loop.exit();
        }
    }

    fn window_of(&mut self, pane: PaneId) -> Option<&mut OsWindow> {
        self.windows.values_mut().find(|w| w.has_pane(pane))
    }

    fn handle_request(&mut self, event_loop: &ActiveEventLoop, id: WindowId, request: AppRequest) {
        match request {
            AppRequest::NewOsWindow(cwd) => self.open_window(event_loop, cwd),
            AppRequest::CloseOsWindow => self.close_window(event_loop, id),
            AppRequest::Quit => event_loop.exit(),
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty() {
            self.open_window(event_loop, None);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(gpu) = self.gpu.as_ref() else { return };
        let Some(win) = self.windows.get_mut(&id) else { return };
        let request = match event {
            WindowEvent::CloseRequested => Some(AppRequest::CloseOsWindow),
            WindowEvent::RedrawRequested => {
                win.render(gpu);
                None
            }
            WindowEvent::Resized(_) => {
                win.resized(gpu);
                None
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                win.rescale(gpu);
                None
            }
            WindowEvent::Focused(focused) => {
                win.focus_changed(focused);
                None
            }
            WindowEvent::ModifiersChanged(m) => {
                win.modifiers_changed(m.state());
                None
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => win.key(event, &mut self.spawner, &mut self.clipboard),
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                win.ime_preedit(&text);
                None
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                win.ime_commit(text);
                None
            }
            WindowEvent::CursorMoved { position, .. } => {
                win.cursor_moved(position);
                None
            }
            WindowEvent::MouseInput { state, button, .. } => {
                win.mouse_input(state, button);
                None
            }
            WindowEvent::MouseWheel { delta, .. } => {
                win.wheel(delta);
                None
            }
            _ => None,
        };
        if let Some(request) = request {
            self.handle_request(event_loop, id, request);
        } else if self.windows.get(&id).is_some_and(OsWindow::is_empty) {
            self.close_window(event_loop, id);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::Term(pane_id, event) = event;
        // OSC 52 writes go to the clipboard; reads are refused so a program
        // can't quietly pull what you copied elsewhere.
        if let TermEvent::ClipboardStore(_, text) = &event {
            self.clipboard.set(text.clone());
            return;
        }
        let Some(win) = self.window_of(pane_id) else { return };
        match event {
            TermEvent::Wakeup | TermEvent::MouseCursorDirty | TermEvent::CursorBlinkingChange => win.window.request_redraw(),
            TermEvent::Title(title) => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.title = title;
                }
                win.update_title();
                win.window.request_redraw();
            }
            TermEvent::ResetTitle => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.title = String::from("purr");
                }
                win.update_title();
                win.window.request_redraw();
            }
            TermEvent::Bell => win.bell(pane_id),
            TermEvent::PtyWrite(text) => {
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.write(text.into_bytes());
                }
            }
            TermEvent::ColorRequest(index, reply) => {
                let c = win.color_for(pane_id, index);
                let answer = reply(Rgb { r: c[0], g: c[1], b: c[2] });
                if let Some(pane) = win.pane_mut(pane_id) {
                    pane.write(answer.into_bytes());
                }
            }
            TermEvent::TextAreaSizeRequest(reply) => {
                if let Some(size) = win.text_area_size(pane_id) {
                    let answer = reply(size);
                    if let Some(pane) = win.pane_mut(pane_id) {
                        pane.write(answer.into_bytes());
                    }
                }
            }
            TermEvent::Exit | TermEvent::ChildExit(_) => {
                win.remove_pane(pane_id);
                if win.is_empty() {
                    let id = win.id();
                    self.close_window(event_loop, id);
                }
            }
            _ => {}
        }
    }
}

/// kitty runs the account's login shell, not whatever `$SHELL` we inherited.
fn use_account_shell() {
    let shell = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_shell.is_null() {
            return;
        }
        std::ffi::CStr::from_ptr((*pw).pw_shell).to_string_lossy().into_owned()
    };
    if std::path::Path::new(&shell).exists() {
        // Safe: nothing else is running yet.
        unsafe { std::env::set_var("SHELL", shell) };
    }
}

fn main() {
    use_account_shell();
    // Sets TERM and COLORTERM for the shells we start.
    alacritty_terminal::tty::setup_env();
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(event_loop.create_proxy());
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("[purr] {e}");
    }
}
