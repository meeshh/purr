---
title: Workspace colours in the sidebar and tab bar
status: planned
priority: medium
area: sidebar
origin: idea
summary: Give each workspace a colour and show it beside its rows in the Workspaces and Sessions panels and on the tab bar. Sessions from other workspaces become easier to place at a glance.
tags: [sidebar, ux, workspaces, tab-bar]
created: 2026-12-17
updated: 2026-12-17
---

# Workspace colours in the sidebar and tab bar

## Why
The Sessions panel mixes the active workspace's panes with running agents from other workspaces. The only thing that says which workspace a row belongs to is a `name:tab` text prefix. A colour per workspace would tie each session to its workspace at a glance. Rows of the active workspace show the colour at full strength; rows of other workspaces show a faint version of the same hue.

## Where it stands
- `src/window/sidebar.rs:32` `session_panes()` lists every pane of the active workspace plus running agents from the others, with their workspace index.
- `src/window/chrome.rs:130` and `chrome.rs:152` build the rows for the two panels. `draw_panel_row` (`chrome.rs:225`) picks the colours: bold `ACTIVE_TAB_BG` for the current row, state colours for the right-hand note (waiting, working, done).
- `chrome.rs:28–60` draws the tab bar, which only shows the active workspace's tabs and is hidden when its height is 0.
- Colours that already carry meaning: the pale green frame (keyboard focus), `ACTIVE_TAB_BG` (current row and selection bar), and the agent state colours.

## Plan
- [ ] Add a fixed palette of 8 hues to `config::theme`, chosen to stay clear of the agent state colours and the focus green. Add `workspace_color(index) -> Rgb` (index mod 8) and a dimmed variant that blends toward the background, like `theme::dim`.
- [ ] Add an optional workspace index to `PanelRow`, set for workspace rows, tab rows and session rows.
- [ ] In `draw_panel_row`, draw a `▌` marker in the left column: the full colour for the active workspace, the dimmed one for others. Text and note colours stay as they are. Make room in the column budget for the marker.
- [ ] Keep the `name:tab` prefix for other workspaces' sessions, for colour-blind users and for when colours repeat.
- [ ] Tab bar: draw a thin strip along its top edge in the active workspace's colour (`chrome.rs`, after the background rect).
- [ ] Unit test `workspace_color`: wraps after 8, and the dimmed version differs from the full one.
- [ ] Update the Sidebar section of `docs/usage.md`.
- [ ] Keep `chrome.rs` under 400 lines and functions under 70. If it grows past that, move the panel row drawing into its own module.

## Open questions
- Tab bar: a top strip (recommended; it changes nothing else) or the active tab's background in the workspace colour? The second clashes with `ACTIVE_TAB_BG`, which the panels also use.
- Since colours come from the index, they shift when an earlier workspace closes. That's accepted for now; colours saved in `state.toml` are a later step.

## Done when
- With 3 or more workspaces and an agent running in a background one, the Sessions panel shows that agent with a faint marker in its workspace's hue, and the active workspace's rows show the same marker at full strength.
- Switching workspaces swaps which markers are full and which are faint, and the tab bar strip changes colour.
- Selection, current-row and state colours look the same as before.
- `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked` and `scripts/check-file-size.sh` pass.
