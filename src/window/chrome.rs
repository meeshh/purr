//! The window's chrome: the powerline tab bar at the bottom and agent mode's two sidebar panels.

use std::time::Instant;

use crate::agents::{self, AgentState};
use crate::bindings::Panel;
use crate::config::{self, theme, theme::Rgb};
use crate::glyphs::FontStyle;
use crate::gpu::{Instance, TRIANGLE_LOWER_RIGHT, TRIANGLE_UPPER_LEFT};
use crate::layout::Rect;
use crate::pane::{Pane, PaneId};

use super::draw::{Painter, RowSpot, Text};
use super::sidebar::SidebarHit;
use super::{OsWindow, rgba};

/// One row of a sidebar panel: its text, a short note on the right in its own colour, and whether it is the
/// workspace, tab or session you are in.
struct PanelRow {
    hit: SidebarHit,
    text: String,
    note: String,
    note_color: Rgb,
    current: bool,
    /// The workspace whose colour marks the row.
    workspace: Option<usize>,
    /// The connector drawn left of a tab row, `None` for other rows.
    branch: Option<Branch>,
}

/// A tab row's connector in the workspace tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Branch {
    /// More tabs follow: the stem runs through the row.
    Mid,
    /// The last tab: the stem stops at the arm.
    Last,
}

/// The connector of tab `t` among `len` tabs.
fn tab_branch(t: usize, len: usize) -> Branch {
    if t + 1 == len { Branch::Last } else { Branch::Mid }
}

/// A tab row's text: the number at column 2, under the workspace number's text; the connector is drawn, not typed.
fn tab_text(n: usize, title: &str) -> String {
    format!("  {n}: {title}")
}

