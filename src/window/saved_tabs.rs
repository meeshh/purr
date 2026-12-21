//! A workspace's tabs as they are saved and restored, hidden sessions included. Pure, so tests need no window.

use crate::layout::Layout;
use crate::pane::PaneId;
use crate::state::{SavedPane, SavedTab};

use super::session_moves::HiddenPane;
use super::{Tab, Workspace};

/// The saved form of one tab: its sessions in order, each hidden one just before the visible one at its index.
fn save_tab(tab: &Tab, hidden: &[HiddenPane], pane: &impl Fn(PaneId, bool) -> Option<SavedPane>) -> SavedTab {
    let len = tab.panes.len();
    let mine: Vec<&HiddenPane> = hidden.iter().filter(|h| h.tab == Some(tab.id)).collect();
    let mut panes = Vec::new();
    for i in 0..=len {
        panes.extend(mine.iter().filter(|h| h.index.min(len) == i).filter_map(|h| pane(h.pane, true)));
        panes.extend(tab.panes.get(i).and_then(|id| pane(*id, false)));
    }
    SavedTab { layout: tab.saved_layout().name().to_string(), active: tab.active, panes }
}

/// The saved tabs of `ws`. `pane(id, hidden)` gives a session's saved form, or None to leave it out.
/// Hidden sessions whose tab is gone are kept together in a last tab of their own.
pub(super) fn save_tabs(ws: &Workspace, pane: impl Fn(PaneId, bool) -> Option<SavedPane>) -> Vec<SavedTab> {
    // The git tab is opened on demand, not brought back.
    let real: Vec<&Tab> = ws.tabs.iter().filter(|t| t.git.is_none()).collect();
    let mut out: Vec<SavedTab> = real.iter().map(|t| save_tab(t, &ws.hidden, &pane)).collect();
    let orphans: Vec<SavedPane> =
        ws.hidden.iter().filter(|h| !real.iter().any(|t| h.tab == Some(t.id))).filter_map(|h| pane(h.pane, true)).collect();
    if !orphans.is_empty() {
        out.push(SavedTab { layout: Layout::Horizontal.name().to_string(), active: 0, panes: orphans });
    }
    out
}

/// Starts the sessions of `saved`. `spawn` makes one, or None when it can't start. Visible sessions build
/// the tab; each hidden one remembers the tab and how many visible sessions came before it.
pub(super) fn restore_tabs(saved: &[SavedTab], mut spawn: impl FnMut(&SavedPane) -> Option<PaneId>) -> (Vec<Tab>, Vec<HiddenPane>) {
    let mut tabs = Vec::new();
    let mut hidden = Vec::new();
    for st in saved {
        let mut visible = Vec::new();
        let mut later = Vec::new();
        for sp in &st.panes {
            let Some(id) = spawn(sp) else { continue };
            if sp.hidden {
                later.push((id, visible.len()));
            } else {
                visible.push(id);
            }
        }
        let tab = (!visible.is_empty()).then(|| {
            let layout = Layout::from_name(&st.layout).unwrap_or(Layout::Horizontal);
            let active = st.active.min(visible.len() - 1);
            Tab { active, ..Tab::new(visible, layout) }
        });
        let tab_id = tab.as_ref().map(|t| t.id);
        hidden.extend(later.into_iter().map(|(pane, index)| HiddenPane { pane, tab: tab_id, index }));
        tabs.extend(tab);
    }
    (tabs, hidden)
}
