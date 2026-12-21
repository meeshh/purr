use super::*;
use crate::state::{SavedPane, SavedTab};
use crate::window::saved_tabs::{restore_tabs, save_tabs};

fn ws(id: u64, name: &str, tabs: &[&[PaneId]]) -> Workspace {
    let mut w = Workspace::new(id, Some(name.into()), PathBuf::from("/tmp"));
    w.tabs = tabs.iter().map(|p| Tab::new(p.to_vec(), Layout::Horizontal)).collect();
    w
}

fn panes_of(w: &Workspace) -> Vec<Vec<PaneId>> {
    w.tabs.iter().map(|t| t.panes.clone()).collect()
}

#[test]
fn moving_a_pane_puts_it_in_a_new_last_tab() {
    let mut all = vec![ws(1, "a", &[&[1, 2]]), ws(2, "b", &[&[3]])];
    let mut active = 0;
    assert!(move_pane_to(&mut all, &mut active, 2, 2));
    assert_eq!(panes_of(&all[0]), vec![vec![1]]);
    assert_eq!(panes_of(&all[1]), vec![vec![3], vec![2]]);
    assert_eq!(active, 0);
}

#[test]
fn moving_into_the_same_workspace_is_refused() {
    let mut all = vec![ws(1, "a", &[&[1, 2]])];
    let mut active = 0;
    assert!(!move_pane_to(&mut all, &mut active, 1, 1));
    assert_eq!(panes_of(&all[0]), vec![vec![1, 2]]);
}

#[test]
fn moving_the_last_pane_closes_the_source() {
    let mut all = vec![ws(1, "a", &[&[1]]), ws(2, "b", &[&[3]])];
    let mut active = 0;
    assert!(move_pane_to(&mut all, &mut active, 1, 2));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, 2);
    assert_eq!(active, 0);
    assert_eq!(all[0].active_tab, 1);
    assert_eq!(panes_of(&all[0]), vec![vec![3], vec![1]]);
}

#[test]
fn stray_is_made_once_and_closes_when_empty() {
    let mut all = vec![ws(1, "a", &[&[1], &[2]])];
    let i = stray_index(&mut all, || ws(9, STRAY, &[]));
    assert_eq!(i, 1);
    let again = stray_index(&mut all, || panic!("made twice"));
    assert_eq!(again, 1);
    let mut active = 0;
    assert!(move_pane_to(&mut all, &mut active, 1, 9));
    assert!(is_stray(&all[1]));
    assert!(move_pane_to(&mut all, &mut active, 1, 1));
    // Moving its last pane out closed it.
    assert_eq!(all.len(), 1);
    assert!(!is_stray(&all[0]));
    assert_eq!(drop_empty(&mut all, &mut active, 9), None);
}

#[test]
fn hide_then_show_restores_tab_and_index() {
    let mut all = vec![ws(1, "a", &[&[1], &[2, 3, 4]])];
    let mut active = 0;
    assert!(hide_pane(&mut all, 3));
    assert_eq!(panes_of(&all[0]), vec![vec![1], vec![2, 4]]);
    assert_eq!(workspace_of(&all, 3), Some(0));
    assert!(show_pane(&mut all, &mut active, 3));
    assert_eq!(panes_of(&all[0]), vec![vec![1], vec![2, 3, 4]]);
    assert_eq!(all[0].active_tab, 1);
    assert_eq!(all[0].tabs[1].active, 1);
    assert!(all[0].hidden.is_empty());
}

#[test]
fn show_after_the_tab_is_gone_makes_a_new_tab() {
    let mut all = vec![ws(1, "a", &[&[1], &[2, 3]])];
    let mut active = 0;
    assert!(hide_pane(&mut all, 3));
    all[0].tabs.remove(1);
    assert!(show_pane(&mut all, &mut active, 3));
    assert_eq!(panes_of(&all[0]), vec![vec![1], vec![3]]);
    assert_eq!(all[0].active_tab, 1);
}

#[test]
fn hiding_the_last_visible_pane_keeps_the_workspace() {
    let mut all = vec![ws(1, "a", &[&[1]])];
    let mut active = 0;
    assert!(hide_pane(&mut all, 1));
    assert!(all[0].tabs.is_empty());
    assert!(!all[0].is_empty());
    assert_eq!(drop_empty(&mut all, &mut active, 1), None);
    assert!(!hide_pane(&mut all, 1));
}

#[test]
fn taking_a_hidden_pane_clears_it_from_hidden() {
    let mut all = vec![ws(1, "a", &[&[1, 2]])];
    assert!(hide_pane(&mut all, 2));
    let taken = take_pane(&mut all, 2).unwrap();
    assert_eq!((taken.ws, taken.index), (1, 1));
    assert!(all[0].hidden.is_empty());
    assert!(take_pane(&mut all, 2).is_none());
}

fn saved(hidden: bool, cwd: &str) -> SavedPane {
    SavedPane { hidden, cwd: Some(cwd.into()), ..SavedPane::default() }
}

#[test]
fn save_then_restore_keeps_hidden_panes() {
    let mut all = vec![ws(1, "a", &[&[1, 2, 3], &[4]])];
    assert!(hide_pane(&mut all, 2));
    assert!(hide_pane(&mut all, 4));
    let tabs = save_tabs(&all[0], |id, hidden| Some(saved(hidden, &id.to_string())));
    let cwds: Vec<Vec<String>> = tabs
        .iter()
        .map(|t| t.panes.iter().map(|p| format!("{}{}", p.cwd.as_ref().unwrap().display(), u8::from(p.hidden))).collect())
        .collect();
    assert_eq!(cwds, vec![vec!["10", "21", "30"], vec!["41"]]);

    let mut next = 100;
    let (tabs, hidden) = restore_tabs(&tabs, |_| {
        next += 1;
        Some(next)
    });
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].panes, vec![101, 103]);
    assert_eq!(hidden.len(), 2);
    assert_eq!((hidden[0].pane, hidden[0].tab, hidden[0].index), (102, Some(tabs[0].id), 1));
    assert_eq!((hidden[1].pane, hidden[1].tab, hidden[1].index), (104, None, 0));
}

#[test]
fn saved_hidden_flag_round_trips_through_toml() {
    let mut state = crate::state::State::default();
    state.workspaces.push(crate::state::SavedWorkspace {
        tabs: vec![SavedTab { panes: vec![saved(true, "/x"), saved(false, "/y")], ..SavedTab::default() }],
        ..Default::default()
    });
    let back = crate::state::from_toml(&crate::state::to_toml(&state)).unwrap();
    assert!(back.workspaces[0].tabs[0].panes[0].hidden);
    assert!(!back.workspaces[0].tabs[0].panes[1].hidden);
    let old = crate::state::from_toml("[[workspaces]]\nid = 1\n[[workspaces.tabs]]\n[[workspaces.tabs.panes]]\ncwd = \"/x\"\n").unwrap();
    assert!(!old.workspaces[0].tabs[0].panes[0].hidden);
}
