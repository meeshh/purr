---
title: Git view follow-ups (mouse, file tree, commit bodies, conflicts)
status: planned
priority: medium
area: window
origin: idea
summary: What the cmd+g git view still lacks after its first version: mouse selection and wheel scrolling, a file tree with `/` search in lists, multi-line commit messages through $EDITOR, and per-hunk ours / theirs conflict helpers.
tags: [git, window]
created: 2026-12-12
updated: 2026-12-12
---

# Git view follow-ups (mouse, file tree, commit bodies, conflicts)

## Why
The git view ([git-view](git-view.md)) covers browsing, staging, branches and history edits. These items were left
open when it shipped, and lazygit (`L`) is still needed for them.

## Plan
- [ ] Mouse: click to select and scroll the [0] view with the wheel.
- [ ] A file tree in [2] for large change sets, and searching (`/`) in lists.
- [ ] Multi-line commit messages (a body), and committing through `$EDITOR` in a pane.
- [ ] Conflict resolution helpers (pick ours / theirs per hunk).
