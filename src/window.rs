//! One OS window: its tabs, each tab's panes in a layout, input and drawing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{ClearMode, Color, CursorShape, Handler, NamedColor};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, PhysicalKey};
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, Fullscreen, UserAttentionType, Window, WindowId};

use crate::bindings::{self, Action, KeyId};
use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::{FontStyle, GlyphCache};
use crate::gpu::{Canvas, Gpu, Instance, LOGO, TRIANGLE_LOWER_RIGHT, TRIANGLE_UPPER_LEFT, WORDMARK};
use crate::input;
use crate::layout::{Layout, Rect};
use crate::pane::{Pane, PaneId, UserEvent};

/// Things only the application can do.
pub enum AppRequest {
    NewOsWindow(Option<PathBuf>),
    CloseOsWindow,
    Quit,
}

/// What the window needs to create panes.
pub struct Spawner {
    pub proxy: EventLoopProxy<UserEvent>,
    pub next_id: PaneId,
}

impl Spawner {
    fn spawn(&mut self, size: WindowSize, cwd: Option<PathBuf>) -> Option<Pane> {
        self.next_id += 1;
        match Pane::spawn(self.next_id, self.proxy.clone(), size, cwd) {
            Ok(pane) => Some(pane),
            Err(e) => {
                eprintln!("[purr] could not start shell: {e}");
                None
            }
        }
    }
}

pub struct Tab {
    panes: Vec<PaneId>,
    active: usize,
    layout: Layout,
}

impl Tab {
    fn active_pane(&self) -> Option<PaneId> {
        self.panes.get(self.active).copied()
    }
}

#[derive(Clone, Copy)]
struct PaneGeometry {
    border: Rect,
    text: Rect,
}

#[derive(Default)]
struct Mouse {
    pos: PhysicalPosition<f64>,
    selecting: bool,
    reporting: Option<input::MouseButton>,
    last_click: Option<(Instant, PaneId, Point)>,
    clicks: u8,
    scroll_acc: f64,
}

pub struct OsWindow {
    pub window: Arc<Window>,
    canvas: Canvas,
    glyphs: GlyphCache,
    font_size: f32,
    panes: HashMap<PaneId, Pane>,
    tabs: Vec<Tab>,
    active_tab: usize,
    geometry: HashMap<PaneId, PaneGeometry>,
    tab_hits: Vec<(Rect, usize)>,
    mouse: Mouse,
    modifiers: ModifiersState,
    preedit: bool,
    focused: bool,
}

fn rgba(c: Rgb, a: f32) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a]
}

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

