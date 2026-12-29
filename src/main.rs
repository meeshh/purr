//! purr: a small terminal for macOS with kitty's tabs, windows and layouts.

mod agents;
mod app;
mod bindings;
mod blocks;
mod cli;
mod cli_pane;
mod cluster;
mod config;
mod dirs;
mod drops;
mod editor_commit;
mod files;
mod finished;
mod flatpak;
mod git;
mod gitview;
mod glyphs;
mod gpu;
mod gpu_images;
mod graphics;
mod hooks;
mod input;
mod ipc;
mod kitty_keys;
mod layout;
mod links;
mod marks;
mod menu;
mod mic;
mod osc;
mod palette;
mod pane;
mod permission;
mod platform;
mod process;
mod quick_terminal;
mod scrollback;
mod search;
mod secure_input;
mod shell_integration;
mod snippets;
mod state;
mod stats;
mod tap;
mod term_tools;
mod update;
mod whats_new;
mod window;

use winit::event_loop::{ControlFlow, EventLoop};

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
    if flatpak::is_flatpak() {
        // The sandbox can't see the account's shell; ask the host once, before any pane needs it.
        flatpak::host_shell();
    } else {
        use_account_shell();
    }
    // Sets TERM and COLORTERM for the shells we start.
    alacritty_terminal::tty::setup_env();
    // purr installs its own menu bar once the app is running (menu.rs).
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    crate::platform::configure_event_loop(&mut builder);
    let event_loop = builder.build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let socket = ipc::socket_path();
    ipc::serve(socket.clone(), event_loop.create_proxy());
    platform::init_notifications(event_loop.create_proxy());
    let mut app = App::new(event_loop.create_proxy(), socket);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("[purr] {e}");
    }
}
