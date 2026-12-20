//! Mouse input: focus, selection, links, scrolling and reports to mouse-aware programs.

use std::time::{Duration, Instant};

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::window::CursorIcon;

use crate::bindings::Panel;
use crate::config::{self};
use crate::input::{self, MouseReport};
use crate::links;
use crate::pane::{Pane, PaneId};

use super::{AppRequest, OsWindow, PaneGeometry};

impl OsWindow {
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

    /// Types a dropped file's path into the pane you are typing in, followed by a space so several drops read
    /// as separate words. It goes as a paste, so a program that asked for bracketed paste sees one.
    pub fn file_dropped(&mut self, path: &std::path::Path) {
        if self.palette.is_some() || self.paste_confirm.is_some() || self.in_git_tab() {
            return;
        }
        let Some(pane) = self.active_pane() else { return };
        let path = crate::drops::path_to_type(path, &crate::drops::keep_dir());
        let text = format!("{} ", input::quote_path(&path.to_string_lossy()));
        let mode = {
            let mut term = pane.term.lock();
            term.scroll_display(alacritty_terminal::grid::Scroll::Bottom);
            *term.mode()
        };
        pane.write(input::paste_bytes(&text, mode));
        self.window.focus_window();
        self.note_input();
    }

    pub fn cursor_moved(&mut self, pos: PhysicalPosition<f64>) {
        self.mouse.pos = pos;
        self.drag_or_report();
        self.update_link_hover();
    }

