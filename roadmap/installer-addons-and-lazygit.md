---
title: Installer addons (zoxide, font, hooks) and lazygit in purr's look
status: done
priority: medium
area: install
origin: idea
summary: install.sh ends with a small wizard offering optional addons (FiraCode Nerd Font, zoxide set up for the login shell, lazygit, agent hooks), each detected first and left as its own tool. lazygit opens in its own tab on cmd+g, dressed in purr's look through a theme file layered before the user's own config.
tags: [install, addons, zoxide, lazygit]
created: 2026-12-12
updated: 2026-12-12
---

# Installer addons and lazygit in purr's look

## Why
I want my whole terminal setup working straight after `./install.sh`: zoxide in my shell, the font, the agent hooks
and lazygit, without purr swallowing those tools. Each stays itself; purr only installs and wires it up when I say yes.
And I want lazygit a keystroke away, looking like part of purr rather than a box of fieldsets.

## Decisions
- **Addons, not bundling.** purr never ships or manages zoxide or lazygit. It detects them, installs with Homebrew
  (cargo or Go without it) and stops there.
- **Shell setup asks separately** from installing, shows the exact line and file, writes it under a
  `# added by purr installer` mark, and never edits a symlinked startup file (dotfiles repos, home-manager).
  The shell is the account's login shell, the one purr runs, not `$SHELL`.
- **lazygit is themed, not rewritten.** lazygit's `gui.border: hidden` drops the frames so each section is a heading
  over its rows, like purr's panels; colours come from Catppuccin Mocha with purr's green. The theme is a file purr
  writes and lists first in `LG_CONFIG_FILE`, with the user's config after it, so their settings win.

## Plan
- [x] `scripts/addons.sh` with one file per addon in `scripts/addons/` (`status`, `apply`): font, zoxide, lazygit, hooks.
- [x] `--yes`, `--addons a,b`, `--list`, `--uninstall`; no prompts and no changes without a terminal unless asked.
- [x] `install.sh` runs it after the build (`--yes`, `--addons`, `--no-addons` pass through); `--uninstall` offers to
      remove purr's shell line and keeps the tools.
- [x] `Program::Lazygit` panes started through the login shell (`src/lazygit.rs`), a toggle with one lazygit tab
      per workspace, palette and View menu entries, not saved in state.toml.
- [x] Docs: README, `docs/usage.md` (lazygit, addons).

## Later
- More addons as they earn a place (e.g. a Nerd Font check that reads the font from CoreText instead of the folder).
- [x] Superseded on cmd+g by purr's own git view (see git-view.md); lazygit stays behind `L` and "Open in lazygit".
