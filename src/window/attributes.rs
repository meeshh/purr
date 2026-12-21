//! How purr's windows are created.

use std::sync::Arc;

use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowLevel};

pub fn window_attributes() -> WindowAttributes {
    crate::platform::window_attributes(
        Window::default_attributes()
            .with_title("purr")
            .with_inner_size(LogicalSize::new(1000.0, 640.0))
            .with_min_inner_size(LogicalSize::new(200.0, 120.0))
            .with_transparent(true),
    )
}

/// The quick terminal's window: borderless, above other windows, and hidden until it slides in.
pub fn quick_attributes(size: LogicalSize<f64>) -> WindowAttributes {
    Window::default_attributes()
        .with_title("purr")
        .with_decorations(false)
        .with_transparent(true)
        .with_visible(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_inner_size(size)
}

pub fn create(event_loop: &ActiveEventLoop, attrs: WindowAttributes) -> Option<Arc<Window>> {
    match event_loop.create_window(attrs) {
        Ok(w) => Some(Arc::new(w)),
        Err(e) => {
            eprintln!("[purr] could not open a window: {e}");
            None
        }
    }
}
