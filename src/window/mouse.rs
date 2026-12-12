//! Mouse input: focus, selection, links, scrolling and reports to mouse-aware programs.

use std::time::{Duration, Instant};

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};

use crate::bindings::Panel;
use crate::config::{self};
use crate::input::{self, MouseReport};
use crate::pane::{Pane, PaneId};

use super::{OsWindow, PaneGeometry};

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

    pub fn mouse_input(&mut self, state: ElementState, button: MouseButton) {
        let (x, y) = (self.mouse.pos.x as f32, self.mouse.pos.y as f32);
        if state == ElementState::Pressed && button == MouseButton::Left && self.chrome_click(x, y) {
            return;
        }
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

        // Programs that track the mouse get the clicks; shift forces selection.
        if mode.intersects(TermMode::MOUSE_MODE) && !self.modifiers.shift_key() {
            pane.write(MouseReport { button: btn, pressed, col, line, held: None }.encode(self.modifiers, mode));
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
            if term.selection.as_ref().is_some_and(alacritty_terminal::selection::Selection::is_empty) {
                term.selection = None;
            }
            self.window.request_redraw();
            return;
        }

        if self.modifiers.super_key()
            && let Some(url) = self.url_at(pane, line, col)
        {
            crate::macos::open_url(&url);
            return;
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
