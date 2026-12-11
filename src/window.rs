//! One OS window: its tabs, each tab's panes in a layout, input and drawing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{ClearMode, Color, CursorShape, Handler, NamedColor};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, Fullscreen, UserAttentionType, Window, WindowId};

use crate::agents::{self, AgentState, Foreground, Signal};
use crate::bindings::{self, Action, KeyId, Panel};
use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::{FontStyle, GlyphCache};
use crate::gpu::{Canvas, Gpu, Instance, LOGO, TRIANGLE_LOWER_RIGHT, TRIANGLE_UPPER_LEFT, WORDMARK};
use crate::input;
use crate::layout::{Layout, Rect};
use crate::palette::{self, Command, Entry, Mode, Palette, PaletteAction, Pick};
use crate::pane::{self, Pane, PaneId, UserEvent};
use crate::state::{SavedPane, SavedTab, SavedWorkspace};

/// Things only the application can do.
pub enum AppRequest {
    NewOsWindow(Option<PathBuf>),
    CloseOsWindow,
    Quit,
    OpenPalette,
    Jump(PaneId),
    Palette(PaletteAction),
    ToggleAgentMode,
    /// The state needs saving.
    Changed,
}

/// What the window needs to create panes.
pub struct Spawner {
    pub proxy: EventLoopProxy<UserEvent>,
    pub next_id: PaneId,
    pub socket: PathBuf,
    pub next_workspace: u64,
}

impl Spawner {
    fn new_workspace_id(&mut self) -> u64 {
        let id = self.next_workspace;
        self.next_workspace += 1;
        id
    }

