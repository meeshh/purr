//! One OS window: its tabs, each tab's panes in a layout, input and drawing.

mod actions;
mod draw;
mod keyboard;
mod mouse;
mod palette_view;
mod sidebar;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::TermMode;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::{CursorIcon, Window, WindowId};

use crate::agents::{self, AgentState};
use crate::bindings::Panel;
use crate::config::{self, theme::Rgb};
use crate::glyphs::GlyphCache;
use crate::gpu::{Canvas, Gpu};
use crate::input;
use crate::layout::{Layout, Rect};
use crate::palette::{Command, Entry, Palette, PaletteAction};
use crate::pane::{Pane, PaneId, UserEvent};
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
        if let Some(id) = self.active_pane_id()
            && let Some(p) = self.panes.get_mut(&id)
        {
            p.bell = false;
        }
        self.send_focus(true);
        self.update_title();
    }

    /// Focus in/out reports (DECSET 1004) for programs like vim.
    fn send_focus(&self, focused: bool) {
        if let Some(pane) = self.active_pane()
            && pane.term.lock().mode().contains(TermMode::FOCUS_IN_OUT)
        {
            pane.write(if focused { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] });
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