impl OsWindow {
    pub fn new(window: Arc<Window>, gpu: &Gpu, surface: wgpu::Surface<'static>, spawner: &mut Spawner, cwd: Option<PathBuf>) -> Option<OsWindow> {
        crate::macos::set_blur(&window, config::BACKGROUND_BLUR);
        window.set_cursor(CursorIcon::Text);
        window.set_ime_allowed(true);
        let size = window.inner_size();
        let canvas = Canvas::new(gpu, surface, size.width, size.height);
        let font_size = config::FONT_SIZE;
        let glyphs = GlyphCache::new(font_size * window.scale_factor() as f32).expect("load font");
        let mut w = OsWindow {
            window,
            canvas,
            glyphs,
            font_size,
            panes: HashMap::new(),
            tabs: Vec::new(),
            active_tab: 0,
            geometry: HashMap::new(),
            tab_hits: Vec::new(),
            mouse: Mouse::default(),
            modifiers: ModifiersState::empty(),
            preedit: false,
            focused: true,
        };
        w.new_tab(spawner, cwd);
        (!w.tabs.is_empty()).then_some(w)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn has_pane(&self, id: PaneId) -> bool {
        self.panes.contains_key(&id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.get_mut(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active_tab)
    }

    fn active_pane_id(&self) -> Option<PaneId> {
        self.tab().and_then(Tab::active_pane)
    }

    fn active_pane(&self) -> Option<&Pane> {
        self.active_pane_id().and_then(|id| self.panes.get(&id))
    }

    pub fn active_cwd(&self) -> Option<PathBuf> {
        self.active_pane().and_then(Pane::cwd)
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn tab_bar_height(&self) -> f32 {
        if self.tabs.len() > 1 { self.glyphs.metrics.cell_h } else { 0.0 }
    }

    // ---- layout -------------------------------------------------------

    /// Places the active tab's panes and tells each one its new size.
    pub fn relayout(&mut self) {
        self.geometry.clear();
        let Some(tab) = self.tabs.get(self.active_tab) else { return };
        let size = self.window.inner_size();
        let area = Rect::new(0.0, 0.0, size.width as f32, size.height as f32 - self.tab_bar_height());
        let slots = tab.layout.arrange(area, tab.panes.len(), tab.active);
        let multiple = slots.iter().filter(|s| s.is_some()).count() > 1;
        let s = self.scale();
        let border = if multiple { config::BORDER_WIDTH_PX } else { 0.0 };
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        for (id, slot) in tab.panes.iter().zip(slots) {
            let Some(slot) = slot else { continue };
            let border_rect = slot.inset(config::WINDOW_MARGIN * s);
            let text = border_rect.inset(border + config::WINDOW_PADDING * s);
            self.geometry.insert(*id, PaneGeometry { border: border_rect, text });
            let cols = (text.w / cw).floor().max(2.0) as u16;
            let lines = (text.h / ch).floor().max(1.0) as u16;
            if let Some(pane) = self.panes.get_mut(id) {
                pane.resize(WindowSize { num_lines: lines, num_cols: cols, cell_width: cw as u16, cell_height: ch as u16 });
            }
        }
        self.window.request_redraw();
    }

    /// A size for a pane before the layout has placed it.
    fn provisional_size(&self) -> WindowSize {
        let size = self.window.inner_size();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        WindowSize {
            num_cols: ((size.width as f32 / cw) as u16).max(2),
            num_lines: ((size.height as f32 / ch) as u16).max(1),
            cell_width: cw as u16,
            cell_height: ch as u16,
        }
    }

    pub fn resized(&mut self, gpu: &Gpu) {
        let size = self.window.inner_size();
        self.canvas.resize(gpu, size.width, size.height);
        self.relayout();
    }

    pub fn rescale(&mut self, gpu: &Gpu) {
        self.set_font_size(self.font_size);
        self.resized(gpu);
    }

    fn set_font_size(&mut self, size: f32) {
        let size = size.clamp(config::FONT_SIZE_MIN, config::FONT_SIZE_MAX);
        match GlyphCache::new(size * self.scale()) {
            Ok(glyphs) => {
                self.glyphs = glyphs;
                self.font_size = size;
                self.relayout();
            }
            Err(e) => eprintln!("[purr] font: {e:?}"),
        }
    }

    // ---- tabs and panes ---------------------------------------------

    fn new_tab(&mut self, spawner: &mut Spawner, cwd: Option<PathBuf>) {
        let Some(pane) = spawner.spawn(self.provisional_size(), cwd) else { return };
        let insert_at = if self.tabs.is_empty() { 0 } else { self.active_tab + 1 };
        self.tabs.insert(insert_at, Tab { panes: vec![pane.id], active: 0, layout: Layout::Horizontal });
        self.panes.insert(pane.id, pane);
        self.focus_tab(insert_at);
    }

    fn new_pane(&mut self, spawner: &mut Spawner, cwd: Option<PathBuf>) {
        let size = self.provisional_size();
        let Some(pane) = spawner.spawn(size, cwd) else { return };
        let id = pane.id;
        self.panes.insert(id, pane);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            let at = (tab.active + 1).min(tab.panes.len());
            tab.panes.insert(at, id);
            self.focus_pane(at);
        }
        self.relayout();
    }

    /// Closes a pane wherever it lives; empty tabs close with it.
    pub fn remove_pane(&mut self, id: PaneId) {
        self.panes.remove(&id);
        let Some(ti) = self.tabs.iter().position(|t| t.panes.contains(&id)) else { return };
        let tab = &mut self.tabs[ti];
        let pi = tab.panes.iter().position(|p| *p == id).unwrap_or(0);
        tab.panes.remove(pi);
        if pi < tab.active || tab.active >= tab.panes.len() {
            tab.active = tab.active.saturating_sub(1);
        }
        if tab.panes.is_empty() {
            self.tabs.remove(ti);
            if ti < self.active_tab || self.active_tab >= self.tabs.len() {
                self.active_tab = self.active_tab.saturating_sub(1);
            }
        }
        self.after_focus_change();
        self.relayout();
    }

    fn close_tab(&mut self) {
        if self.active_tab >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(self.active_tab);
        for id in tab.panes {
            self.panes.remove(&id);
        }
        self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.after_focus_change();
        self.relayout();
    }

    fn focus_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.send_focus(false);
            self.active_tab = i;
            self.after_focus_change();
            self.relayout();
        }
    }