    fn spawn(&mut self, size: WindowSize, cwd: Option<PathBuf>) -> Option<Pane> {
        self.next_id += 1;
        let env = HashMap::from([
            ("PURR_SOCKET".to_string(), self.socket.to_string_lossy().into_owned()),
            ("PURR_PANE".to_string(), self.next_id.to_string()),
        ]);
        match Pane::spawn(self.next_id, self.proxy.clone(), size, cwd, env) {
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

/// A named group of tabs; one is shown at a time. Without agent mode there is a single hidden one.
pub struct Workspace {
    pub id: u64,
    pub name: String,
    pub root: PathBuf,
    tabs: Vec<Tab>,
    active_tab: usize,
    branch: Option<String>,
}

/// A row of the sidebar: a workspace, one of the active workspace's tabs, or a pane (session).
#[derive(Clone, Copy, PartialEq)]
enum SidebarHit {
    Workspace(usize),
    Tab(usize),
    Pane(PaneId),
}

/// The open palette: the query, and what it can show.
struct PaletteState {
    p: Palette,
    entries: Vec<Entry>,
    commands: Vec<Command>,
    shortcuts: Vec<Command>,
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

/// A pane that started waiting or finished while you weren't looking.
pub struct Alert {
    pub pane: PaneId,
    pub state: AgentState,
    /// Where it comes from, in purr's own words: the agent and the workspace.
    pub source: String,
    /// The pane's title, which the program in it chose.
    pub title: String,
}

pub struct OsWindow {
    pub window: Arc<Window>,
    canvas: Canvas,
    glyphs: GlyphCache,
    font_size: f32,
    panes: HashMap<PaneId, Pane>,
    workspaces: Vec<Workspace>,
    active_ws: usize,
    /// Which saved window this is, so a relaunch can put workspaces back.
    pub slot: u32,
    agent_mode: bool,
    palette: Option<PaletteState>,
    sidebar_hits: Vec<(Rect, SidebarHit)>,
    /// Where the keyboard goes, and the highlighted row of each sidebar panel.
    panel: Panel,
    cursor: [usize; 2],
    /// Debug builds' `PURR_DEMO` clicks, replayed after a frame has placed everything.
    demo_clicks: Vec<(f64, f64)>,
    /// Workspaces that closed since the app last looked; they leave the saved state.
    pub closed_workspaces: Vec<u64>,
    geometry: HashMap<PaneId, PaneGeometry>,
    tab_hits: Vec<(Rect, usize)>,
    mouse: Mouse,
    modifiers: ModifiersState,
    preedit: bool,
    focused: bool,
    proc_cache: HashMap<libc::pid_t, Option<(String, Vec<String>)>>,
    last_branch: Instant,
}

fn dir_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| String::from("~"), |n| n.to_string_lossy().into_owned())
}

fn clip(s: &str, cols: usize) -> String {
    if s.chars().count() <= cols { s.to_string() } else { s.chars().take(cols.saturating_sub(1)).collect::<String>() + "…" }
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
    pub fn new(
        window: Arc<Window>,
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        spawner: &mut Spawner,
        cwd: Option<PathBuf>,
    ) -> Option<OsWindow> {
        let mut w = Self::build(window, gpu, surface);
        // The hidden workspace every window has; agent mode shows it in the sidebar.
        let root = cwd.clone().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/"));
        w.push_workspace(spawner, dir_name(&root), root);
        w.new_tab(spawner, cwd);
        w.workspaces.last().is_some_and(|ws| !ws.tabs.is_empty()).then_some(w)
    }

    /// A window with the saved workspaces, each with fresh shells in the saved folders.
    /// Agents that were running get their resume command typed but not run.
    pub fn restore(
        window: Arc<Window>,
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        spawner: &mut Spawner,
        saved: &[SavedWorkspace],
    ) -> Option<OsWindow> {
        let mut w = Self::build(window, gpu, surface);
        w.agent_mode = true;
        for s in saved {
            w.add_saved(spawner, s);
        }
        (!w.workspaces.is_empty()).then_some(w)
    }

    /// Adds a saved workspace and shows it. False if none of its panes could start.
    pub fn add_saved(&mut self, spawner: &mut Spawner, saved: &SavedWorkspace) -> bool {
        spawner.next_workspace = spawner.next_workspace.max(saved.id + 1);
        let mut tabs = Vec::new();
        for st in &saved.tabs {
            let mut panes = Vec::new();
            for sp in &st.panes {
                let cwd = sp.cwd.clone().filter(|p| p.is_dir()).or_else(|| Some(saved.root.clone()).filter(|p| p.is_dir()));
                let Some(mut pane) = spawner.spawn(self.provisional_size(), cwd) else { continue };
                if let Some(key) = sp.agent.as_deref() {
                    pane.agent.kind = agents::by_key(key);
                    pane.agent.session_id = sp.session_id.clone();
                    pane.prefill = agents::resume_command(key, sp.session_id.as_deref());
                }
                panes.push(pane.id);
                self.panes.insert(pane.id, pane);
            }
            if !panes.is_empty() {
                let layout = Layout::from_name(&st.layout).unwrap_or(Layout::Horizontal);
                tabs.push(Tab { active: st.active.min(panes.len() - 1), panes, layout });
            }
        }
        if tabs.is_empty() {
            return false;
        }
        let active_tab = saved.active_tab.min(tabs.len() - 1);
        self.workspaces.push(Workspace {
            id: saved.id,
            name: saved.name.clone(),
            root: saved.root.clone(),
            tabs,
            active_tab,
            branch: None,
        });
        self.focus_workspace(self.workspaces.len() - 1);
        true
    }

    /// The saved form of every workspace, for state.toml.
    pub fn snapshot(&self) -> Vec<SavedWorkspace> {
        self.workspaces
            .iter()
            .map(|ws| SavedWorkspace {
                id: ws.id,
                name: ws.name.clone(),
                root: ws.root.clone(),
                window: Some(self.slot),
                active_tab: ws.active_tab,
                tabs: ws
                    .tabs
                    .iter()
                    .map(|t| SavedTab {
                        layout: t.layout.name().to_string(),
                        active: t.active,
                        panes: t
                            .panes
                            .iter()
                            .filter_map(|id| self.panes.get(id))
                            .map(|p| SavedPane {
                                cwd: p.cwd(),
                                agent: p.agent.kind.map(|k| k.key.to_string()),
                                session_id: p.agent.session_id.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect()
    }

    fn push_workspace(&mut self, spawner: &mut Spawner, name: String, root: PathBuf) {
        let id = spawner.new_workspace_id();
        self.workspaces.push(Workspace { id, name, root, tabs: Vec::new(), active_tab: 0, branch: None });
        self.active_ws = self.workspaces.len() - 1;
    }

    /// A new workspace with one shell in `root`, shown at once. Agent mode only.
    pub fn new_workspace(&mut self, spawner: &mut Spawner, name: String, root: PathBuf) -> bool {
        if !self.agent_mode {
            return false;
        }
        self.send_focus(false);
        let previous = self.active_ws;
        self.push_workspace(spawner, name, root.clone());
        self.new_tab(spawner, Some(root));
        if self.ws().is_some_and(|ws| ws.tabs.is_empty()) {
            // The shell wouldn't start: undo.
            self.workspaces.pop();
            self.active_ws = previous;
            return false;
        }
        true
    }

    pub fn close_workspace(&mut self) {
        if !self.agent_mode || self.active_ws >= self.workspaces.len() {
            return;
        }
        let ws = self.workspaces.remove(self.active_ws);
        self.closed_workspaces.push(ws.id);
        for tab in ws.tabs {
            for id in tab.panes {
                self.panes.remove(&id);
            }
        }
        self.active_ws = self.active_ws.min(self.workspaces.len().saturating_sub(1));
        self.after_focus_change();
        self.relayout();
    }

    fn focus_workspace(&mut self, i: usize) {
        if i < self.workspaces.len() && i != self.active_ws {
            self.send_focus(false);
            self.active_ws = i;
            self.after_focus_change();
            self.relayout();
        }
    }

    fn cycle_workspace(&mut self, delta: isize) {
        let n = self.workspaces.len() as isize;
        if n > 1 {
            self.focus_workspace((self.active_ws as isize + delta).rem_euclid(n) as usize);
        }
    }

    pub fn set_agent_mode(&mut self, on: bool) {
        self.agent_mode = on;
        self.panel = Panel::Terminal;
        self.palette = None;
        self.sidebar_hits.clear();
        self.relayout();
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether `pane` has the keyboard: the active pane of the focused window.
    pub fn has_keyboard(&self, pane: PaneId) -> bool {
        self.focused && self.active_pane_id() == Some(pane)
    }

    /// Switches to the workspace, tab and pane that hold `pane`.
    pub fn jump_to(&mut self, pane: PaneId) {
        let Some((wi, ti, pi)) = self.workspaces.iter().enumerate().find_map(|(wi, ws)| {
            ws.tabs.iter().enumerate().find_map(|(ti, t)| t.panes.iter().position(|p| *p == pane).map(|pi| (wi, ti, pi)))
        }) else {
            return;
        };
        self.send_focus(false);
        self.active_ws = wi;
        self.workspaces[wi].active_tab = ti;
        self.workspaces[wi].tabs[ti].active = pi;
        self.after_focus_change();
        self.relayout();
    }

    fn build(window: Arc<Window>, gpu: &Gpu, surface: wgpu::Surface<'static>) -> OsWindow {
        crate::macos::set_blur(&window, config::BACKGROUND_BLUR);
        window.set_cursor(CursorIcon::Text);
        window.set_ime_allowed(true);
        let size = window.inner_size();
        let canvas = Canvas::new(gpu, surface, size.width, size.height);
        let font_size = config::FONT_SIZE;
        let glyphs = GlyphCache::new(font_size * window.scale_factor() as f32).expect("load font");
        OsWindow {
            window,
            canvas,
            glyphs,
            font_size,
            panes: HashMap::new(),
            workspaces: Vec::new(),
            active_ws: 0,
            slot: 0,
            agent_mode: false,
            palette: None,
            sidebar_hits: Vec::new(),
            panel: Panel::Terminal,
            cursor: [0; 2],
            demo_clicks: Vec::new(),
            closed_workspaces: Vec::new(),
            geometry: HashMap::new(),
            tab_hits: Vec::new(),
            mouse: Mouse::default(),
            modifiers: ModifiersState::empty(),
            preedit: false,
            focused: true,
            proc_cache: HashMap::new(),
            last_branch: Instant::now(),
        }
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
        self.workspaces.is_empty()
    }

    fn ws(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active_ws)
    }

    fn tab(&self) -> Option<&Tab> {
        self.ws().and_then(|w| w.tabs.get(w.active_tab))
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.workspaces.get_mut(self.active_ws).and_then(|w| w.tabs.get_mut(w.active_tab))
    }

    fn tab_count(&self) -> usize {
        self.ws().map_or(0, |w| w.tabs.len())
    }

    fn active_tab(&self) -> usize {
        self.ws().map_or(0, |w| w.active_tab)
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
        if self.tab_count() > 1 { self.glyphs.metrics.cell_h } else { 0.0 }
    }

    /// Agent mode's sidebar takes this much of the window's left edge.
    fn sidebar_width(&self) -> f32 {
        if self.agent_mode { (config::SIDEBAR_COLS as f32 * self.glyphs.metrics.cell_w).round() } else { 0.0 }
    }

    // ---- layout -------------------------------------------------------

    /// Places the active tab's panes and tells each one its new size.
    pub fn relayout(&mut self) {
        self.geometry.clear();
        let Some(tab) = self.tab() else { return };
        let (tab_panes, layout, tab_active) = (tab.panes.clone(), tab.layout, tab.active);
        let size = self.window.inner_size();
        let left = self.sidebar_width();
        let area = Rect::new(left, 0.0, size.width as f32 - left, size.height as f32 - self.tab_bar_height());
        let slots = layout.arrange(area, tab_panes.len(), tab_active);
        let multiple = slots.iter().filter(|s| s.is_some()).count() > 1;
        let s = self.scale();
        // Agent mode frames even a lone pane, so the accent always shows where the keyboard is.
        let border = if multiple || self.agent_mode { config::BORDER_WIDTH_PX } else { 0.0 };
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        for (id, slot) in tab_panes.iter().zip(slots) {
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
            num_cols: (((size.width as f32 - self.sidebar_width()) / cw) as u16).max(2),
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
        let Some(ws) = self.workspaces.get_mut(self.active_ws) else { return };
        let insert_at = if ws.tabs.is_empty() { 0 } else { ws.active_tab + 1 };
        ws.tabs.insert(insert_at, Tab { panes: vec![pane.id], active: 0, layout: Layout::Horizontal });
        self.panes.insert(pane.id, pane);
        self.focus_tab(insert_at);
    }

    fn new_pane(&mut self, spawner: &mut Spawner, cwd: Option<PathBuf>) {
        let size = self.provisional_size();
        let Some(pane) = spawner.spawn(size, cwd) else { return };
        let id = pane.id;
        self.panes.insert(id, pane);
        if let Some(tab) = self.tab_mut() {
            let at = (tab.active + 1).min(tab.panes.len());
            tab.panes.insert(at, id);
            self.focus_pane(at);
        }
        self.relayout();
    }

    /// Drops the workspace at `wi` if it has no tabs left, and remembers that it closed.
    fn drop_workspace_if_empty(&mut self, wi: usize) {
        if !self.workspaces.get(wi).is_some_and(|w| w.tabs.is_empty()) {
            return;
        }
        let gone = self.workspaces.remove(wi);
        self.closed_workspaces.push(gone.id);
        if wi < self.active_ws || self.active_ws >= self.workspaces.len() {
            self.active_ws = self.active_ws.saturating_sub(1);
        }
    }

    /// Closes a pane wherever it lives; empty tabs and workspaces close with it.
    pub fn remove_pane(&mut self, id: PaneId) {
        self.panes.remove(&id);
        let Some(wi) = self.workspaces.iter().position(|w| w.tabs.iter().any(|t| t.panes.contains(&id))) else { return };
        let ws = &mut self.workspaces[wi];
        let ti = ws.tabs.iter().position(|t| t.panes.contains(&id)).unwrap_or(0);
        let tab = &mut ws.tabs[ti];
        let pi = tab.panes.iter().position(|p| *p == id).unwrap_or(0);
        tab.panes.remove(pi);
        if pi < tab.active || tab.active >= tab.panes.len() {
            tab.active = tab.active.saturating_sub(1);
        }
        if tab.panes.is_empty() {
            ws.tabs.remove(ti);
            if ti < ws.active_tab || ws.active_tab >= ws.tabs.len() {
                ws.active_tab = ws.active_tab.saturating_sub(1);
            }
        }
        self.drop_workspace_if_empty(wi);
        self.after_focus_change();
        self.relayout();
    }

    fn close_tab(&mut self) {
        let wi = self.active_ws;
        let Some(ws) = self.workspaces.get_mut(wi) else { return };
        if ws.active_tab >= ws.tabs.len() {
            return;
        }
        let tab = ws.tabs.remove(ws.active_tab);
        ws.active_tab = ws.active_tab.min(ws.tabs.len().saturating_sub(1));
        for id in tab.panes {
            self.panes.remove(&id);
        }
        self.drop_workspace_if_empty(wi);
        self.after_focus_change();
        self.relayout();
    }

    fn focus_tab(&mut self, i: usize) {
        if i < self.tab_count() {
            self.send_focus(false);
            self.workspaces[self.active_ws].active_tab = i;
            self.after_focus_change();
            self.relayout();
        }
    }

    fn focus_pane(&mut self, i: usize) {
        let Some(tab) = self.tab() else { return };
        if i >= tab.panes.len() || i == tab.active {
            return;
        }
        self.send_focus(false);
        if let Some(tab) = self.tab_mut() {
            tab.active = i;
        }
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

    /// Next / previous window. In agent mode the sidebar's two panels are stops in the same
    /// ring, before the panes: workspaces, sessions, pane 1, pane 2, … and round again.
    fn cycle_pane(&mut self, delta: isize) {
        let Some(tab) = self.tab() else { return };
        let (n, active) = (tab.panes.len(), tab.active);
        if !self.agent_mode {
            if n > 1 {
                self.focus_pane((active as isize + delta).rem_euclid(n as isize) as usize);
            }
            return;
        }
        let here = match self.panel {
            Panel::Workspaces => 0,
            Panel::Sessions => 1,
            Panel::Terminal => 2 + active,
        };
        let next = (here as isize + delta).rem_euclid(2 + n as isize) as usize;
        match next {
            0 => self.focus_panel(Panel::Workspaces),
            1 => self.focus_panel(Panel::Sessions),
            i => {
                self.focus_pane(i - 2);
                self.focus_panel(Panel::Terminal);
            }
        }
    }

    fn move_pane(&mut self, delta: isize) {
        let Some(tab) = self.tab_mut() else { return };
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
        let n = self.tab_count() as isize;
        if n < 2 {
            return;
        }
        let ws = &mut self.workspaces[self.active_ws];
        let to = (ws.active_tab as isize + delta).rem_euclid(n) as usize;
        ws.tabs.swap(ws.active_tab, to);
        ws.active_tab = to;
        self.window.request_redraw();
    }

    // ---- actions ------------------------------------------------------

    fn perform(&mut self, action: Action, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        use Action::*;
        let structural = !matches!(
            action,
            SendText(_)
                | Copy
                | Paste
                | FontBigger
                | FontSmaller
                | FontReset
                | ScrollLineUp
                | ScrollLineDown
                | ScrollPageUp
                | ScrollPageDown
                | ScrollTop
                | ScrollBottom
                | ClearToCursor
                | ToggleFullscreen
                | Minimize
                | Hide
                | TogglePalette
                | FocusWorkspace(_)
                | NextWorkspace
                | PrevWorkspace
                | FocusPanel(_)
        );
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
                if let Some(tab) = self.tab_mut() {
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
            NextTab => self.focus_tab((self.active_tab() + 1) % self.tab_count().max(1)),
            PrevTab => self.focus_tab((self.active_tab() + self.tab_count().max(1) - 1) % self.tab_count().max(1)),
            MoveTabForward => self.move_tab(1),
            MoveTabBackward => self.move_tab(-1),
            CloseOsWindow => return Some(AppRequest::CloseOsWindow),
            Quit => return Some(AppRequest::Quit),
            NextLayout | GotoLayout(_) => {
                if let Some(tab) = self.tab_mut() {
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
                    if !input::paste_runs_commands(&text, mode) || confirm_paste(&text) {
                        pane.write(input::paste_bytes(&text, mode));
                        self.scroll(Scroll::Bottom);
                    }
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
            TogglePalette => {
                if self.palette.take().is_none() {
                    return Some(AppRequest::OpenPalette);
                }
            }
            ToggleAgentMode => return Some(AppRequest::ToggleAgentMode),
            FocusWorkspace(i) if self.agent_mode => self.focus_workspace(i),
            NextWorkspace if self.agent_mode => self.cycle_workspace(1),
            PrevWorkspace if self.agent_mode => self.cycle_workspace(-1),
            FocusWorkspace(_) | NextWorkspace | PrevWorkspace => {}
            FocusTab(i) => self.focus_tab(i),
            FocusPanel(p) => self.focus_panel(p),
        }
        self.window.request_redraw();
        structural.then_some(AppRequest::Changed)
    }

    /// Debug builds only: `PURR_DEMO="new_window,new_tab,..."` replays actions at
    /// startup and `PURR_DEMO_TYPE` types into every pane, to check layouts without a keyboard.
    /// `palette` opens the palette with `PURR_DEMO_QUERY` typed in.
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

    fn write_to_active(&mut self, bytes: &'static [u8]) {
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(Scroll::Bottom);
            pane.write(bytes);
            self.note_input();
        }
    }

    /// Tells the active pane's tracker that you typed.
    fn note_input(&mut self) {
        if let Some(id) = self.active_pane_id() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.agent.on(Signal::Input, Instant::now());
            }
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
        let action = bindings::lookup(&id, mods);
        if self.palette.is_some() {
            return match action {
                Some(a @ (Action::TogglePalette | Action::Quit)) => self.perform(a, spawner, clipboard),
                _ => self.palette_key(&event),
            };
        }
        if let Some(action) = action {
            return self.perform(action, spawner, clipboard);
        }
        if self.panel != Panel::Terminal {
            return self.sidebar_key(&id, spawner, clipboard);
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
            self.note_input();
        }
        None
    }

    pub fn ime_preedit(&mut self, text: &str) {
        self.preedit = !text.is_empty();
    }

    pub fn ime_commit(&mut self, text: String) {
        self.preedit = false;
        if let Some(st) = self.palette.as_mut() {
            st.p.insert(&text);
            self.window.request_redraw();
            return;
        }
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(Scroll::Bottom);
            pane.write(text.into_bytes());
            self.note_input();
        }
    }

    // ---- palette ------------------------------------------------------

    /// One entry per pane in every workspace of this window.
    pub fn palette_entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for ws in &self.workspaces {
            for tab in &ws.tabs {
                for id in &tab.panes {
                    let Some(pane) = self.panes.get(id) else { continue };
                    let agent = pane.agent.kind.map_or("", |k| k.label);
                    let cwd = pane.cwd().map(|p| p.display().to_string()).unwrap_or_default();
                    let branch = ws.branch.clone().unwrap_or_default();
                    let what = if agent.is_empty() { pane.title.as_str() } else { agent };
                    out.push(Entry {
                        pane: *id,
                        label: format!("{} · {}", ws.name, what),
                        detail: if branch.is_empty() { cwd.clone() } else { format!("{branch}  {cwd}") },
                        haystack: format!("{} {} {} {} {}", ws.name, branch, agent, pane.title, cwd),
                        waiting: pane.agent.state == AgentState::Waiting,
                        last_active: pane.agent.last_active,
                    });
                }
            }
        }
        out
    }

    /// Opens the palette with the app's `commands`; the window adds its own.
    pub fn open_palette(&mut self, entries: Vec<Entry>, app: Vec<Command>) {
        let mut commands = self.window_commands();
        // Going somewhere first, then the app's commands, then the rest of the window's.
        let split = commands.iter().position(|c| !c.label.starts_with("Go to")).unwrap_or(commands.len());
        let rest = commands.split_off(split);
        commands.extend(app);
        commands.extend(rest);
        let shortcuts = palette::shortcuts();
        self.palette = Some(PaletteState { p: Palette::default(), entries, commands, shortcuts });
        self.window.request_redraw();
    }

    /// What this window can do from the palette, each with its shortcut.
    fn window_commands(&self) -> Vec<Command> {
        use Action::*;
        let w = PaletteAction::Window;
        let mut out = Vec::new();
        if self.agent_mode {
            for (i, ws) in self.workspaces.iter().enumerate().filter(|(i, _)| *i != self.active_ws) {
                out.push(Command::new(format!("Go to workspace {}: {}", i + 1, ws.name), w(FocusWorkspace(i))));
            }
        }
        if let Some(ws) = self.ws() {
            for (i, tab) in ws.tabs.iter().enumerate().filter(|(i, _)| *i != ws.active_tab) {
                let title = tab.active_pane().and_then(|id| self.panes.get(&id)).map_or("purr", |p| p.title.as_str());
                out.push(Command::new(format!("Go to tab {}: {title}", i + 1), w(FocusTab(i))));
            }
        }
        if self.agent_mode {
            out.push(Command::new("Focus the workspaces panel", w(FocusPanel(Panel::Workspaces))));
            out.push(Command::new("Focus the sessions panel", w(FocusPanel(Panel::Sessions))));
        }
        for (label, action) in [
            ("New tab", NewTab),
            ("Close tab", CloseTab),
            ("New split", NewWindow),
            ("Close split", CloseWindow),
            ("Next layout", NextLayout),
            ("Layout: horizontal", GotoLayout(Layout::Horizontal)),
            ("Layout: fat", GotoLayout(Layout::Fat)),
            ("Layout: grid", GotoLayout(Layout::Grid)),
            ("Layout: stack", GotoLayout(Layout::Stack)),
            ("New OS window", NewOsWindow),
            ("Toggle fullscreen", ToggleFullscreen),
            ("Clear the screen and scrollback", ClearToCursor),
            ("Bigger font", FontBigger),
            ("Smaller font", FontSmaller),
            ("Reset font size", FontReset),
        ] {
            out.push(Command::new(label, w(action)));
        }
        out
    }

    /// The rows the palette shows, best first.
    fn palette_picks(&self) -> Vec<Pick> {
        let Some(st) = &self.palette else { return Vec::new() };
        let q = st.p.needle();
        match st.p.mode() {
            Mode::All => palette::rank_all(&st.entries, &st.commands, q),
            Mode::Commands => palette::rank_commands(&st.commands, q).into_iter().map(Pick::Command).collect(),
            Mode::Shortcuts => palette::rank_commands(&st.shortcuts, q).into_iter().map(Pick::Command).collect(),
        }
    }

    fn palette_key(&mut self, event: &KeyEvent) -> Option<AppRequest> {
        let mods = self.modifiers;
        let len = self.palette_picks().len();
        let st = self.palette.as_mut()?;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.palette = None,
            Key::Named(NamedKey::Enter) => return self.palette_choose(),
            Key::Named(NamedKey::ArrowUp) => st.p.move_selection(-1, len),
            Key::Named(NamedKey::ArrowDown) => st.p.move_selection(1, len),
            Key::Named(NamedKey::Backspace) => st.p.backspace(),
            _ => {
                if mods.super_key() || mods.control_key() {
                    return None;
                }
                if let Some(text) = event.text.as_ref().filter(|t| !t.chars().any(char::is_control)) {
                    st.p.insert(text);
                }
            }
        }
        self.window.request_redraw();
        None
    }

    fn palette_choose(&mut self) -> Option<AppRequest> {
        let picks = self.palette_picks();
        let st = self.palette.as_mut()?;
        let pick = *picks.get(st.p.selected)?;
        self.window.request_redraw();
        let action = match (st.p.mode(), pick) {
            (_, Pick::Pane(i)) => {
                let pane = st.entries[i].pane;
                self.palette = None;
                return Some(AppRequest::Jump(pane));
            }
            (Mode::Shortcuts, Pick::Command(i)) => st.shortcuts[i].action.clone(),
            (_, Pick::Command(i)) => st.commands[i].action.clone(),
        };
        if action == PaletteAction::ShowShortcuts {
            st.p = Palette { query: "?".to_string(), selected: 0 };
            return None;
        }
        self.palette = None;
        Some(AppRequest::Palette(action))
    }

    /// Types `query` into the open palette, e.g. `?` for the shortcut list.
    pub fn set_palette_query(&mut self, query: &str) {
        if let Some(st) = self.palette.as_mut() {
            st.p = Palette { query: query.to_string(), selected: 0 };
            self.window.request_redraw();
        }
    }

    /// Runs a shortcut's action for the palette, as if its keys were pressed.
    pub fn run_action(&mut self, action: Action, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        self.perform(action, spawner, clipboard)
    }

    // ---- sidebar panels -------------------------------------------------

    /// The workspaces panel's rows: every workspace, with the active one's tabs under it.
    fn workspace_rows(&self) -> Vec<SidebarHit> {
        let mut out = Vec::new();
        for (i, ws) in self.workspaces.iter().enumerate() {
            out.push(SidebarHit::Workspace(i));
            if i == self.active_ws {
                out.extend((0..ws.tabs.len()).map(SidebarHit::Tab));
            }
        }
        out
    }

    /// The sessions panel's rows: every pane of the active workspace.
    fn session_rows(&self) -> Vec<SidebarHit> {
        self.ws().map_or_else(Vec::new, |ws| ws.tabs.iter().flat_map(|t| &t.panes).map(|id| SidebarHit::Pane(*id)).collect())
    }

    /// Where the highlight starts in a panel: on what is showing now.
    fn current_row(&self, panel: Panel) -> usize {
        let (rows, want) = match panel {
            Panel::Workspaces => (self.workspace_rows(), SidebarHit::Tab(self.active_tab())),
            Panel::Sessions => (self.session_rows(), self.active_pane_id().map_or(SidebarHit::Tab(usize::MAX), SidebarHit::Pane)),
            Panel::Terminal => return 0,
        };
        rows.iter().position(|r| *r == want).unwrap_or(0)
    }

    fn focus_panel(&mut self, panel: Panel) {
        let panel = if self.agent_mode { panel } else { Panel::Terminal };
        if panel == self.panel {
            return;
        }
        match panel {
            Panel::Workspaces => self.cursor[0] = self.current_row(panel),
            Panel::Sessions => self.cursor[1] = self.current_row(panel),
            Panel::Terminal => {}
        }
        // Programs see focus leave while the keyboard is in the sidebar.
        self.send_focus(panel == Panel::Terminal);
        self.panel = panel;
        self.window.request_redraw();
    }

    /// A click in the sidebar: anywhere in a panel focuses it; on a row it also highlights the
    /// row and switches to its workspace, tab or session, keeping the keyboard in the panel.
    fn sidebar_click(&mut self, x: f32, y: f32) -> bool {
        if !self.agent_mode || x >= self.sidebar_width() {
            return false;
        }
        let [top, bottom] = self.sidebar_boxes();
        let panel = if top.contains(x, y) {
            Panel::Workspaces
        } else if bottom.contains(x, y) {
            Panel::Sessions
        } else {
            return true;
        };
        let hit = self.sidebar_hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
        self.focus_panel(panel);
        if let Some(hit) = hit {
            self.activate_row(hit);
            let rows = if panel == Panel::Workspaces { self.workspace_rows() } else { self.session_rows() };
            let which = if panel == Panel::Workspaces { 0 } else { 1 };
            if let Some(i) = rows.iter().position(|r| *r == hit) {
                self.cursor[which] = i;
            }
        }
        self.window.request_redraw();
        true
    }

    /// Shows what a sidebar row stands for.
    fn activate_row(&mut self, hit: SidebarHit) {
        match hit {
            SidebarHit::Workspace(i) => self.focus_workspace(i),
            SidebarHit::Tab(t) => self.focus_tab(t),
            SidebarHit::Pane(p) => self.jump_to(p),
        }
    }

    /// Keys while a sidebar panel has the keyboard, lazygit style: j/k or arrows move,
    /// enter opens, 1/2 and tab switch panels, esc goes back to the terminal.
    fn sidebar_key(&mut self, id: &KeyId, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        if self.modifiers.super_key() || self.modifiers.control_key() {
            return None;
        }
        let which = if self.panel == Panel::Workspaces { 0 } else { 1 };
        let rows = if which == 0 { self.workspace_rows() } else { self.session_rows() };
        let up = id.named == Some(NamedKey::ArrowUp) || id.ch == Some('k');
        let down = id.named == Some(NamedKey::ArrowDown) || id.ch == Some('j');
        let open = matches!(id.named, Some(NamedKey::Enter | NamedKey::Space)) || id.ch == Some('l');
        if id.named == Some(NamedKey::Escape) || id.ch == Some('0') || id.ch == Some('q') {
            self.focus_panel(Panel::Terminal);
        } else if id.named == Some(NamedKey::Tab) {
            let next = match self.panel {
                Panel::Workspaces => Panel::Sessions,
                _ => Panel::Terminal,
            };
            self.focus_panel(next);
        } else if id.ch == Some('1') {
            self.focus_panel(Panel::Workspaces);
        } else if id.ch == Some('2') {
            self.focus_panel(Panel::Sessions);
        } else if up || down {
            let last = rows.len().saturating_sub(1);
            let c = &mut self.cursor[which];
            *c = if up { c.saturating_sub(1) } else { (*c + 1).min(last) };
        } else if open {
            match rows.get(self.cursor[which]).copied() {
                Some(SidebarHit::Workspace(i)) if i == self.active_ws => self.focus_panel(Panel::Terminal),
                Some(SidebarHit::Workspace(i)) => {
                    self.focus_workspace(i);
                    // The tabs under it moved the rows; keep the highlight on the workspace.
                    self.cursor[0] = self.workspace_rows().iter().position(|r| *r == SidebarHit::Workspace(self.active_ws)).unwrap_or(0);
                }
                Some(SidebarHit::Tab(t)) => {
                    self.focus_tab(t);
                    self.focus_panel(Panel::Terminal);
                }
                Some(SidebarHit::Pane(p)) => {
                    self.jump_to(p);
                    self.focus_panel(Panel::Terminal);
                }
                None => {}
            }
        } else if id.ch == Some('n') {
            return Some(AppRequest::Palette(PaletteAction::NewWorkspace));
        } else if id.ch == Some('t') {
            self.focus_panel(Panel::Terminal);
            return self.perform(Action::NewTab, spawner, clipboard);
        } else {
            return None;
        }
        self.window.request_redraw();
        None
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
            if self.sidebar_click(x, y) {
                return;
            }
            if let Some((_, tab)) = self.tab_hits.iter().find(|(r, _)| r.contains(x, y)) {
                let tab = *tab;
                self.focus_tab(tab);
                return;
            }
        }
        let Some((id, g)) = self.pane_at(x, y) else { return };
        if state == ElementState::Pressed {
            self.focus_panel(Panel::Terminal);
        }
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
        // With the keyboard in a sidebar panel, no pane shows as the one you type into.
        let typing = self.panel == Panel::Terminal;
        // The window is cleared at the sidebar's opacity, and everything right of the sidebar is
        // brought back up to the terminal's: a over b gives a + b(1 - a).
        let left = self.sidebar_width();
        let clear_alpha = if left > 0.0 { config::SIDEBAR_OPACITY } else { config::BACKGROUND_OPACITY };
        if left > 0.0 {
            let size = self.window.inner_size();
            let lift = (config::BACKGROUND_OPACITY - clear_alpha) / (1.0 - clear_alpha);
            back.push(Instance::rect(left, 0.0, size.width as f32 - left, size.height as f32, rgba(theme::BACKGROUND, lift)));
        }
        self.draw_logo(&mut back);
        let ids: Vec<PaneId> = self.geometry.keys().copied().collect();
        for id in ids {
            let g = self.geometry[&id];
            let is_active = Some(id) == active;
            if multiple || self.agent_mode {
                let bell = self.panes.get(&id).is_some_and(|p| p.bell);
                let color = if is_active && typing {
                    theme::ACTIVE_BORDER
                } else if bell {
                    theme::BELL_BORDER
                } else {
                    theme::INACTIVE_BORDER
                };
                let b = g.border;
                back.push(Instance::frame(
                    b.x,
                    b.y,
                    b.w,
                    b.h,
                    config::FRAME_RADIUS * self.scale(),
                    config::BORDER_WIDTH_PX,
                    rgba(color, 1.0),
                ));
            }
            let text_alpha = if multiple && !is_active { config::INACTIVE_TEXT_ALPHA } else { 1.0 };
            self.draw_pane(gpu, id, g.text, is_active && self.focused && typing, text_alpha, &mut back, &mut front);
        }
        self.draw_tab_bar(gpu, &mut back, &mut front);
        self.draw_sidebar(gpu, &mut back, &mut front);

        back.append(&mut front);
        self.draw_palette(gpu, &mut back);
        let snapshot = std::env::var_os("PURR_SNAPSHOT").map(PathBuf::from);
        self.canvas.render(gpu, rgba(theme::BACKGROUND, clear_alpha), &back, snapshot.as_deref());
        if std::mem::take(&mut self.glyphs.overflowed) {
            self.window.request_redraw();
        }
        for (x, y) in std::mem::take(&mut self.demo_clicks) {
            self.mouse.pos = PhysicalPosition::new(x, y);
            self.mouse_input(ElementState::Pressed, MouseButton::Left);
            self.mouse_input(ElementState::Released, MouseButton::Left);
            self.window.request_redraw();
        }
    }

    /// The purr logo, faint, in the top-right corner, under the text and any cell backgrounds.
    /// Its 272×110-unit box has the drawing within x 14..268 and y 10.6..106, so that is what gets aligned.
    fn draw_logo(&self, back: &mut Vec<Instance>) {
        let s = self.scale();
        let unit = config::LOGO_HEIGHT * s / 110.0;
        let (w, h) = (272.0 * unit, 110.0 * unit);
        let inset = config::LOGO_INSET * s;
        let x = (self.window.inner_size().width as f32 - inset - 268.0 * unit).round();
        let y = (inset - 10.6 * unit).round();
        back.push(Instance::shape(LOGO, x, y, w, h, rgba(theme::LOGO, config::LOGO_ALPHA)));
        back.push(Instance::shape(WORDMARK, x, y, w, h, rgba(theme::FOREGROUND, config::WORDMARK_ALPHA)));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pane(
        &mut self,
        gpu: &Gpu,
        id: PaneId,
        area: Rect,
        focused: bool,
        text_alpha: f32,
        back: &mut Vec<Instance>,
        front: &mut Vec<Instance>,
    ) {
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
        let left = self.sidebar_width();
        back.push(Instance::rect(left, y, size.width as f32 - left, h, rgba(theme::TAB_BAR_BG, config::BACKGROUND_OPACITY)));
        let Some(ws) = self.workspaces.get(self.active_ws) else { return };

        let mut x = left;
        for i in 0..ws.tabs.len() {
            let is_active = i == ws.active_tab;
            let (fg, bg) =
                if is_active { (theme::ACTIVE_TAB_FG, theme::ACTIVE_TAB_BG) } else { (theme::INACTIVE_TAB_FG, theme::INACTIVE_TAB_BG) };
            let tab = &ws.tabs[i];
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
                    front.push(Instance::glyph(
                        (tx + glyph.left).round(),
                        (y + baseline - glyph.top).round(),
                        glyph.uv,
                        rgba(fg, 1.0),
                        glyph.colored,
                    ));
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

    /// Draws one line of text a cell per character, clipped to `max_cols`. Returns the columns used.
    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        gpu: &Gpu,
        out: &mut Vec<Instance>,
        x: f32,
        y: f32,
        text: &str,
        color: Rgb,
        style: FontStyle,
        max_cols: usize,
    ) -> usize {
        let (cw, baseline) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.baseline);
        let text = clip(text, max_cols);
        let mut tx = x;
        let mut used = 0;
        for c in text.chars() {
            if c != ' ' {
                if let Some(g) = self.glyphs.get(&gpu.queue, &self.canvas.atlas, c, style) {
                    out.push(Instance::glyph((tx + g.left).round(), (y + baseline - g.top).round(), g.uv, rgba(color, 1.0), g.colored));
                }
            }
            tx += cw;
            used += 1;
        }
        used
    }

    /// Agent mode's two sidebar panels, framed like panes (accent-coloured only when focused): workspaces on top, sessions below.
    fn sidebar_boxes(&self) -> [Rect; 2] {
        let s = self.scale();
        let m = config::WINDOW_MARGIN * s;
        // Same height as the panes' area, so the tops and bottoms line up with their frames,
        // and the same gap between the two panels as between two panes.
        let w = self.sidebar_width();
        let h = self.window.inner_size().height as f32 - self.tab_bar_height();
        let split = (h / 2.0).round();
        let top = Rect::new(m, m, w - 2.0 * m, split - 2.0 * m);
        let bottom = Rect::new(m, split + m, w - 2.0 * m, h - split - 2.0 * m);
        [top, bottom]
    }

    /// Draws one framed panel, its title as a header line inside the frame, and its rows.
    /// `rows` are (hit, text, dimmed right-hand text, its colour, is current). Returns nothing;
    /// hits go to `sidebar_hits`.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn draw_panel(
        &mut self,
        gpu: &Gpu,
        back: &mut Vec<Instance>,
        front: &mut Vec<Instance>,
        r: Rect,
        title: &str,
        panel: Panel,
        cursor: usize,
        rows: Vec<(SidebarHit, String, String, Rgb, bool)>,
    ) {
        let s = self.scale();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let bw = config::BORDER_WIDTH_PX;
        let pad = (config::WINDOW_PADDING * s).round();
        // Magenta only for the one place the keyboard is, like the panes' frames.
        let focused = self.panel == panel;
        let frame = rgba(if focused { theme::ACTIVE_BORDER } else { theme::INACTIVE_BORDER }, 1.0);

        back.push(Instance::frame(r.x, r.y, r.w, r.h, config::FRAME_RADIUS * s, bw, frame));

        let inset = bw + pad.max((cw * 0.75).round());
        let x = r.x + inset;
        let title_y = (r.y + bw + pad * 0.5).round();
        let (tc, ts) = if focused { (theme::ACTIVE_BORDER, FontStyle::Bold) } else { (theme::dim(theme::FOREGROUND), FontStyle::Bold) };
        self.draw_text(gpu, front, x, title_y, title, tc, ts, title.chars().count());
        // A hairline under the title, then the rows.
        back.push(Instance::rect(x, title_y + ch + (ch * 0.2).round(), r.w - 2.0 * inset, 1.0, rgba(theme::INACTIVE_BORDER, 0.6)));
        let y0 = title_y + ch + (ch * 0.45).round();
        let cols = ((r.w - 2.0 * inset) / cw).floor().max(4.0) as usize;
        let fit = (((r.y + r.h - bw - pad * 0.5 - y0) / ch).floor().max(1.0)) as usize;
        let first = if focused { cursor.saturating_sub(fit - 1) } else { 0 };
        for (n, (hit, text, right, right_color, current)) in rows.into_iter().enumerate().skip(first).take(fit) {
            let y = (y0 + (n - first) as f32 * ch).round();
            let selected = focused && n == cursor;
            let (fg, style) = if selected {
                back.push(Instance::rect(r.x + bw + 2.0, y, r.w - 2.0 * bw - 4.0, ch, rgba(theme::ACTIVE_TAB_BG, 1.0)));
                (theme::ACTIVE_TAB_FG, FontStyle::Bold)
            } else if current {
                (theme::ACTIVE_TAB_BG, FontStyle::Bold)
            } else {
                (theme::FOREGROUND, FontStyle::Regular)
            };
            let right_cols = right.chars().count();
            let room = if right_cols > 0 { cols.saturating_sub(right_cols + 1) } else { cols };
            self.draw_text(gpu, front, x, y, &text, fg, style, room);
            if right_cols > 0 {
                let rc = if selected { theme::ACTIVE_TAB_FG } else { right_color };
                self.draw_text(gpu, front, x + (cols - right_cols) as f32 * cw, y, &right, rc, FontStyle::Regular, right_cols);
            }
            self.sidebar_hits.push((Rect::new(r.x, y, r.w, ch), hit));
        }
    }

    /// Agent mode's left column, two lazygit-style panels: [1] the window's workspaces with the
    /// active one's tabs under it, and [2] the active workspace's sessions with their state.
    fn draw_sidebar(&mut self, gpu: &Gpu, back: &mut Vec<Instance>, front: &mut Vec<Instance>) {
        self.sidebar_hits.clear();
        if !self.agent_mode {
            return;
        }
        let [top, bottom] = self.sidebar_boxes();
        let dim = theme::dim(theme::FOREGROUND);
        let waiting_in = |panes: &[PaneId]| panes.iter().any(|id| self.panes.get(id).is_some_and(|p| p.agent.state == AgentState::Waiting));

        let mut rows = Vec::new();
        for hit in self.workspace_rows() {
            match hit {
                SidebarHit::Workspace(i) => {
                    let ws = &self.workspaces[i];
                    let waiting = ws.tabs.iter().any(|t| waiting_in(&t.panes));
                    let text = format!("{} {}{}", i + 1, ws.name, ws.branch.as_ref().map_or(String::new(), |b| format!(" ({b})")));
                    let (right, color) = if waiting { ("●".to_string(), config::AGENT_WAITING) } else { (String::new(), dim) };
                    rows.push((hit, text, right, color, i == self.active_ws));
                }
                SidebarHit::Tab(t) => {
                    let Some(ws) = self.ws() else { continue };
                    let tab = &ws.tabs[t];
                    let title = tab.active_pane().and_then(|id| self.panes.get(&id)).map_or("purr", |p| p.title.as_str());
                    let branch = if t + 1 == ws.tabs.len() { "└" } else { "├" };
                    let (right, color) =
                        if waiting_in(&tab.panes) { ("●".to_string(), config::AGENT_WAITING) } else { (String::new(), dim) };
                    rows.push((hit, format!(" {branch} {}: {title}", t + 1), right, color, t == ws.active_tab));
                }
                SidebarHit::Pane(_) => {}
            }
        }
        self.draw_panel(gpu, back, front, top, "[1] Workspaces", Panel::Workspaces, self.cursor[0], rows);

        let active_pane = self.active_pane_id();
        let mut rows = Vec::new();
        if let Some(ws) = self.ws() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for id in &tab.panes {
                    let Some(p) = self.panes.get(id) else { continue };
                    let label = p.agent.kind.map_or_else(|| p.title.clone(), |k| k.label.to_string());
                    let (word, color) = match p.agent.state {
                        AgentState::Shell => ("shell", dim),
                        AgentState::Working => ("working", config::AGENT_WORKING),
                        AgentState::Waiting => ("waiting", config::AGENT_WAITING),
                        AgentState::Done => ("done", config::AGENT_DONE),
                    };
                    rows.push((SidebarHit::Pane(*id), format!("{} {label}", t + 1), word.to_string(), color, Some(*id) == active_pane));
                }
            }
        }
        self.draw_panel(gpu, back, front, bottom, "[2] Sessions", Panel::Sessions, self.cursor[1], rows);
    }

    /// The command palette, on top of everything: a query line and the best matches under it.
    /// Panes show a waiting dot and their folder; commands show their shortcut on the right.
    fn draw_palette(&mut self, gpu: &Gpu, out: &mut Vec<Instance>) {
        let picks = self.palette_picks();
        let Some(st) = &self.palette else { return };
        let (query, selected, mode) = (st.p.query.clone(), st.p.selected, st.p.mode());
        // (marker, label, detail, keys)
        let rows: Vec<(&str, String, String, String)> = picks
            .into_iter()
            .map(|pick| match pick {
                Pick::Pane(i) => {
                    let e = &st.entries[i];
                    (if e.waiting { "●" } else { " " }, e.label.clone(), e.detail.clone(), String::new())
                }
                Pick::Command(i) => {
                    let c = if mode == Mode::Shortcuts { &st.shortcuts[i] } else { &st.commands[i] };
                    ("›", c.label.clone(), String::new(), c.keys.clone())
                }
            })
            .collect();
        let size = self.window.inner_size();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let cols = config::PALETTE_WIDTH_COLS.min(((size.width as f32 / cw) as usize).saturating_sub(2)).max(8);
        let inner = cols - 2;
        let (w, h) = (cols as f32 * cw, (config::PALETTE_ROWS as f32 + 2.5) * ch);
        let x = ((size.width as f32 - w) / 2.0).round();
        let y = (size.height as f32 * 0.15).round();
        out.push(Instance::rect(x, y, w, h, rgba(config::PALETTE_BG, 1.0)));
        push_frame(out, Rect::new(x, y, w, h), 1.0, rgba(config::PALETTE_BORDER, 1.0));

        let ty = y + ch * 0.5;
        let shown = clip(&query, inner.saturating_sub(1));
        let used = shown.chars().count();
        out.push(Instance::rect(x + cw + used as f32 * cw, ty, 2.0, ch, rgba(theme::CURSOR, 1.0)));
        out.push(Instance::rect(x + cw * 0.5, ty + ch * 1.25, w - cw, 1.0, rgba(config::PALETTE_BORDER, 0.8)));
        let first = selected.saturating_sub(config::PALETTE_ROWS - 1);
        let visible: Vec<_> = rows.into_iter().enumerate().skip(first).take(config::PALETTE_ROWS).collect();
        // Rectangles first, then text, so highlights never cover glyphs.
        for (n, (i, _)) in visible.iter().enumerate() {
            if *i == selected {
                out.push(Instance::rect(x + 1.0, y + ch * (2.0 + n as f32), w - 2.0, ch, rgba(config::PALETTE_SELECTED_BG, 1.0)));
            }
        }
        let dim = theme::dim(theme::FOREGROUND);
        if query.is_empty() {
            let hint = "Search sessions and commands    > commands    ? shortcuts";
            self.draw_text(gpu, out, x + cw * 1.5, ty, hint, dim, FontStyle::Regular, inner.saturating_sub(1));
        } else {
            self.draw_text(gpu, out, x + cw, ty, &shown, theme::FOREGROUND, FontStyle::Regular, inner);
        }
        for (n, (i, (marker, label, detail, keys))) in visible.into_iter().enumerate() {
            let ry = y + ch * (2.0 + n as f32);
            let sel = i == selected;
            let (fg, faint) = if sel { (config::PALETTE_SELECTED_FG, config::PALETTE_SELECTED_FG) } else { (theme::FOREGROUND, dim) };
            let marker_color = if marker == "●" { config::AGENT_WAITING } else { faint };
            self.draw_text(gpu, out, x + cw, ry, marker, marker_color, FontStyle::Bold, 1);
            let key_cols = keys.chars().count();
            let room = inner.saturating_sub(2 + if key_cols > 0 { key_cols + 2 } else { 0 });
            let used = self.draw_text(gpu, out, x + cw * 3.0, ry, &label, fg, if sel { FontStyle::Bold } else { FontStyle::Regular }, room);
            if key_cols > 0 {
                self.draw_text(gpu, out, x + cw * (1.0 + (inner - key_cols) as f32), ry, &keys, faint, FontStyle::Regular, key_cols);
            }
            let room = room.saturating_sub(used + 2);
            if !detail.is_empty() && room > 3 {
                self.draw_text(gpu, out, x + cw * (3.0 + (used + 2) as f32), ry, &detail, faint, FontStyle::Regular, room);
            }
        }
    }

    /// Detection and alerts, once per timer wake-up. Only called in agent mode.
    pub fn tick(&mut self, now: Instant, alerts: &mut Vec<Alert>) {
        if !self.agent_mode {
            return;
        }
        let mut changed = false;
        let active = self.active_pane_id();
        let seen_window = self.focused && crate::macos::app_is_active();
        let ids: Vec<PaneId> = self.panes.keys().copied().collect();
        if self.proc_cache.len() > 64 {
            self.proc_cache.clear();
        }
        for id in ids {
            let Some(pane) = self.panes.get_mut(&id) else { continue };
            if let Some((pid, is_shell)) = pane.foreground() {
                let fg = if is_shell {
                    Foreground::Shell
                } else {
                    let info = self.proc_cache.entry(pid).or_insert_with(|| pane::process_info(pid));
                    match info.as_ref().and_then(|(name, argv)| agents::identify(name, argv)) {
                        Some(kind) => Foreground::Agent(kind),
                        None => Foreground::Program,
                    }
                };
                changed |= pane.agent.on(Signal::Foreground(fg), now);
            }
            changed |= pane.agent.on(Signal::Tick, now);
            if pane.prefill.is_some() && pane.saw_output && now.duration_since(pane.agent.last_output) >= Duration::from_millis(300) {
                if let Some(text) = pane.prefill.take() {
                    pane.write(text.into_bytes());
                }
            }
            if let Some(state) = pane.agent.take_alert(now) {
                if !(Some(id) == active && seen_window) {
                    let agent = pane.agent.kind.map_or("purr", |k| k.label);
                    let workspace = self.workspaces.iter().find(|ws| ws.tabs.iter().any(|t| t.panes.contains(&id)));
                    let source = match workspace {
                        Some(ws) if self.workspaces.len() > 1 => format!("{agent} · {}", ws.name),
                        _ => agent.to_string(),
                    };
                    alerts.push(Alert { pane: id, state, source, title: pane.title.clone() });
                }
            }
        }
        if now.duration_since(self.last_branch) >= Duration::from_secs(5) {
            self.last_branch = now;
            for wi in 0..self.workspaces.len() {
                let ws = &self.workspaces[wi];
                let dir = ws
                    .tabs
                    .get(ws.active_tab)
                    .and_then(Tab::active_pane)
                    .and_then(|id| self.panes.get(&id))
                    .and_then(Pane::cwd)
                    .unwrap_or_else(|| ws.root.clone());
                let branch = agents::git_branch(&dir);
                if branch != ws.branch {
                    self.workspaces[wi].branch = branch;
                    changed = true;
                }
            }
        }
        if changed {
            self.window.request_redraw();
        }
    }

    pub fn bell(&mut self, id: PaneId) {
        let unseen = Some(id) != self.active_pane_id() || !self.focused;
        if let Some(pane) = self.panes.get_mut(&id) {
            if unseen {
                pane.bell = true;
            }
            pane.agent.on(Signal::Bell, Instant::now());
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

fn mouse_report(
    btn: input::MouseButton,
    pressed: bool,
    col: usize,
    line: usize,
    mods: ModifiersState,
    held: Option<input::MouseButton>,
    mode: TermMode,
) -> Vec<u8> {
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
    crate::macos::ask(&message, &detail, "Paste")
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
