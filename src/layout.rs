//! kitty's list-based layouts: a tab is an ordered list of windows (panes) and
//! the layout decides where each one goes.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Horizontal,
    Fat,
    Grid,
    Stack,
}

/// kitty.conf's `enabled_layouts horizontal,fat,grid`: what `next_layout` cycles.
pub const ENABLED: [Layout; 3] = [Layout::Horizontal, Layout::Fat, Layout::Grid];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn inset(&self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, (self.w - 2.0 * by).max(0.0), (self.h - 2.0 * by).max(0.0))
    }
}

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::Horizontal => "horizontal",
            Layout::Fat => "fat",
            Layout::Grid => "grid",
            Layout::Stack => "stack",
        }
    }

    pub fn from_name(name: &str) -> Option<Layout> {
        [Layout::Horizontal, Layout::Fat, Layout::Grid, Layout::Stack].into_iter().find(|l| l.name() == name)
    }

    pub fn next(self) -> Layout {
        let i = ENABLED.iter().position(|l| *l == self).map_or(0, |i| i + 1);
        ENABLED[i % ENABLED.len()]
    }

    /// One rect per window, `None` for windows this layout hides.
    pub fn arrange(self, area: Rect, count: usize, active: usize) -> Vec<Option<Rect>> {
        if count == 0 {
            return Vec::new();
        }
        if count == 1 {
            return vec![Some(area)];
        }
        match self {
            Layout::Stack => (0..count).map(|i| (i == active).then_some(area)).collect(),
            Layout::Horizontal => columns(area, count).into_iter().map(Some).collect(),
            Layout::Fat => {
                let top = Rect::new(area.x, area.y, area.w, area.h / 2.0);
                let bottom = Rect::new(area.x, area.y + area.h / 2.0, area.w, area.h / 2.0);
                let mut out = vec![Some(top)];
                out.extend(columns(bottom, count - 1).into_iter().map(Some));
                out
            }
            Layout::Grid => grid(area, count).into_iter().map(Some).collect(),
        }
    }
}

fn columns(area: Rect, n: usize) -> Vec<Rect> {
    let w = area.w / n as f32;
    (0..n).map(|i| Rect::new(area.x + w * i as f32, area.y, w, area.h)).collect()
}

/// Columns first, like kitty: the last column takes what's left over.
fn grid(area: Rect, n: usize) -> Vec<Rect> {
    let cols = (n as f32).sqrt().ceil() as usize;
    let base_rows = n / cols;
    let extra = n % cols;
    let col_w = area.w / cols as f32;
    let mut out = Vec::with_capacity(n);
    for c in 0..cols {
        // Columns at the end get the extra windows.
        let rows = base_rows + usize::from(c >= cols - extra && extra > 0);
        let row_h = area.h / rows as f32;
        for r in 0..rows {
            out.push(Rect::new(area.x + col_w * c as f32, area.y + row_h * r as f32, col_w, row_h));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_places_every_window() {
        let area = Rect::new(0.0, 0.0, 100.0, 100.0);
        for n in 1..12 {
            assert_eq!(Layout::Grid.arrange(area, n, 0).len(), n);
        }
    }

    #[test]
    fn stack_shows_only_active() {
        let r = Layout::Stack.arrange(Rect::new(0.0, 0.0, 10.0, 10.0), 3, 1);
        assert!(r[0].is_none() && r[1].is_some() && r[2].is_none());
    }

    #[test]
    fn next_cycles_enabled() {
        assert_eq!(Layout::Grid.next(), Layout::Horizontal);
        assert_eq!(Layout::Stack.next(), Layout::Horizontal);
    }
}