    /// Passes a move on to a mouse-aware program, or extends the selection.
    fn drag_or_report(&mut self) {
        let Some(id) = self.active_pane_id() else { return };
        let Some(g) = self.geometry.get(&id).copied() else { return };
        let Some(pane) = self.panes.get(&id) else { return };
        let (point, side, col, line) = self.cell_at(pane, &g);
        let mut term = pane.term.lock();
        let mode = *term.mode();
        if let Some(held) = self.mouse.reporting {
            if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                drop(term);
                let report = MouseReport { button: input::MouseButton::Moved, pressed: true, col, line, held: Some(held) };
                pane.write(report.encode(self.modifiers, mode));
            }
            return;
        }
        if self.mouse.selecting
            && let Some(sel) = term.selection.as_mut()
        {
            sel.update(point, side);
            self.window.request_redraw();
        }
    }

    /// A left click on what purr draws around the panes: the sidebar, the tab bar or the git view.
    /// Returns whether it was one.
    fn chrome_click(&mut self, x: f32, y: f32) -> bool {
        if self.notice_click(x, y) {
            return true;
        }
        if self.sidebar_click(x, y) {
            return true;
        }
        if let Some((_, tab)) = self.tab_hits.iter().find(|(r, _)| r.contains(x, y)) {
            let tab = *tab;
            self.focus_tab(tab);
            return true;
        }
        if self.in_git_tab() {
            self.git_click();
            return true;
        }
        false
    }

    pub fn mouse_input(&mut self, state: ElementState, button: MouseButton) -> Option<AppRequest> {
        let (x, y) = (self.mouse.pos.x as f32, self.mouse.pos.y as f32);
        if self.paste_confirm.is_some() && state == ElementState::Pressed {
            return None;
        }
        let left_press = state == ElementState::Pressed && button == MouseButton::Left;
        if left_press && self.watermark_hit(x, y) {
            return Some(AppRequest::Update);
        }
        if left_press && let Some(pane) = self.review_click(x, y) {
            return Some(AppRequest::Review(pane));
        }
        if left_press && self.chrome_click(x, y) {
            return None;
        }
        self.pane_mouse_input(state, button, (x, y));
        None
    }

    fn pane_mouse_input(&mut self, state: ElementState, button: MouseButton, (x, y): (f32, f32)) {
        let Some((id, g)) = self.pane_at(x, y) else { return };
        if state == ElementState::Pressed {
            self.focus_panel(Panel::Terminal);
        }
        if state == ElementState::Pressed
            && Some(id) != self.active_pane_id()
            && let Some(i) = self.tab().and_then(|t| t.panes.iter().position(|p| *p == id))
        {
            self.focus_pane(i);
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

        // cmd+click (ctrl+click on Linux) opens a link before anything else sees the click, even a program that tracks the mouse,
        // which doesn't get the release either.
        if btn == input::MouseButton::Left {
            if !pressed && std::mem::take(&mut self.mouse.opened_link) {
                return;
            }
            if pressed
                && crate::bindings::link_modifier_held(self.modifiers)
                && let Some(target) = link_target(pane, point)
            {
                crate::platform::open_link(&target);
                self.mouse.opened_link = true;
                return;
            }
        }

        // Programs that track the mouse get the clicks; shift forces selection.
        if mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift_key() {
            pane.write(MouseReport { button: btn, pressed, col, line, held: None }.encode(self.modifiers, mode));
            self.mouse.reporting = pressed.then_some(btn);
            return;
        }
        self.mouse.reporting = None;
        match (btn, pressed) {
            (input::MouseButton::Left, true) => self.select_press(id, point, side),
            (input::MouseButton::Left, false) => self.select_release(id),
            _ => {}
        }
    }

    /// A left release ends the selection, and drops it if it is empty.
    fn select_release(&mut self, id: PaneId) {
        self.mouse.selecting = false;
        let Some(pane) = self.panes.get(&id) else { return };
        let mut term = pane.term.lock();
        if term.selection.as_ref().is_some_and(alacritty_terminal::selection::Selection::is_empty) {
            term.selection = None;
        }
        self.window.request_redraw();
    }

    /// A left press starts a selection: a word on a double click, a line on a triple.
    fn select_press(&mut self, id: PaneId, point: Point, side: Side) {
        let Some(pane) = self.panes.get(&id) else { return };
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

    /// The link under the mouse, if the mouse is free: underlined, and followed by cmd+click.
    fn hovered_link(&self) -> Option<(PaneId, links::Span)> {
        if self.in_git_tab() || self.mouse.selecting || self.mouse.reporting.is_some() {
            return None;
        }
        let (id, g) = self.pane_at(self.mouse.pos.x as f32, self.mouse.pos.y as f32)?;
        let pane = self.panes.get(&id)?;
        let (point, ..) = self.cell_at(pane, &g);
        let link = links::link_at(&pane.term.lock(), point)?;
        links::parse(&link.uri)?;
        Some((id, link.span))
    }

    /// The hovered link's span, if it is in pane `id`.
    pub(super) fn hovered_span(&self, id: PaneId) -> Option<links::Span> {
        let (pane, span) = self.mouse.link.as_ref()?;
        (*pane == id).then(|| span.clone())
    }

    /// Underlines the link under the mouse, and shows a pointing hand over it while cmd (ctrl on Linux) is held.
    pub(super) fn update_link_hover(&mut self) {
        let link = self.hovered_link();
        let pointer = link.is_some() && crate::bindings::link_modifier_held(self.modifiers);
        if pointer != self.mouse.pointer {
            self.window.set_cursor(if pointer { CursorIcon::Pointer } else { CursorIcon::Text });
            self.mouse.pointer = pointer;
        }
        if link != self.mouse.link {
            self.mouse.link = link;
            self.window.request_redraw();
        }
    }

    /// A wheel or trackpad step as whole lines, positive up; trackpad pixels add up until they make a line.
    fn wheel_lines(&mut self, delta: MouseScrollDelta) -> i32 {
        (match delta {
            MouseScrollDelta::LineDelta(_, dy) => dy as f64 * 3.0,
            MouseScrollDelta::PixelDelta(p) => {
                self.mouse.scroll_acc += p.y / self.glyphs.metrics.cell_h as f64;
                let whole = self.mouse.scroll_acc.trunc();
                self.mouse.scroll_acc -= whole;
                whole
            }
        }) as i32
    }

    pub fn wheel(&mut self, delta: MouseScrollDelta) {
        if self.in_git_tab() {
            let lines = self.wheel_lines(delta);
            self.git_wheel(lines);
            return;
        }
        let (x, y) = (self.mouse.pos.x as f32, self.mouse.pos.y as f32);
        let Some((id, g)) = self.pane_at(x, y) else { return };
        let lines = self.wheel_lines(delta);
        let Some(pane) = self.panes.get(&id) else { return };
        if lines == 0 {
            return;
        }
        let (_, _, col, line) = self.cell_at(pane, &g);
        let mut term = pane.term.lock();
        let mode = *term.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift_key() {
            drop(term);
            let btn = if lines > 0 { input::MouseButton::WheelUp } else { input::MouseButton::WheelDown };
            let report = MouseReport { button: btn, pressed: true, col, line, held: None }.encode(self.modifiers, mode);
            for _ in 0..lines.unsigned_abs() {
                pane.write(report.clone());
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
}

/// Where cmd+click at `point` would go: an allowed link, or a local file that exists.
fn link_target(pane: &Pane, point: Point) -> Option<links::Target> {
    let link = links::link_at(&pane.term.lock(), point)?;
    links::parse(&link.uri).and_then(links::resolve)
}
