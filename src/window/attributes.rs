//! How purr's windows are created.

use winit::dpi::LogicalSize;
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::Window;

pub fn window_attributes() -> winit::window::WindowAttributes {
    Window::default_attributes()
        .with_title("purr")
        .with_inner_size(LogicalSize::new(1000.0, 640.0))
        .with_min_inner_size(LogicalSize::new(200.0, 120.0))
        .with_transparent(true)
        // kitty's `hide_window_decorations yes`, but still movable and resizable.
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_titlebar_buttons_hidden(true)
        .with_fullsize_content_view(true)
}
