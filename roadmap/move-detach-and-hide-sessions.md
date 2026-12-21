---
title: Move, detach and hide sessions
status: planned
priority: medium
area: window
origin: idea
summary: Keyboard and cmd+k actions to move a session (pane) to another workspace, detach it to a "Stray" workspace, or hide it in the background with its process still running and bring it back.
tags: [workspaces, sessions, shortcuts, palette, agent-mode]
created: 2026-12-21
updated: 2026-12-21
---

# Move, detach and hide sessions

## Why
Sessions end up in the wrong workspace, and there's no way to move one or to get one out of the way without killing it. I want to reorganise and hide sessions from the keyboard and from cmd+k.

## Where it stands
- Every pane lives in a `Tab`, and every tab lives in a `Workspace` (`src/window/mod.rs:73`, `:92`). Each window starts with one hidden default workspace (`src/window/workspaces.rs:39`). Purr has no notion of a stray or hidden session.
- Panes can be moved only within a tab: `move_pane` and `move_pane_to_top` (`src/window/panes.rs:176`, `src/window/actions.rs:104`). `remove_pane` (`src/window/panes.rs:62`) closes the tab, then the workspace, when the last pane goes.
- Parking (`src/app/mod.rs:215`) saves workspaces and kills their processes. Hiding must not do that.
- Shortcuts live in `src/bindings/mod.rs` (`Action`) and `src/bindings/table.rs`. Palette commands live in `src/palette.rs` and `src/app/commands.rs`. The sidebar is `src/window/sidebar.rs`, saved state is `src/state.rs`, and alerts are `src/window/alerts.rs`.

## Plan
- [ ] New module `src/window/session_moves.rs` (keeps files under 400 lines) with these functions:
  - `take_pane`: removes the pane from its tab without killing it, and closes the tab or workspace if it's now empty.
  - `move_session(pane, workspace)`: puts the pane in a new tab at the end of the target workspace.
  - `detach_session`: moves the pane to the "Stray" workspace, creating it with `push_workspace` if needed.
  - `hide_session` / `show_session`.
- [ ] `Workspace` gets `hidden: Vec<HiddenPane>`, holding the pane id plus the tab it came from and its index there. `show_session` puts the pane back in that tab if the tab still exists, otherwise in a new tab in the current workspace. Hidden panes keep their PTY and are never drawn.
- [ ] `Action::MoveSession`, `DetachSession`, `HideSession` and `ShowHidden` in `src/bindings/mod.rs`. Keys in `src/bindings/table.rs`:
  - `cmd+shift+m` / `ctrl+shift+alt+m`
  - `cmd+shift+x` / `ctrl+shift+alt+x`
  - `cmd+shift+j` / `ctrl+shift+alt+j`
  - `cmd+shift+u` / `ctrl+shift+alt+u`
- [ ] Wire the actions in `src/window/actions.rs`. Move and detach need agent mode. Hide and show work in both modes.
- [ ] Palette pickers in `src/window/palette_view.rs`:
  - "Move session to workspace…" lists the other workspaces in this window, Stray, and "New workspace…".
  - "Show hidden session…" lists hidden panes with their agent, state and title.
  - Add all four actions to `src/palette.rs` with their shortcuts, and to the Shell menu in `src/menu.rs`.
- [ ] Sessions panel (`src/window/sidebar.rs`): hidden panes show as dimmed rows tagged "hidden". `m` moves the selected session and `h` hides or shows it.
- [ ] Alerts (`src/window/alerts.rs`): hidden panes still fire. Jumping to one shows it first.
- [ ] `src/state.rs`: `SavedPane` gets `hidden: bool` (serde default false). Restore puts those panes back as hidden.
- [ ] Unit tests in a sibling `tests.rs` covering:
  - move to another workspace
  - moving the last pane closes the source workspace
  - Stray is created and removed
  - hide/show back to the old tab, and to a new tab when the old one is gone
  - the save/restore round trip keeps the hidden flag
  - key table entries
- [ ] `docs/usage.md`: shortcut table rows and a "Moving and hiding sessions" section. Then run `scripts/check.sh`.

## Done when
- `scripts/check.sh` passes with the new tests.
- In the app:
  - `cmd+shift+m` moves the focused agent pane to another workspace, and its process keeps running.
  - `cmd+shift+x` sends it to Stray.
  - `cmd+shift+j` hides it. It shows as dimmed in Sessions, its alerts still fire, and `cmd+shift+u` brings it back to its old tab.
  - After quitting and relaunching, a hidden session comes back hidden.