    fn focus_pane(&mut self, i: usize) {
        let Some(tab) = self.tabs.get(self.active_tab) else { return };
        if i >= tab.panes.len() || i == tab.active {
            return;
        }
        self.send_focus(false);
        self.tabs[self.active_tab].active = i;
        self.after_focus_change();
        // Stack shows only the active pane, so the layout changes with focus.
        self.relayout();
    }

    fn after_focus_change(&mut self) {
        if let Some(id) = self.active_pane_id() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.bell = false;
            }
        }
        self.send_focus(true);
        self.update_title();
    }

    /// Focus in/out reports (DECSET 1004) for programs like vim.
    fn send_focus(&self, focused: bool) {
        if let Some(pane) = self.active_pane() {
            if pane.term.lock().mode().contains(TermMode::FOCUS_IN_OUT) {
                pane.write(if focused { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] });
            }
        }
    }

    pub fn update_title(&self) {
        let title = self.active_pane().map_or("purr", |p| p.title.as_str());
        self.window.set_title(title);
    }

    fn cycle_pane(&mut self, delta: isize) {
        let Some(tab) = self.tab() else { return };
        let n = tab.panes.len() as isize;
        if n > 1 {
            self.focus_pane((tab.active as isize + delta).rem_euclid(n) as usize);
        }
    }

    fn move_pane(&mut self, delta: isize) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else { return };
        let n = tab.panes.len() as isize;
        if n < 2 {
            return;
        }
        let to = (tab.active as isize + delta).rem_euclid(n) as usize;
        tab.panes.swap(tab.active, to);
        tab.active = to;
        self.relayout();
    }

    fn move_tab(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n < 2 {
            return;
        }
        let to = (self.active_tab as isize + delta).rem_euclid(n) as usize;
        self.tabs.swap(self.active_tab, to);
        self.active_tab = to;
        self.window.request_redraw();
    }

    // ---- actions ------------------------------------------------------

    fn perform(&mut self, action: Action, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        use Action::*;
        match action {
            SendText(bytes) => self.write_to_active(bytes),
            NewWindow => self.new_pane(spawner, self.active_cwd()),
            NewOsWindow => return Some(AppRequest::NewOsWindow(self.active_cwd())),
            CloseWindow => {
                if let Some(id) = self.active_pane_id() {
                    self.remove_pane(id);
                }
            }
            NextWindow => self.cycle_pane(1),
            PrevWindow => self.cycle_pane(-1),
            MoveWindowForward => self.move_pane(1),
            MoveWindowBackward => self.move_pane(-1),
            MoveWindowToTop => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    if tab.active > 0 {
                        let id = tab.panes.remove(tab.active);
                        tab.panes.insert(0, id);
                        tab.active = 0;
                        self.relayout();
                    }
                }
            }
            FocusWindow(i) => self.focus_pane(i),
            NewTab => self.new_tab(spawner, self.active_cwd()),
            CloseTab => self.close_tab(),
            NextTab => self.focus_tab((self.active_tab + 1) % self.tabs.len().max(1)),
            PrevTab => self.focus_tab((self.active_tab + self.tabs.len().max(1) - 1) % self.tabs.len().max(1)),
            MoveTabForward => self.move_tab(1),
            MoveTabBackward => self.move_tab(-1),
            CloseOsWindow => return Some(AppRequest::CloseOsWindow),
            Quit => return Some(AppRequest::Quit),
            NextLayout | GotoLayout(_) => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.layout = if let GotoLayout(l) = action { l } else { tab.layout.next() };
                    self.relayout();
                }
            }
            Copy => {
                if let Some(text) = self.active_pane().and_then(|p| p.term.lock().selection_to_string()) {
                    clipboard.set(text);
                }
            }
            Paste => {
                if let (Some(text), Some(pane)) = (clipboard.get(), self.active_pane()) {
                    let mode = *pane.term.lock().mode();
                    pane.write(input::paste_bytes(&text, mode));
                    self.scroll(Scroll::Bottom);
                }
            }
            FontBigger => self.set_font_size(self.font_size + config::FONT_SIZE_STEP),
            FontSmaller => self.set_font_size(self.font_size - config::FONT_SIZE_STEP),
            FontReset => self.set_font_size(config::FONT_SIZE),
            ScrollLineUp => self.scroll(Scroll::Delta(1)),
            ScrollLineDown => self.scroll(Scroll::Delta(-1)),
            ScrollPageUp => self.scroll(Scroll::PageUp),
            ScrollPageDown => self.scroll(Scroll::PageDown),
            ScrollTop => self.scroll(Scroll::Top),
            ScrollBottom => self.scroll(Scroll::Bottom),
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
            Hide => crate::macos::hide_app(),
        }
        self.window.request_redraw();
        None
    }

    /// Debug builds only: `PURR_DEMO="new_window,new_tab,..."` replays actions at
    /// startup and `PURR_DEMO_TYPE` types into every pane, to check layouts without a keyboard.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, spawner: &mut Spawner, clipboard: &mut Clipboard) {
        let Ok(script) = std::env::var("PURR_DEMO") else { return };
        let typed = std::env::var("PURR_DEMO_TYPE").unwrap_or_default();
        for step in script.split(',') {
            let action = match step.trim() {
                "new_window" => Action::NewWindow,
                "new_tab" => Action::NewTab,
                "next_layout" => Action::NextLayout,
                "stack" => Action::GotoLayout(Layout::Stack),
                "prev_tab" => Action::PrevTab,
                "next_window" => Action::NextWindow,
                "bigger" => Action::FontBigger,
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

    fn write_to_active(&self, bytes: &'static [u8]) {
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(Scroll::Bottom);
            pane.write(bytes);
        }
    }

    fn scroll(&self, scroll: Scroll) {
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(scroll);
            self.window.request_redraw();
        }
    }

    // ---- keyboard -----------------------------------------------------

    pub fn modifiers_changed(&mut self, m: ModifiersState) {
        self.modifiers = m;
    }

    pub fn key(&mut self, event: KeyEvent, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        if event.state != ElementState::Pressed {
            return None;
        }
        let unmodified = event.key_without_modifiers();
        let id = KeyId {
            ch: match &unmodified {
                Key::Character(s) => s.chars().next().map(|c| c.to_ascii_lowercase()),
                _ => None,
            },
            named: match &event.logical_key {
                Key::Named(n) => Some(*n),
                _ => None,
            },
            code: match event.physical_key {
                PhysicalKey::Code(c) => Some(c),
                _ => None,
            },
        };
        let mods = self.modifiers;
        if let Some(action) = bindings::lookup(&id, mods) {
            return self.perform(action, spawner, clipboard);
        }
        if mods.super_key() || self.preedit {
            return None;
        }

        let pane = self.active_pane()?;
        let mode = *pane.term.lock().mode();
        let bytes: Option<Vec<u8>> = if mods.control_key() && id.named.is_none() {
            id.ch.and_then(input::ctrl_char).map(|b| vec![b])
        } else if let Some(named) = id.named {
            input::named_key(named, mods, mode).or_else(|| event.text.as_ref().map(|t| t.as_bytes().to_vec()))
        } else {
            event.text.as_ref().map(|t| t.as_bytes().to_vec())
        };
        if let Some(bytes) = bytes {
            let mut term = pane.term.lock();
            term.scroll_display(Scroll::Bottom);
            drop(term);
            pane.write(bytes);
        }
        None
    }

    pub fn ime_preedit(&mut self, text: &str) {
        self.preedit = !text.is_empty();
    }

    pub fn ime_commit(&mut self, text: String) {
        self.preedit = false;
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(Scroll::Bottom);
            pane.write(text.into_bytes());
        }
    }

    pub fn focus_changed(&mut self, focused: bool) {
        self.focused = focused;
        self.send_focus(focused);
        self.window.request_redraw();
    }

    // ---- mouse --------------------------------------------------------

    fn pane_at(&self, x: f32, y: f32) -> Option<(PaneId, PaneGeometry)> {
        self.geometry.iter().find(|(_, g)| g.border.inset(-config::WINDOW_MARGIN * self.scale()).contains(x, y)).map(|(id, g)| (*id, *g))
    }

    /// Grid point (with scrollback offset applied) and which half of the cell.
    fn cell_at(&self, pane: &Pane, g: &PaneGeometry) -> (Point, Side, usize, usize) {
        let m = &self.glyphs.metrics;
        let fx = ((self.mouse.pos.x as f32 - g.text.x) / m.cell_w).max(0.0);
        let fy = ((self.mouse.pos.y as f32 - g.text.y) / m.cell_h).max(0.0);
        let col = (fx as usize).min(pane.cols().saturating_sub(1));
        let line = (fy as usize).min(pane.lines().saturating_sub(1));
        let side = if fx.fract() < 0.5 { Side::Left } else { Side::Right };
        let offset = pane.term.lock().grid().display_offset() as i32;
        (Point::new(Line(line as i32 - offset), Column(col)), side, col, line)
    }

    pub fn cursor_moved(&mut self, pos: PhysicalPosition<f64>) {
        self.mouse.pos = pos;
        let Some(id) = self.active_pane_id() else { return };
        let Some(g) = self.geometry.get(&id).copied() else { return };
        let Some(pane) = self.panes.get(&id) else { return };
        let (point, side, col, line) = self.cell_at(pane, &g);
        let mut term = pane.term.lock();
        let mode = *term.mode();
        if let Some(held) = self.mouse.reporting {
            if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                drop(term);
                pane.write(mouse_report(input::MouseButton::Moved, true, col, line, self.modifiers, Some(held), mode));
            }
            return;
        }
        if self.mouse.selecting {
            if let Some(sel) = term.selection.as_mut() {
                sel.update(point, side);
                self.window.request_redraw();
            }
        }
    }

    pub fn mouse_input(&mut self, state: ElementState, button: MouseButton) {
        let (x, y) = (self.mouse.pos.x as f32, self.mouse.pos.y as f32);
        if state == ElementState::Pressed && button == MouseButton::Left {
            if let Some((_, tab)) = self.tab_hits.iter().find(|(r, _)| r.contains(x, y)) {
                let tab = *tab;
                self.focus_tab(tab);
                return;
            }
        }
        let Some((id, g)) = self.pane_at(x, y) else { return };
        if state == ElementState::Pressed && Some(id) != self.active_pane_id() {
            if let Some(i) = self.tab().and_then(|t| t.panes.iter().position(|p| *p == id)) {
                self.focus_pane(i);
            }
        }
        let Some(pane) = self.panes.get(&id) else { return };
        let (point, side, col, line) = self.cell_at(pane, &g);
        let mode = *pane.term.lock().mode();
        let btn = match button {
            MouseButton::Left => input::MouseButton::Left,
            MouseButton::Middle => input::MouseButton::Middle,
            MouseButton::Right => input::MouseButton::Right,
            _ => return,
        };
        let pressed = state == ElementState::Pressed;

        // Programs that track the mouse get the clicks; shift forces selection.
        if mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift_key() {
            pane.write(mouse_report(btn, pressed, col, line, self.modifiers, None, mode));
            self.mouse.reporting = pressed.then_some(btn);
            return;
        }
        self.mouse.reporting = None;
        if btn != input::MouseButton::Left {
            return;
        }

        if !pressed {
            self.mouse.selecting = false;
            let mut term = pane.term.lock();
            if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                term.selection = None;
            }
            self.window.request_redraw();
            return;
        }

        if self.modifiers.super_key() {
            if let Some(url) = self.url_at(pane, line, col) {
                crate::macos::open_url(&url);
                return;
            }
        }

        let now = Instant::now();
        self.mouse.clicks = match self.mouse.last_click {
            Some((t, p, pt)) if p == id && pt == point && now - t < Duration::from_millis(400) => self.mouse.clicks % 3 + 1,
            _ => 1,
        };
        self.mouse.last_click = Some((now, id, point));
        let ty = match self.mouse.clicks {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        pane.term.lock().selection = Some(Selection::new(ty, point, side));
        self.mouse.selecting = true;
        self.window.request_redraw();
    }

    fn url_at(&self, pane: &Pane, line: usize, col: usize) -> Option<String> {
        let term = pane.term.lock();
        let offset = term.grid().display_offset() as i32;
        let row = &term.grid()[Line(line as i32 - offset)];
        let text: String = (0..term.columns()).map(|c| row[Column(c)].c).collect();
        input::url_at(&text, col)
    }

    pub fn wheel(&mut self, delta: MouseScrollDelta) {
        let (x, y) = (self.mouse.pos.x as f32, self.mouse.pos.y as f32);
        let Some((id, g)) = self.pane_at(x, y) else { return };
        let Some(pane) = self.panes.get(&id) else { return };
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, dy) => dy as f64 * 3.0,
            MouseScrollDelta::PixelDelta(p) => {
                self.mouse.scroll_acc += p.y / self.glyphs.metrics.cell_h as f64;
                let whole = self.mouse.scroll_acc.trunc();
                self.mouse.scroll_acc -= whole;
                whole
            }
        } as i32;
        if lines == 0 {
            return;
        }
        let (_, _, col, line) = self.cell_at(pane, &g);
        let mut term = pane.term.lock();
        let mode = *term.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift_key() {
            drop(term);
            let btn = if lines > 0 { input::MouseButton::WheelUp } else { input::MouseButton::WheelDown };
            for _ in 0..lines.unsigned_abs() {
                pane.write(mouse_report(btn, true, col, line, self.modifiers, None, mode));
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) && !self.modifiers.shift_key() {
            drop(term);
            let key = if lines > 0 { "A" } else { "B" };
            let seq = if mode.contains(TermMode::APP_CURSOR) { format!("\x1bO{key}") } else { format!("\x1b[{key}") };
            pane.write(seq.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            term.scroll_display(Scroll::Delta(lines));
            self.window.request_redraw();
        }
    }

    // ---- drawing ------------------------------------------------------

    pub fn render(&mut self, gpu: &Gpu) {
        let mut back = Vec::with_capacity(4096);
        let mut front = Vec::with_capacity(4096);
        let active = self.active_pane_id();
        let multiple = self.geometry.len() > 1;
        self.draw_logo(&mut back);
        let ids: Vec<PaneId> = self.geometry.keys().copied().collect();
        for id in ids {
            let g = self.geometry[&id];
            let is_active = Some(id) == active;
            if multiple {
                let bell = self.panes.get(&id).is_some_and(|p| p.bell);
                let color = if is_active {
                    theme::ACTIVE_BORDER
                } else if bell {
                    theme::BELL_BORDER
                } else {
                    theme::INACTIVE_BORDER
                };
                push_frame(&mut back, g.border, config::BORDER_WIDTH_PX, rgba(color, 1.0));
            }
            let text_alpha = if multiple && !is_active { config::INACTIVE_TEXT_ALPHA } else { 1.0 };
            self.draw_pane(gpu, id, g.text, is_active && self.focused, text_alpha, &mut back, &mut front);
        }
        self.draw_tab_bar(gpu, &mut back, &mut front);

        back.append(&mut front);
        let snapshot = std::env::var_os("PURR_SNAPSHOT").map(PathBuf::from);
        self.canvas.render(gpu, rgba(theme::BACKGROUND, config::BACKGROUND_OPACITY), &back, snapshot.as_deref());
        if std::mem::take(&mut self.glyphs.overflowed) {
            self.window.request_redraw();
        }
    }

    /// The purr logo, faint, in the top-right corner, under the text and any cell backgrounds.
    /// Its 272×110-unit box has the drawing within x 14..268 and y 10.6..106, so that is what gets aligned.
    fn draw_logo(&self, back: &mut Vec<Instance>) {
        let s = self.scale();
        let unit = config::LOGO_HEIGHT * s / 110.0;
        let (w, h) = (272.0 * unit, 110.0 * unit);
        let inset = (config::WINDOW_MARGIN + config::WINDOW_PADDING) * s;
        let x = (self.window.inner_size().width as f32 - inset - 268.0 * unit).round();
        let y = (inset - 10.6 * unit).round();
        back.push(Instance::shape(LOGO, x, y, w, h, rgba(theme::LOGO, config::LOGO_ALPHA)));
        back.push(Instance::shape(WORDMARK, x, y, w, h, rgba(theme::FOREGROUND, config::WORDMARK_ALPHA)));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pane(&mut self, gpu: &Gpu, id: PaneId, area: Rect, focused: bool, text_alpha: f32, back: &mut Vec<Instance>, front: &mut Vec<Instance>) {
        let Some(pane) = self.panes.get(&id) else { return };
        let term = pane.term.clone();
        let term = term.lock();
        let content = term.renderable_content();
        let m = &self.glyphs.metrics;
        let (cw, ch, baseline) = (m.cell_w, m.cell_h, m.baseline);
        let (ul_pos, ul_h, strike_pos) = (m.underline_pos, m.underline_thickness, m.strikeout_pos);
        let offset = content.display_offset as i32;
        let colors = content.colors;
        let selection = content.selection;
        let cursor = content.cursor;
        let cursor_line = cursor.point.line.0 + offset;
        let cursor_col = cursor.point.column.0;
        let block_cursor = focused && cursor.shape == CursorShape::Block;

        for cell in content.display_iter {
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let line = cell.point.line.0 + offset;
            let col = cell.point.column.0;
            let x = (area.x + col as f32 * cw).round();
            let y = (area.y + line as f32 * ch).round();
            let width = if flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };

            let mut fg = resolve(cell.fg, colors);
            let mut bg = resolve(cell.bg, colors);
            let mut bg_default = cell.bg == Color::Named(NamedColor::Background);
            if flags.contains(Flags::DIM) {
                fg = theme::dim(fg);
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                bg_default = false;
            }
            if selection.is_some_and(|s| s.contains(cell.point)) {
                fg = theme::SELECTION_FG;
                bg = theme::SELECTION_BG;
                bg_default = false;
            }
            let is_cursor = line == cursor_line && col == cursor_col;
            if is_cursor && block_cursor {
                fg = theme::CURSOR_TEXT;
                bg = theme::CURSOR;
                bg_default = false;
            }
            if !bg_default {
                back.push(Instance::rect(x, y, cw * width, ch, rgba(bg, 1.0)));
            }

            let c = cell.c;
            if c != ' ' && c != '\t' && !flags.contains(Flags::HIDDEN) {
                let style = match (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)) {
                    (true, true) => FontStyle::BoldItalic,
                    (true, false) => FontStyle::Bold,
                    (false, true) => FontStyle::Italic,
                    _ => FontStyle::Regular,
                };
                if let Some(glyph) = self.glyphs.get(&gpu.queue, &self.canvas.atlas, c, style) {
                    let gx = (x + glyph.left).round();
                    let gy = (y + baseline - glyph.top).round();
                    front.push(Instance::glyph(gx, gy, glyph.uv, rgba(fg, text_alpha), glyph.colored));
                }
            }
            if flags.intersects(Flags::ALL_UNDERLINES) {
                front.push(Instance::rect(x, y + ul_pos, cw * width, ul_h, rgba(fg, text_alpha)));
            }
            if flags.contains(Flags::STRIKEOUT) {
                front.push(Instance::rect(x, y + strike_pos, cw * width, ul_h, rgba(fg, text_alpha)));
            }
        }

        // The cursor, unless it's a focused block (drawn with the cell above).
        if cursor.shape != CursorShape::Hidden && cursor_line >= 0 && (cursor_line as usize) < term.screen_lines() && !block_cursor {
            let x = (area.x + cursor_col as f32 * cw).round();
            let y = (area.y + cursor_line as f32 * ch).round();
            let color = rgba(theme::CURSOR, 1.0);
            let thick = (self.scale() * 1.5).round().max(1.0);
            match cursor.shape {
                CursorShape::Beam => front.push(Instance::rect(x, y, thick, ch, color)),
                CursorShape::Underline => front.push(Instance::rect(x, y + ch - thick, cw, thick, color)),
                _ => push_frame(front, Rect::new(x, y, cw, ch), thick, color),
            }
        }
    }

    /// kitty's `tab_bar_style powerline` with `tab_powerline_style slanted`, at the bottom.
    fn draw_tab_bar(&mut self, gpu: &Gpu, back: &mut Vec<Instance>, front: &mut Vec<Instance>) {
        self.tab_hits.clear();
        let h = self.tab_bar_height();
        if h == 0.0 {
            return;
        }
        let size = self.window.inner_size();
        let (cw, baseline) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.baseline);
        let y = size.height as f32 - h;
        back.push(Instance::rect(0.0, y, size.width as f32, h, rgba(theme::TAB_BAR_BG, config::BACKGROUND_OPACITY)));

        let mut x = 0.0;
        for i in 0..self.tabs.len() {
            let is_active = i == self.active_tab;
            let (fg, bg) = if is_active {
                (theme::ACTIVE_TAB_FG, theme::ACTIVE_TAB_BG)
            } else {
                (theme::INACTIVE_TAB_FG, theme::INACTIVE_TAB_BG)
            };
            let tab = &self.tabs[i];
            let pane = tab.active_pane().and_then(|id| self.panes.get(&id));
            let bell = !is_active && tab.panes.iter().any(|id| self.panes.get(id).is_some_and(|p| p.bell));
            let title = pane.map_or("purr", |p| p.title.as_str());
            let mut label: String = format!("{}{}: {}", if bell { "🔔 " } else { "" }, i + 1, title);
            if label.chars().count() > config::TAB_TITLE_MAX_CHARS {
                label = label.chars().take(config::TAB_TITLE_MAX_CHARS - 1).collect::<String>() + "…";
            }
            let text_w = (label.chars().count() as f32 + 2.0) * cw;
            let start = x;
            // Slanted left edge, body, slanted right edge.
            back.push(Instance::shape(TRIANGLE_LOWER_RIGHT, x, y, cw, h, rgba(bg, 1.0)));
            x += cw;
            back.push(Instance::rect(x, y, text_w, h, rgba(bg, 1.0)));
            let mut tx = x + cw;
            for c in label.chars() {
                let style = if is_active { FontStyle::Bold } else { FontStyle::Regular };
                if let Some(glyph) = self.glyphs.get(&gpu.queue, &self.canvas.atlas, c, style) {
                    front.push(Instance::glyph((tx + glyph.left).round(), (y + baseline - glyph.top).round(), glyph.uv, rgba(fg, 1.0), glyph.colored));
                }
                tx += cw;
            }
            x += text_w;
            back.push(Instance::shape(TRIANGLE_UPPER_LEFT, x, y, cw, h, rgba(bg, 1.0)));
            x += cw;
            self.tab_hits.push((Rect::new(start, y, x - start, h), i));
            // Tabs overlap at their slants, like kitty's.
            x -= cw * 0.5;
        }
    }

    pub fn bell(&mut self, id: PaneId) {
        let unseen = Some(id) != self.active_pane_id() || !self.focused;
        if let Some(pane) = self.panes.get_mut(&id) {
            if unseen {
                pane.bell = true;
            }
        }
        if !self.focused {
            self.window.request_user_attention(Some(UserAttentionType::Informational));
        }
        self.window.request_redraw();
    }

    /// A colour from the palette, for programs that ask (OSC 4/10/11).
    pub fn color_for(&self, id: PaneId, index: usize) -> Rgb {
        let override_ = self.panes.get(&id).and_then(|p| p.term.lock().colors()[index]);
        override_.map_or_else(|| default_color(index), |c| [c.r, c.g, c.b])
    }

    pub fn text_area_size(&self, id: PaneId) -> Option<WindowSize> {
        let pane = self.panes.get(&id)?;
        let m = &self.glyphs.metrics;
        Some(WindowSize {
            num_lines: pane.lines() as u16,
            num_cols: pane.cols() as u16,
            cell_width: m.cell_w as u16,
            cell_height: m.cell_h as u16,
        })
    }
}