/// A merged worktree's workspace says so, unless an agent in it waits for you.
fn merged_note(merged: bool, note: (&'static str, Rgb)) -> (&'static str, Rgb) {
    if merged && note.1 != config::AGENT_WAITING { ("merged", config::AGENT_DONE) } else { note }
}

impl OsWindow {
    /// kitty's `tab_bar_style powerline` with `tab_powerline_style slanted`, at the bottom.
    pub(super) fn draw_tab_bar(&mut self, p: &mut Painter) {
        self.tab_hits.clear();
        let h = self.tab_bar_height();
        self.draw_secure_lock(p);
        if h == 0.0 {
            return;
        }
        let size = self.window.inner_size();
        let cw = self.glyphs.metrics.cell_w;
        let y = size.height as f32 - h;
        let left = self.sidebar_width();
        p.back.push(Instance::rect(Rect::new(left, y, size.width as f32 - left, h), rgba(theme::TAB_BAR_BG, config::BACKGROUND_OPACITY)));

        let mut x = left;
        for (i, label) in self.tab_labels().into_iter().enumerate() {
            let is_active = self.ws().is_some_and(|ws| ws.active_tab == i);
            let (fg, bg, style) = if is_active {
                (theme::ACTIVE_TAB_FG, theme::active_tab_bg(self.active_ws), FontStyle::Bold)
            } else {
                (theme::INACTIVE_TAB_FG, theme::INACTIVE_TAB_BG, FontStyle::Regular)
            };
            let cols = label.chars().count();
            let text_w = (cols as f32 + 2.0) * cw;
            let start = x;
            // Slanted left edge, body, slanted right edge.
            p.back.push(Instance::shape(TRIANGLE_LOWER_RIGHT, Rect::new(x, y, cw, h), rgba(bg, 1.0)));
            x += cw;
            p.back.push(Instance::rect(Rect::new(x, y, text_w, h), rgba(bg, 1.0)));
            self.draw_text(p, &Text { at: [x + cw, y], text: &label, color: fg, style, max_cols: cols });
            x += text_w;
            p.back.push(Instance::shape(TRIANGLE_UPPER_LEFT, Rect::new(x, y, cw, h), rgba(bg, 1.0)));
            x += cw;
            self.tab_hits.push((Rect::new(start, y, x - start, h), i));
            // Tabs overlap at their slants, like kitty's.
            x -= cw * 0.5;
        }
    }

    /// Whether the focused window's active pane asks for a password.
    pub fn wants_secure_input(&self) -> bool {
        self.focused && self.active_pane().is_some_and(Pane::at_password_prompt)
    }

    pub fn set_secure_lock(&mut self, on: bool) {
        if self.secure_lock.0 != on {
            self.secure_lock.0 = on;
            self.window.request_redraw();
        }
    }

    /// A 🔒 at the right end of the tab bar, or over the last row when the bar is hidden.
    fn draw_secure_lock(&mut self, p: &mut Painter) {
        if !self.secure_lock.0 {
            return;
        }
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let size = self.window.inner_size();
        let bar = self.tab_bar_height();
        let at = [size.width as f32 - cw * 3.0, size.height as f32 - if bar > 0.0 { bar } else { ch }];
        if bar == 0.0 {
            p.back.push(Instance::rect(Rect::new(at[0], at[1], cw * 2.0, ch), rgba(theme::TAB_BAR_BG, config::BACKGROUND_OPACITY)));
        }
        self.draw_text(p, &Text { at, text: "🔒", color: theme::ACTIVE_TAB_FG, style: FontStyle::Regular, max_cols: 2 });
    }

    /// What a tab is called: "git" for the git view, else its active pane's title.
    pub(super) fn tab_title<'t>(&'t self, tab: &'t super::Tab) -> &'t str {
        if tab.git.is_some() {
            return "git";
        }
        tab.active_pane().and_then(|id| self.panes.get(&id)).map_or("purr", |p| p.title.as_str())
    }

    /// "1: title" for each tab of the active workspace, with a bell on background tabs that rang and a magnifier on a zoomed tab and `[broadcast]` on one that broadcasts input.
    fn tab_labels(&self) -> Vec<String> {
        let Some(ws) = self.ws() else { return Vec::new() };
        let rang = |panes: &[PaneId]| panes.iter().any(|id| self.panes.get(id).is_some_and(|p| p.bell));
        let labels = ws.tabs.iter().enumerate().map(|(i, tab)| {
            let title = self.tab_title(tab);
            let bell = if i != ws.active_tab && rang(&tab.panes) { "🔔 " } else { "" };
            let zoom = if tab.is_zoomed() { "🔍 " } else { "" };
            let cast = if tab.is_broadcasting() { "[broadcast] " } else { "" };
            let label = format!("{bell}{zoom}{cast}{}: {title}", i + 1);
            if label.chars().count() > config::TAB_TITLE_MAX_CHARS {
                label.chars().take(config::TAB_TITLE_MAX_CHARS - 1).collect::<String>() + "…"
            } else {
                label
            }
        });
        labels.collect()
    }

    /// Agent mode's two sidebar panels, framed like panes (accent-coloured only when focused): workspaces on top, sessions below.
    pub(super) fn sidebar_boxes(&self) -> [Rect; 2] {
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

    /// Agent mode's left column, two lazygit-style panels: [1] the window's workspaces with the
    /// active one's tabs under it, and [2] the sessions: the active workspace's panes and every workspace's running agents.
    pub(super) fn draw_sidebar(&mut self, p: &mut Painter) {
        self.sidebar_hits.clear();
        if !self.agent_mode {
            return;
        }
        let rows = self.workspace_panel_rows();
        self.draw_panel(p, Panel::Workspaces, rows);
        let rows = self.session_panel_rows();
        self.draw_panel(p, Panel::Sessions, rows);
    }

    fn workspace_panel_rows(&self) -> Vec<PanelRow> {
        let any = |panes: &[PaneId], f: fn(&crate::agents::Tracker) -> bool| {
            panes.iter().any(|id| self.panes.get(id).is_some_and(|p| f(&p.agent)))
        };
        // Yellow when an agent waits for you, green when one finished and you haven't looked yet.
        let note = |panes: &[&[PaneId]]| {
            if panes.iter().any(|p| any(p, |a| a.state == AgentState::Waiting)) {
                ("●", config::AGENT_WAITING)
            } else if panes.iter().any(|p| any(p, |a| a.unseen)) {
                ("●", config::AGENT_DONE)
            } else {
                ("", theme::FOREGROUND)
            }
        };
        let row = |hit: SidebarHit| -> Option<PanelRow> {
            let (text, (note, note_color), current, workspace, branch) = match hit {
                SidebarHit::Workspace(i) => {
                    let ws = &self.workspaces[i];
                    let branch = ws.branch.as_ref().map_or(String::new(), |b| format!(" ({b})"));
                    let panes: Vec<&[PaneId]> = ws.tabs.iter().map(|t| t.panes.as_slice()).collect();
                    (format!("{} {}{branch}", i + 1, ws.name), merged_note(ws.merged, note(&panes)), i == self.active_ws, i, None)
                }
                SidebarHit::Tab(t) => {
                    let ws = self.ws()?;
                    let tab = &ws.tabs[t];
                    let title = self.tab_title(tab);
                    let branch = Some(tab_branch(t, ws.tabs.len()));
                    (tab_text(t + 1, title), note(&[&tab.panes]), t == ws.active_tab, self.active_ws, branch)
                }
                SidebarHit::Pane(_) | SidebarHit::Review(_) => return None,
            };
            Some(PanelRow { hit, text, note: note.to_string(), note_color, current, workspace: Some(workspace), branch })
        };
        self.workspace_rows().into_iter().filter_map(row).collect()
    }

    fn session_panel_rows(&self) -> Vec<PanelRow> {
        let active = self.active_pane_id();
        let panes = self.session_panes();
        let now = Instant::now();
        // Once other workspaces' agents are listed, say which workspace each row is in.
        let several = panes.iter().any(|(wi, _, _)| *wi != self.active_ws);
        panes
            .into_iter()
            .filter_map(|(wi, t, id)| {
                let p = self.panes.get(&id)?;
                let label = match p.agent.kind {
                    Some(k) if p.agent.state != AgentState::Shell => crate::agents::session_label(k, &p.title),
                    Some(k) => k.label.to_string(),
                    None => p.title.clone(),
                };
                let (word, note_color) = match p.agent.state {
                    AgentState::Shell => ("shell", theme::dim(theme::FOREGROUND)),
                    AgentState::Working => ("working", config::AGENT_WORKING),
                    AgentState::Waiting => ("waiting", config::AGENT_WAITING),
                    AgentState::Done => ("done", config::AGENT_DONE),
                };
                let note = if p.agent.state == AgentState::Shell {
                    word.to_string()
                } else {
                    let age = agents::compact_duration(now.saturating_duration_since(p.agent.since));
                    let mark = if p.agent.unseen { " ●" } else { "" };
                    format!("{word} {age}{mark}")
                };
                Some(PanelRow {
                    hit: SidebarHit::Pane(id),
                    text: if several { format!("{}:{} {label}", self.workspaces[wi].name, t + 1) } else { format!("{} {label}", t + 1) },
                    note,
                    note_color,
                    current: Some(id) == active,
                    workspace: Some(wi),
                    branch: None,
                })
            })
            .collect()
    }

    /// Draws one framed panel with its title as a header line inside the frame, then as many rows as fit,
    /// scrolled to keep the keyboard cursor in view. Each row drawn is recorded in `sidebar_hits`.
    fn draw_panel(&mut self, p: &mut Painter, panel: Panel, rows: Vec<PanelRow>) {
        let (index, title) = if panel == Panel::Workspaces { (0, "[1] Workspaces") } else { (1, "[2] Sessions") };
        let r = self.sidebar_boxes()[index];
        let cursor = self.cursor[index];
        let s = self.scale();
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let bw = config::BORDER_WIDTH_PX;
        let pad = (config::WINDOW_PADDING * s).round();
        // The accent colour only for the one place the keyboard is, like the panes' frames.
        let focused = self.panel == panel;
        let accent = if focused { theme::ACTIVE_BORDER } else { theme::INACTIVE_BORDER };
        p.back.push(Instance::frame(r, config::FRAME_RADIUS * s, bw, rgba(accent, 1.0)));

        let inset = bw + pad.max((cw * 0.75).round());
        let x = r.x + inset;
        let cols = ((r.w - 2.0 * inset) / cw).floor().max(4.0) as usize;
        let title_y = (r.y + bw + pad * 0.5).round();
        let title_color = if focused { theme::ACTIVE_BORDER } else { theme::dim(theme::FOREGROUND) };
        let max_cols = title.chars().count();
        self.draw_text(p, &Text { at: [x, title_y], text: title, color: title_color, style: FontStyle::Bold, max_cols });
        if panel == Panel::Sessions {
            self.draw_sessions_summary(p, [x, title_y], (cols, max_cols));
        }
        // A hairline under the title, then the rows.
        let rule = Rect::new(x, title_y + ch + (ch * 0.2).round(), r.w - 2.0 * inset, 1.0);
        p.back.push(Instance::rect(rule, rgba(theme::INACTIVE_BORDER, 0.6)));
        let y0 = title_y + ch + (ch * 0.45).round();
        let fit = (((r.y + r.h - bw - pad * 0.5 - y0) / ch).floor().max(1.0)) as usize;
        let first = if focused { cursor.saturating_sub(fit - 1) } else { 0 };
        for (n, row) in rows.into_iter().enumerate().skip(first).take(fit) {
            let y = (y0 + (n - first) as f32 * ch).round();
            let selected = focused && n == cursor;
            if selected {
                let bar = Rect::new(r.x + bw + 2.0, y, r.w - 2.0 * bw - 4.0, ch);
                p.back.push(Instance::rect(bar, rgba(theme::ACTIVE_TAB_BG, 1.0)));
            }
            let spot = RowSpot { at: [x, y], cols, selected };
            self.draw_panel_row(p, &row, &spot);
            // A session with a recorded start: its status opens the review. Found first, so it wins the click.
            if let Some(hit) = self.review_spot(&row, &spot, r.x + r.w) {
                self.sidebar_hits.push(hit);
            }
            self.sidebar_hits.push((Rect::new(r.x, y, r.w, ch), row.hit));
        }
    }

    /// "2 waiting · 3 working" over the listed sessions.
    fn sessions_summary(&self) -> String {
        let states = self.session_panes().into_iter().filter_map(|(_, _, id)| self.panes.get(&id).map(|p| p.agent.state));
        agents::summary(states)
    }

    /// The sessions summary against the right edge of the title line, when it fits beside the title.
    /// `at` is the title's origin, `widths` the panel's columns and the title's.
    fn draw_sessions_summary(&mut self, p: &mut Painter, at: [f32; 2], widths: (usize, usize)) {
        let (cols, title_cols) = widths;
        let text = self.sessions_summary();
        let n = text.chars().count();
        if n == 0 || title_cols + 2 + n > cols {
            return;
        }
        let at = [at[0] + (cols - n) as f32 * self.glyphs.metrics.cell_w, at[1]];
        let color = theme::dim(theme::FOREGROUND);
        self.draw_text(p, &Text { at, text: &text, color, style: FontStyle::Regular, max_cols: n });
    }

    /// Where a session row's note is, when clicking it reviews the session's changes.
    fn review_spot(&self, row: &PanelRow, spot: &RowSpot, right: f32) -> Option<(Rect, SidebarHit)> {
        let SidebarHit::Pane(id) = row.hit else { return None };
        self.panes.get(&id).filter(|p| p.agent.base.is_some())?;
        let cw = self.glyphs.metrics.cell_w;
        let from = spot.at[0] + (spot.cols - row.note.chars().count().min(spot.cols)) as f32 * cw;
        Some((Rect::new(from, spot.at[1], right - from, self.glyphs.metrics.cell_h), SidebarHit::Review(id)))
    }

    /// One row's text, and its note against the right edge.
    fn draw_panel_row(&mut self, p: &mut Painter, row: &PanelRow, spot: &RowSpot) {
        let RowSpot { at, cols, selected } = *spot;
        let (color, style) = if selected {
            (theme::ACTIVE_TAB_FG, FontStyle::Bold)
        } else if row.current {
            (theme::ACTIVE_TAB_BG, FontStyle::Bold)
        } else {
            (theme::FOREGROUND, FontStyle::Regular)
        };
        let cw = self.glyphs.metrics.cell_w;
        if let Some(w) = row.workspace {
            let marker = Rect::new(at[0], at[1], (cw * 0.5).round(), self.glyphs.metrics.cell_h);
            p.back.push(Instance::rect(marker, rgba(self.workspace_marker_color(w), 1.0)));
        }
        self.draw_branch(p, row, spot);
        let note_cols = row.note.chars().count();
        let text_cols = cols.saturating_sub(1);
        let max_cols = if note_cols > 0 { text_cols.saturating_sub(note_cols + 1) } else { text_cols };
        self.draw_text(p, &Text { at: [at[0] + cw, at[1]], text: &row.text, color, style, max_cols });
        if note_cols > 0 {
            let color = if selected { theme::ACTIVE_TAB_FG } else { row.note_color };
            let at = [at[0] + (cols - note_cols) as f32 * cw, at[1]];
            self.draw_text(p, &Text { at, text: &row.note, color, style: FontStyle::Regular, max_cols: note_cols });
        }
    }

    /// A tab row's tree connector: a stem under the workspace number's column and an arm to the tab number,
    /// drawn as rects so neighbouring rows join without gaps.
    fn draw_branch(&self, p: &mut Painter, row: &PanelRow, spot: &RowSpot) {
        let Some(branch) = row.branch else { return };
        let (cw, ch) = (self.glyphs.metrics.cell_w, self.glyphs.metrics.cell_h);
        let hair = self.scale().round().max(1.0);
        let text_x = spot.at[0] + cw;
        let top = spot.at[1];
        let stem_x = (text_x + cw * 0.5).round();
        let mid = (top + ch * 0.5).round();
        // Row tops are rounded from fractional multiples of `ch`; `ceil` closes the gaps between rows.
        let height = match branch {
            Branch::Mid => ch.ceil(),
            Branch::Last => mid - top + hair,
        };
        let color = if spot.selected { theme::ACTIVE_TAB_FG } else { theme::dim(theme::FOREGROUND) };
        p.back.push(Instance::rect(Rect::new(stem_x, top, hair, height), rgba(color, 1.0)));
        let arm_w = (text_x + 1.5 * cw).round() - stem_x;
        p.back.push(Instance::rect(Rect::new(stem_x, mid, arm_w, hair), rgba(color, 1.0)));
    }

    /// Full strength for the active workspace, faint for the others.
    fn workspace_marker_color(&self, w: usize) -> Rgb {
        if w == self.active_ws { theme::workspace_color(w) } else { theme::workspace_color_faint(w) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_tab_ends_the_tree() {
        let branches: Vec<Branch> = (0..3).map(|t| tab_branch(t, 3)).collect();
        assert_eq!(branches, [Branch::Mid, Branch::Mid, Branch::Last]);
        assert_eq!(tab_branch(0, 1), Branch::Last);
    }

    #[test]
    fn tab_text_has_no_box_glyphs() {
        let text = tab_text(2, "zsh");
        assert_eq!(text, "  2: zsh");
        assert!(!text.contains('├') && !text.contains('└'));
    }
}
