//! purr: a small terminal for macOS with kitty's tabs, windows and layouts.

mod agents;
mod app;
mod bindings;
mod cli;
mod cli_pane;
mod config;
mod drops;
mod editor_commit;
mod files;
mod finished;
mod git;
mod gitview;
mod glyphs;
mod gpu;
mod input;
mod ipc;
mod layout;
mod lazygit;
mod links;
mod macos;
mod marks;
mod menu;
mod osc;
mod palette;
mod pane;
mod process;
mod search;
mod snippets;
mod state;
mod tap;
mod term_tools;
mod update;
mod whats_new;
mod window;

use winit::event_loop::{ControlFlow, EventLoop};
use winit::platform::macos::EventLoopBuilderExtMacOS;

use app::App;
use pane::UserEvent;

/// kitty runs the account's login shell, not whatever `$SHELL` we inherited.
fn use_account_shell() {
    // SAFETY: getpwuid returns null or a pointer to a static record whose `pw_shell` is null or a C
    // string; it's read before any other passwd call could overwrite it.
    let shell = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_shell.is_null() {
            return;
        }
        std::ffi::CStr::from_ptr((*pw).pw_shell).to_string_lossy().into_owned()
    };
    if std::path::Path::new(&shell).exists() {
        // SAFETY: called first thing in `main`, before any other thread exists.
        unsafe { std::env::set_var("SHELL", shell) };
    }
}

fn main() {
    // `purr agent on`, `purr hooks install …` and friends run here and exit; anything else starts the GUI.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    use_account_shell();
    // Sets TERM and COLORTERM for the shells we start.
    alacritty_terminal::tty::setup_env();
    // purr installs its own menu bar once the app is running (menu.rs).
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    builder.with_default_menu(false);
    // Debug builds: `PURR_BACKGROUND=1` starts without taking focus, so a test run can't
    // catch keystrokes meant for another app.
    #[cfg(debug_assertions)]
    if std::env::var_os("PURR_BACKGROUND").is_some() {
        builder.with_activate_ignoring_other_apps(false);
    }
    let event_loop = builder.build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let socket = ipc::socket_path();
    ipc::serve(socket.clone(), event_loop.create_proxy());
    macos::init_notifications(event_loop.create_proxy());
    let mut app = App::new(event_loop.create_proxy(), socket);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("[purr] {e}");
    }
}
