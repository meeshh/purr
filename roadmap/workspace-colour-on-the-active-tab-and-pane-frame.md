---
title: Workspace colour on the active tab and pane frame
status: planned
priority: medium
area: ui
origin: idea
summary: Show the active workspace's colour as the active tab's background and the focused pane's frame, replacing the strip above the tabs and the green accent there.
tags: [workspaces, tabs, theme]
created: 2026-12-17
updated: 2026-12-17
---

# Workspace colour on the active tab and pane frame

## Why
The workspace colours from #64 work, but the thin strip above the tab bar is a weak cue. If the active tab's background and the focused pane's frame carry the workspace colour, the colour sits where my eyes already are.

## Where it stands
- `src/window/chrome.rs:43-67`: the active tab uses `theme::ACTIVE_TAB_BG` (green accent). A 2px strip in `workspace_color(active_ws)` is drawn across the top of the tab bar.
- `src/window/draw.rs:139-140`: the active, typing pane's frame uses `theme::ACTIVE_BORDER` (green). Inactive and bell frames use their own colours.
- `src/window/git_tab.rs:153`: the git tab's terminal panel frame uses `ACTIVE_BORDER` when focused.
- `src/window/chrome.rs:204`: the sidebar panels (workspaces, sessions) use `ACTIVE_BORDER` when focused. This stays.
- `theme::workspace_color(index)` in `src/config.rs:136` gives the hue.

## Plan
- [ ] Add a small pure function that returns the active tab's background and the active frame's colour for a workspace index, built on `workspace_color`. Put it in `src/config.rs` theme or a helper, so it can be unit-tested without a window.
- [ ] `src/window/chrome.rs`: remove the top strip (lines 63-67). Draw the active tab's slants and body in the workspace colour. Keep `ACTIVE_TAB_FG` (dark text) and bold.
- [ ] `src/window/draw.rs`: the active, typing pane's frame uses the workspace colour. Bell and inactive frames stay as they are.
- [ ] `src/window/git_tab.rs:153`: the terminal panel's focused frame uses the workspace colour.
- [ ] Leave green (`ACCENT`/`ACTIVE_BORDER`) for the sidebar panel focus, the git view's internal highlights, the cursor and selection.
- [ ] Unit test: the colour helper returns `workspace_color(i)` for several indices, including wrap-around.
- [ ] Update `docs/usage.md` (lines 91-93) to say the active tab and focused pane frame show the workspace colour.
- [ ] Run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`, `scripts/check-file-size.sh`.

## Done when
- No colour strip above the tabs. The active tab's background matches its workspace's sidebar colour, and switching workspaces changes it.
- The focused pane's frame (and the git tab's terminal frame) is in the workspace colour. Focusing a sidebar panel shows that panel's green frame, and no pane is highlighted.
- The cursor stays green. The new unit test and all CI checks pass.
