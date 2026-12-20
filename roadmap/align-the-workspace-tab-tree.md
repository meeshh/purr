---
title: Align the workspace tab tree
status: planned
priority: medium
area: sidebar
origin: idea
summary: In agent mode's Workspaces panel, the tab tree lines sit one column to the right of the workspace number. Draw them as rects under the digit so they line up and join cleanly from row to row.
tags: [sidebar, ui, fix]
created: 2026-12-20
updated: 2026-12-20
---

# Align the workspace tab tree

## Why
The connector lines next to a workspace's tabs don't sit under the workspace number, so they look oddly indented. They're font glyphs, so the vertical strokes can also leave gaps between rows.

## Where it stands
- `src/window/chrome.rs:138`: workspace rows are `"{n} {name}{branch}"`, so the digit is in column 0.
- `src/window/chrome.rs:144-145`: tab rows are `" {corner} {n}: {title}"` with `├`/`└` glyphs. The leading space puts the corner in column 1.
- `draw_panel_row` (`chrome.rs:228`) draws every row's text at `at[0] + cw`.
- `src/window/git_tab.rs:195-205` already draws rules as rects (`hair = scale.round().max(1.0)`, stem at `x + cw * 0.5`).

## Plan
- [ ] In `chrome.rs`, add `enum Branch { Mid, Last }` and `branch: Option<Branch>` to `PanelRow`. Workspace and session rows get `None`.
- [ ] In `workspace_panel_rows`, tab text becomes `"  {n}: {title}"` (two blank columns, no box glyphs). Set `Last` for the final tab and `Mid` for the others.
- [ ] Add `draw_branch(p, at, branch, color)`, called from `draw_panel_row` before the text and pushing onto `p.back`:
  - stem at `x = (text_x + cw * 0.5).round()`, from the row top to the bottom for `Mid` and to mid-height for `Last`
  - arm at mid-height, from the stem to about `text_x + 1.5 * cw`
  - thickness `hair`, as in `git_tab.rs`
  - dim foreground, or `ACTIVE_TAB_FG` on the selected row
- [ ] Unit test: tab rows get `Mid…Last`, their text has no `├`/`└`, and workspace rows get `None`.
- [ ] Run `scripts/check.sh` (70-line functions, complexity 15, 400-line files).
- [ ] Open a PR titled `fix(sidebar): align the workspace tab tree under the workspace number`. `docs/usage.md` doesn't change.

## Done when
- The unit test passes and `scripts/check.sh` is clean.
- In the app, the tree stem sits under the workspace number and joins from row to row without gaps, `└` on the last tab, at 1x and 2x scale and on the selected row.
