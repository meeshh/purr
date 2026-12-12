---
title: Agent mode — workspaces, sessions sidebar and palette
status: done
priority: high
area: window
origin: idea
summary: An opt-in agent mode for purr with a workspace and sessions sidebar, a cmd+k session palette, agent detection with status, sound and banner alerts, and restored workspaces with prefilled agent resume. The goal is to make purr the best terminal for agentic coding with any vendor's CLI agent.
tags: [agents, workspaces, sidebar, palette, notifications]
created: 2026-12-11
updated: 2026-12-12
---

# Agent mode — workspaces, sessions sidebar and palette

## Why
I run several AI agents (Claude Code, Codex, Gemini…) across repos and lose track of which one needs me. I want herdr-style workspaces inside purr that show every session and its state, let me jump to any of them fast, ping me when one is waiting, and come back after a restart. Normal purr must stay exactly as it is unless I turn this on.

## Where it stands
- Model is `OsWindow → Tab → Pane` (`src/window.rs:58,86`, `src/pane.rs:54`). Layouts are in `src/layout.rs`. Keys are in `src/bindings.rs`.
- `Pane` holds `master_fd`, `title` and `bell`. `process_cwd` uses `proc_pidinfo` (`src/pane.rs:128`), so `tcgetpgrp` can find the foreground process.
- The bell is visual only (`src/window.rs:886,915`). There's no sound and no notification.
- There's no config or state file on purpose (`src/config.rs:1-2`).
- `cmd+k` currently clears the scrollback.

## Plan
- [x] **Workspace layer:** `OsWindow → Workspace → Tab → Pane`. Normal mode uses one hidden workspace. Tab and pane shortcuts apply to the active workspace. Add `ctrl+cmd+1..9` and `ctrl+cmd+]/[` to switch workspaces.
- [x] **State file:** `~/Library/Application Support/purr/state.toml`, written atomically and debounced. It holds the agent-mode default, mute toggles, and workspaces (name, root dir, tabs, layouts, pane cwds, window, agent session ids).
- [x] **Socket and CLI:** a Unix socket, with `PURR_SOCKET` exported to every pane. `purr agent on|off`, `purr agent default on|off`, `purr ws new <name> [dir]`, `purr sound on|off`, `purr banner on|off`. Plus a keybinding toggle (`cmd+shift+a`).
- [x] **Sidebar** (agent mode only): a fixed left `Rect` taken out before `layout.rs` places panes. The top half lists workspaces with name, branch and a waiting badge. The bottom half lists sessions across the workspace's tabs with agent and state. Clicking one jumps to it.
- [x] **Detection** in a new `src/agents.rs`:
  - A registry of known CLIs matched on process name and argv (claude, codex, gemini, opencode, aider, amp, goose, cursor-agent, copilot, qwen…).
  - Generic signals for unknown agents: BEL, OSC 9/777, title changes, output going quiet.
  - States: working, waiting, done, shell.
- [x] **Palette** on `cmd+k`; clear moves to `cmd+shift+k`. It's an overlay drawn with `gpu.rs` and `glyphs.rs`, with text input in `input.rs`.
  - Fuzzy search over all sessions using `nucleo-matcher`. Waiting sessions come first, then most recently active.
  - `>` lists actions: new or close workspace, toggle mode, set default, mute.
  - It works in normal mode too.
- [x] **Attention:**
  - `NSSound` system sounds in `macos.rs`: "Glass" for waiting, "Pop" for done.
  - `UNUserNotificationCenter` banners; clicking one jumps to the session.
  - No alert if that pane is focused and the window is frontmost. Debounce bursts and add a cooldown per session.
- [x] **Restore:**
  - Reopen saved workspaces with fresh shells.
  - Closing a workspace or its last tab deletes it. Quitting does not.
  - Prefill the agent's resume command without running it: `--resume <id>` if a session id was captured, otherwise "continue latest".
- [x] **Hooks:** `purr hooks install claude|codex|gemini` sets up those agents to report exact state and session id over the socket.
  Shipped for Claude Code and Codex; Gemini CLI is left for a follow-up and still gets registry detection, generic signals and resume.
- [x] **README:** document the new shortcuts, CLI, and the `cmd+k` change.

## Needs from you
- Allowing notifications when macOS asks, the first time a banner is sent.

## Open questions
- Which agents get first-class support (hooks and exact resume) in v1? Proposed: Claude Code, Codex and Gemini CLI. Everything else gets registry detection and generic signals.
- Should closing an OS window keep its workspaces (proposed), and should the palette offer "reopen closed workspace"?

## Done when
- With agent mode off, purr looks and behaves as it does today, apart from `cmd+k` now opening the palette.
- `purr agent on` shows the sidebar, and `purr agent default on` survives a relaunch.
- A Claude session in a background workspace that starts waiting shows a waiting badge, plays a sound and shows a banner. Clicking the banner lands on that pane.
- In the palette, `cmd+k`, typing part of a branch name, then `enter` switches to the right session.
- After `cmd+q` and relaunch, the workspaces, tabs and cwds come back, with `claude --resume <id>` prefilled.
- `cargo test` covers the state file round-trip, the agent registry matching and the palette ranking.
