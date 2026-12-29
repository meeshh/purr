//! One OS window: its tabs, each tab's panes in a layout, input and drawing.

mod actions;
mod alerts;
mod attributes;
mod broadcast;
mod cells;
mod chrome;
mod clipboard;
mod draw;
mod git_tab;
mod images;
mod keyboard;
mod mouse;
mod notice;
mod palette_view;
mod pane_cache;
mod pane_info;
mod panes;
mod paste_confirm;
mod prompts;
mod quick;
mod runs;
mod saved_tabs;
mod search_view;
mod session_moves;
mod session_view;
mod sidebar;
mod spawner;
mod watermark;
mod workspaces;
mod worktrees;
mod zoom;

use quick::Role;
use sidebar::SidebarHit;
pub use {
    attributes::{create, quick_attributes, window_attributes},
    clipboard::Clipboard,
    pane_info::PaneInfo,
    spawner::Spawner,
    workspaces::WorkspaceSpec,
};

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::index::Point;
use winit::dpi::PhysicalPosition;
use winit::keyboard::{KeyCode, ModifiersState};
use winit::window::{CursorIcon, Window, WindowId};

use crate::agents::AgentState;
use crate::bindings::Panel;
use crate::config::{self, theme::Rgb};
use crate::glyphs::GlyphCache;
use crate::gpu::{Canvas, Gpu};
use crate::input;
use crate::layout::{Layout, Rect};
use crate::palette::{Command, Entry, Palette, PaletteAction};
use crate::pane::{Pane, PaneId};

/// Things only the application can do.
pub enum AppRequest {
    NewOsWindow(Option<PathBuf>),
    CloseOsWindow,
    Quit,
    OpenPalette,
    Jump(PaneId),
    /// A session's status was clicked: review what it changed.
    Review(PaneId),
    Palette(PaletteAction),
    ToggleAgentMode,
    /// The update line in the sidebar was clicked.
    Update,
    /// The state needs saving.
    Changed,
}

pub struct Tab {
    /// Names the tab while it lives, so a hidden pane can find its way back.
    id: u64,
    panes: Vec<PaneId>,
    active: usize,
    layout: Layout,
    /// The layout to go back to while zoomed (shown as Stack).
    zoomed_from: Option<Layout>,
    /// Keys typed go to every shell pane in the tab while set.
    broadcast: Option<broadcast::Broadcast>,
    /// The git view, for the tab cmd+g opens; such a tab has no panes.
    git: Option<Box<crate::gitview::GitView>>,
}

/// A named group of tabs; one is shown at a time. Without agent mode there is a single hidden one.
pub struct Workspace {
    pub id: u64,
    pub name: String,
    /// The user gave `name`; otherwise it follows the project of the active pane's folder.
    named: bool,
    pub root: PathBuf,
    tabs: Vec<Tab>,
    /// Sessions hidden from view; they live on in `OsWindow::panes` but are in no tab.
    hidden: Vec<session_moves::HiddenPane>,
    active_tab: usize,
    branch: Option<String>,
    /// The pane you were in when cmd+g took you to the git view, so cmd+g can bring you back.
    return_to: Option<PaneId>,
    /// The git worktree this workspace owns, removed with it.
    worktree: Option<crate::git::worktree::Worktree>,
    /// Whether that worktree's branch has been merged (checked every few minutes).
    merged: bool,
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
    /// The link under the mouse, underlined.
    link: Option<(PaneId, crate::links::Span)>,
    /// Whether the cursor is a pointing hand, over a link with cmd held.
    pointer: bool,
    /// Whether the left button went down on a link and opened it, so its release goes nowhere.
    opened_link: bool,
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
    /// Whether runs of punctuation are shaped as ligatures; set when the window is created.
    pub ligatures: crate::state::On,
    font_size: f32,
    panes: HashMap<PaneId, Pane>,
    workspaces: Vec<Workspace>,
    active_ws: usize,
    /// Which saved window this is, so a relaunch can put workspaces back.
    pub slot: u32,
    agent_mode: bool,
    /// The quick terminal: one tab, no agent mode.
    role: Role,
    palette: Option<PaletteState>,
    paste_confirm: Option<paste_confirm::PasteConfirm>,
    /// The scrollback search, open on one pane.
    search: Option<search_view::PaneSearch>,
    /// The "updated to vX" notice in the corner, until clicked, dismissed or expired.
    notice: Option<notice::Notice>,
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
    /// Physical keys whose press went to the terminal, so only their release does too.
    sent_keys: HashSet<KeyCode>,
    focused: bool,
    /// Whether secure keyboard entry is on, for the 🔒 in the corner.
    secure_lock: crate::state::On,
    proc_cache: HashMap<libc::pid_t, Option<(String, Vec<String>)>>,
    last_branch: Instant,
    last_clock: Instant,
    /// Where the git tab drew its cells last frame, for mouse hits.
    git_text: Option<Rect>,
    watermark: watermark::WatermarkUi,
    /// Each pane's instances from the last frame it was drawn in.
    caches: pane_cache::PaneCaches,
    /// Frame timings, with `PURR_STATS` set.
    stats: Option<crate::stats::Stats>,
}

fn clip(s: &str, cols: usize) -> String {
    if s.chars().count() <= cols { s.to_string() } else { s.chars().take(cols.saturating_sub(1)).collect::<String>() + "…" }
}

fn rgba(c: Rgb, a: f32) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a]
}

impl OsWindow {
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether `pane` has the keyboard: the active pane of the focused window.
    pub fn has_keyboard(&self, pane: PaneId) -> bool {
        self.focused && self.active_pane_id() == Some(pane)
    }

    /// An empty window; `with_shell` or `with_saved` fills it.
    pub fn new(window: Arc<Window>, gpu: &Gpu, surface: wgpu::Surface<'static>) -> OsWindow {
        crate::platform::set_blur(&window, config::BACKGROUND_BLUR);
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
            ligatures: crate::state::On(false),
            font_size,
            panes: HashMap::new(),
            workspaces: Vec::new(),
            active_ws: 0,
            slot: 0,
            agent_mode: false,
            role: Role::Normal,
            palette: None,
            paste_confirm: None,
            search: None,
            notice: None,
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
            sent_keys: HashSet::new(),
            focused: true,
            secure_lock: crate::state::On(false),
            proc_cache: HashMap::new(),
            last_branch: Instant::now(),
            last_clock: Instant::now(),
            git_text: None,
            watermark: watermark::WatermarkUi::default(),
            caches: pane_cache::PaneCaches::default(),
            stats: crate::stats::Stats::from_env(),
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
        if self.tab_count() > 1 || self.tab().is_some_and(Tab::is_broadcasting) { self.glyphs.metrics.cell_h } else { 0.0 }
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
}