fn push_frame(out: &mut Vec<Instance>, r: Rect, t: f32, color: [f32; 4]) {
    out.push(Instance::rect(r.x, r.y, r.w, t, color));
    out.push(Instance::rect(r.x, r.y + r.h - t, r.w, t, color));
    out.push(Instance::rect(r.x, r.y + t, t, r.h - 2.0 * t, color));
    out.push(Instance::rect(r.x + r.w - t, r.y + t, t, r.h - 2.0 * t, color));
}

fn mouse_report(btn: input::MouseButton, pressed: bool, col: usize, line: usize, mods: ModifiersState, held: Option<input::MouseButton>, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::SGR_MOUSE) {
        input::sgr_mouse(btn, pressed, col, line, mods, held)
    } else {
        input::legacy_mouse(btn, pressed, col, line, held)
    }
}

fn resolve(color: Color, colors: &Colors) -> Rgb {
    match color {
        Color::Spec(c) => [c.r, c.g, c.b],
        Color::Indexed(i) => colors[i as usize].map_or_else(|| theme::indexed(i), |c| [c.r, c.g, c.b]),
        Color::Named(n) => colors[n].map_or_else(|| default_color(n as usize), |c| [c.r, c.g, c.b]),
    }
}

fn default_color(index: usize) -> Rgb {
    const FG: usize = NamedColor::Foreground as usize;
    const BG: usize = NamedColor::Background as usize;
    const CURSOR: usize = NamedColor::Cursor as usize;
    const DIM_BLACK: usize = NamedColor::DimBlack as usize;
    const DIM_WHITE: usize = NamedColor::DimWhite as usize;
    const BRIGHT_FG: usize = NamedColor::BrightForeground as usize;
    const DIM_FG: usize = NamedColor::DimForeground as usize;
    match index {
        0..=255 => theme::indexed(index as u8),
        FG | BRIGHT_FG => theme::FOREGROUND,
        BG => theme::BACKGROUND,
        CURSOR => theme::CURSOR,
        DIM_BLACK..=DIM_WHITE => theme::dim(theme::ANSI[index - DIM_BLACK]),
        DIM_FG => theme::dim(theme::FOREGROUND),
        _ => theme::FOREGROUND,
    }
}

/// The system clipboard, which can fail to open in odd sessions.
pub struct Clipboard(Option<arboard::Clipboard>);

impl Clipboard {
    pub fn new() -> Self {
        Clipboard(arboard::Clipboard::new().ok())
    }
    pub fn get(&mut self) -> Option<String> {
        self.0.as_mut()?.get_text().ok()
    }
    pub fn set(&mut self, text: String) {
        if let Some(c) = self.0.as_mut() {
            let _ = c.set_text(text);
        }
    }
}

pub fn create(event_loop: &ActiveEventLoop) -> Option<Arc<Window>> {
    match event_loop.create_window(window_attributes()) {
        Ok(w) => Some(Arc::new(w)),
        Err(e) => {
            eprintln!("[purr] could not open a window: {e}");
            None
        }
    }
}
