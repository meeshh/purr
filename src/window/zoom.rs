//! Zooming a split to fill its tab: the tab shows the Stack layout and remembers the one to go back to.

use crate::bindings::Action;
use crate::layout::Layout;

use super::{OsWindow, Tab};

impl Tab {
    /// Zooms the focused pane, or restores the layout if already zoomed. Does nothing in the git tab or a Stack tab.
    pub(super) fn toggle_zoom(&mut self) {
        if let Some(l) = self.zoomed_from.take() {
            self.layout = l;
        } else if self.git.is_none() && self.layout != Layout::Stack {
            self.zoomed_from = Some(self.layout);
            self.layout = Layout::Stack;
        }
    }

    /// Goes back to the layout before the zoom, if zoomed.
    pub(super) fn unzoom(&mut self) {
        if let Some(l) = self.zoomed_from.take() {
            self.layout = l;
        }
    }

    /// Picks a layout, which ends any zoom.
    pub(super) fn set_layout(&mut self, l: Layout) {
        self.zoomed_from = None;
        self.layout = l;
    }

    /// The layout to save: the one under the zoom, if any.
    pub(super) fn saved_layout(&self) -> Layout {
        self.zoomed_from.unwrap_or(self.layout)
    }

    pub(super) fn is_zoomed(&self) -> bool {
        self.zoomed_from.is_some()
    }
}

impl OsWindow {
    pub(super) fn toggle_zoom(&mut self) {
        if let Some(tab) = self.tab_mut() {
            tab.toggle_zoom();
            self.relayout();
        }
    }

    /// Moves to the next layout, or to the one `action` names.
    pub(super) fn change_layout(&mut self, action: Action) {
        if let Some(tab) = self.tab_mut() {
            let next = if let Action::GotoLayout(l) = action { l } else { tab.layout.next() };
            tab.set_layout(next);
            self.relayout();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Tab {
        Tab { panes: vec![1, 2, 3, 4], active: 2, layout: Layout::Grid, git: None, zoomed_from: None, broadcast: None }
    }

    #[test]
    fn zoom_then_unzoom_round_trips() {
        let mut t = tab();
        t.toggle_zoom();
        assert_eq!((t.layout, t.active), (Layout::Stack, 2));
        assert!(t.is_zoomed());
        t.toggle_zoom();
        assert_eq!((t.layout, t.active), (Layout::Grid, 2));
        assert!(!t.is_zoomed());
    }

    #[test]
    fn saved_layout_is_the_real_one_while_zoomed() {
        let mut t = tab();
        t.toggle_zoom();
        assert_eq!(t.saved_layout(), Layout::Grid);
    }

    #[test]
    fn set_layout_ends_the_zoom() {
        let mut t = tab();
        t.toggle_zoom();
        t.set_layout(Layout::Fat);
        assert!(!t.is_zoomed());
        t.toggle_zoom();
        assert_eq!(t.zoomed_from, Some(Layout::Fat));
    }

    #[test]
    fn unzoom_restores_the_layout() {
        let mut t = tab();
        t.toggle_zoom();
        t.unzoom();
        assert_eq!(t.layout, Layout::Grid);
        assert!(!t.is_zoomed());
    }

    #[test]
    fn zooming_a_stack_tab_does_nothing() {
        let mut t = tab();
        t.layout = Layout::Stack;
        t.toggle_zoom();
        assert!(!t.is_zoomed());
        assert_eq!(t.layout, Layout::Stack);
    }
}
