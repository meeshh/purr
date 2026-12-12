---
title: purr's own git view on cmd+g
status: done
priority: high
area: window
origin: idea
summary: A lazygit-style git view drawn by purr itself (headings and hairline dividers instead of frames) in a tab of its own on cmd+g. Browse, stage hunks and lines, commit, branches and remotes, and history edits through a non-interactive rebase with purr as the sequence editor. lazygit stays one key away (L) for the rest.
tags: [git, lazygit, window]
created: 2026-12-12
updated: 2026-12-12
---

# purr's own git view on cmd+g

## Why
lazygit can only frame its sections with the title set in the border, or drop the frames entirely. I want the sections
divided by hairlines with purr's headings, like purr's own panels, so purr draws its own view.

## Decisions
- **Its own tab**, one per workspace; cmd+g goes there and back. Not saved in state.toml.
- **git does the work.** Porcelain and `-z` formats are parsed (`src/git/`); nothing is reimplemented. Every git call
  runs on a worker thread with prompts off, so the window never waits.
- **The view renders cells** (`gitview::Frame`): text runs, bars, hairlines and boxes. The window draws them; tests read
  them back as text and drive the view with keys against throwaway repositories.
- **History edits without an editor:** `git rebase -i --autostash` with `purr rebase-todo <edit> <hash>` as
  `GIT_SEQUENCE_EDITOR`; reword adds an `exec git commit --amend --only -F <file>` line. Straight history only.
- **lazygit stays** as the fallback (`L`, "Open in lazygit"), with the addon and the purr theme.

## Plan
- [x] Browse: status, files, local and remote branches, commits, stash, and the [0] view (diffs, commits, history).
- [x] Stage and commit: file and all, single lines and hunks both ways, commit, amend, discard, stash.
- [x] Branches and remotes: checkout (remote → tracking branch), new, delete (force offered), rename, merge, rebase onto,
      fetch, pull, push (upstream set on first push; force with lease offered on rejection).
- [x] History: reword, drop, squash, fixup, move older/newer, add staged to an older commit, revert; continue / abort /
      skip a stopped rebase, merge, cherry-pick or revert.
- [x] Tests: parsers, partial patches, todo rewriting, and key-driven runs against real repositories.

## Follow-up
Mouse, a file tree and search, commit bodies and conflict helpers continue in
[git view follow-ups](git-view-follow-ups.md).
