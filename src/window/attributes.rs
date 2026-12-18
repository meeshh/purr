//! How purr's windows are created.

use winit::dpi::LogicalSize;
use winit::window::Window;

pub fn window_attributes() -> winit::window::WindowAttributes {
    crate::platform::window_attributes(
        Window::default_attributes()
            .with_title("purr")
            .with_inner_size(LogicalSize::new(1000.0, 640.0))
            .with_min_inner_size(LogicalSize::new(200.0, 120.0))
            .with_transparent(true),
    )
}
