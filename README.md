<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo-light.svg" alt="purr" width="272">
  </picture>
</p>

<p align="center">
  A small, fast GPU terminal for macOS, with kitty's tabs, windows and layouts<br>
  and an agent mode for Claude Code, Codex and friends.
</p>

---

## Features

- **Fast.** wgpu on Metal, CoreText glyphs, and alacritty's terminal core.
- **Good-looking out of the box.** Catppuccin Mocha, FiraCode Nerd Font, a translucent blurred window with no
  title bar, and a slanted powerline tab bar. No config file.
- **kitty-style windows, tabs and layouts:** `horizontal`, `fat`, `grid` and `stack`.
- **Agent mode.** Named workspaces, a sidebar showing which coding agents are working, waiting or done, alerts
  when one needs you, and a fuzzy palette (`cmd+k`) to jump to any pane.

## Install

purr runs on macOS 11 or later and builds from source with [Rust](https://rustup.rs):

```sh
git clone https://github.com/meeshh/purr.git
cd purr
./macos/bundle.sh install
```

This installs `/Applications/purr.app` and links the `purr` command into `~/.local/bin`.

## Getting around

| Keys | Action |
| --- | --- |
| `cmd+enter` | new window (split) |
| `cmd+t` | new tab |
| `ctrl+shift+l` | next layout |
| `cmd+k` | command palette |
| `cmd+shift+a` | toggle agent mode |
| `cmd+plus` / `cmd+minus` | font size |

Everything else, including the full shortcut list, agent mode, hooks and the CLI, is in [docs/usage.md](docs/usage.md).

```sh
purr agent on              # agent mode, inside purr
purr agent default on      # ...and every time purr starts
purr ws new api ~/code/api # a workspace for a project
purr hooks install claude  # exact agent states from Claude Code
```

## Development

```sh
cargo run      # dev build
cargo test     # tests
```

## License

[MIT](LICENSE) © 2026 Meeshh

<p align="center"><sub>Made with 🐾 by <a href="https://github.com/meeshh">Meeshh</a></sub></p>
