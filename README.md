<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo-light.svg" alt="purr" width="272">
  </picture>
</p>

<p align="center">
  A small, fast GPU terminal for macOS and Linux, with kitty's tabs, windows and layouts<br>
  and an agent mode for Claude Code, Codex and friends.
</p>

<p align="center">
  <img src="assets/agent-mode.png" alt="purr in agent mode: workspaces and their branches on the left, every agent session with its state below, and a Claude Code session next to a shell" width="900">
</p>

---

## Why purr

purr started as my own terminal setup turned into an app. For years I ran [kitty](https://sw.kovidgoyal.net/kitty/)
with a carefully tuned config and [lazygit](https://github.com/jesseduffield/lazygit) for git. More recently I took up
[herdr](https://github.com/herdrdev/herdr) on its own, for the way it keeps coding agents in workspaces and sessions.
purr puts all of that into one native macOS and Linux app that works straight away, with no config file to copy around:

- **From my kitty config:** the layouts, the shortcuts, the slanted powerline tab bar, the translucent blurred
  window and Catppuccin Mocha.
- **From lazygit:** framed, numbered side panels you can drive from the keyboard.
- **From herdr:** workspaces and sessions for coding agents, seeing at a glance which agent is working, which one
  needs you, and getting a nudge when one does.

## Features

- **Fast.** wgpu on Metal, CoreText glyphs, and [alacritty](https://github.com/alacritty/alacritty)'s terminal core.
- **Good-looking out of the box.** Catppuccin Mocha, FiraCode Nerd Font, a translucent blurred window with no
  title bar, and a slanted powerline tab bar. No config file.
- **kitty-style windows, tabs and layouts:** `horizontal`, `fat`, `grid` and `stack`.
- **Agent mode.** Named workspaces with their own tabs, lazygit-style sidebar panels showing which coding agents
  are working, waiting or done, alerts when one needs you, and a palette (`cmd+k`) for every session and command.
- **A git view of its own.** `cmd+g` opens lazygit-style sections (files, branches, commits, stash and a diff) drawn
  like the rest of purr, with hairlines between them. Stage hunks or single lines, commit, push and pull, and reword,
  squash, fix up, drop or move commits, all from the keyboard.
- **Prompt marks.** With shell integration (built into fish 4, an addon for zsh and bash), jump between prompts, select a
  command's output, and see failed commands marked in the margin.
- **At home on macOS.** A full menu bar, with agent mode and its settings a click away.
- **Updates itself.** purr checks for a new release once a day, downloads it when you click, checks its signature
  and installs it when you restart or quit. After an update it offers the release notes.
- **Careful with what programs print.** Clipboard reads are refused, pastes can't break out of bracketed paste,
  and links only open web and mail addresses.

## Installation

purr runs on macOS 11 or later, on Apple silicon and Intel, and on Linux (see [Linux](#linux)). Homebrew is macOS only.

### Homebrew

```sh
brew trust --cask meeshh/tap/purr   # Homebrew 7 loads casks from other taps only once trusted
brew install --cask meeshh/tap/purr
```

This installs `purr.app` and the `purr` command. purr updates itself (see [Updates](docs/usage.md#updates)), and
`brew upgrade --cask purr` works too.

### Download

Each [release](https://github.com/meeshh/purr/releases) has a universal `purr-<version>-macos-universal.zip`. Unzip it
and move `purr.app` to `/Applications`. Until releases are notarized, macOS will refuse to open a downloaded copy the
first time; allow it under System Settings → Privacy & Security, or run
`xattr -dr com.apple.quarantine /Applications/purr.app`.

### From source

You need [Rust](https://rustup.rs) 1.88 or newer and the Xcode command line tools (`xcode-select --install`).

```sh
git clone https://github.com/meeshh/purr.git
cd purr
./install.sh
```

`install.sh` checks what it needs, builds a release, and installs:

- `/Applications/purr.app`, which you can open from Launchpad or Spotlight
- the `purr` command at `~/.local/bin/purr` (add `~/.local/bin` to your `PATH` if it isn't there yet)

Then it offers a few addons, each optional and each still its own tool afterwards: FiraCode Nerd Font (the font
purr draws with), [zoxide](https://github.com/ajeetdsouza/zoxide) (set up for your shell if you say yes) and agent hooks for Claude Code and Codex.
`./install.sh --yes` takes them all, `--no-addons` none, and `scripts/addons.sh` adds them later. With Homebrew or a
download, `purr hooks install claude` (or `codex`) sets up the hooks, and `scripts/addons.sh` from a checkout offers
the rest.

Run `./install.sh` again to update after a `git pull`. `./install.sh --uninstall` removes the app and the command.
It leaves your settings in `~/Library/Application Support/purr`, any agent hooks and the addons in place.

### Linux

purr needs a Wayland or X11 session with a GPU driver for Vulkan or OpenGL, on x86_64 or aarch64.

**Download.** Each release has `purr-<version>-linux-x86_64.tar.gz` and `purr-<version>-linux-aarch64.tar.gz`
(with a `.sha256` each). Unpack one and put the files in place:

```sh
tar xzf purr-<version>-linux-x86_64.tar.gz && cd purr-<version>-linux-x86_64
install -Dm755 purr ~/.local/bin/purr
sed "s|^Exec=.*|Exec=$HOME/.local/bin/purr|" purr.desktop > ~/.local/share/applications/purr.desktop
install -Dm644 purr.svg ~/.local/share/icons/hicolor/scalable/apps/purr.svg
```

**Flatpak.** Each release has `purr-<version>-x86_64.flatpak` and `purr-<version>-aarch64.flatpak` (with a `.sha256`
each). Install one with `flatpak install --user purr-<version>-<arch>.flatpak` and start it from your launcher or with
`flatpak run io.github.meeshh.purr`. Flathub soon. Updates come through `flatpak update`; purr doesn't update itself
there. The shell runs on the host, with a few limits: see [Limits in Flatpak](docs/usage.md#limits-in-flatpak).

**From source.** You need [Rust](https://rustup.rs) 1.88 or newer, a C compiler, `pkg-config`, and the fontconfig and
FreeType development files:

```sh
sudo apt install build-essential pkg-config libfontconfig1-dev libfreetype6-dev    # Debian, Ubuntu
sudo dnf install gcc pkgconf-pkg-config fontconfig-devel freetype-devel            # Fedora
sudo pacman -S --needed base-devel pkgconf fontconfig freetype2                    # Arch
```

Then `./install.sh` installs `~/.local/bin/purr`, `~/.local/share/applications/purr.desktop` and
`~/.local/share/icons/hicolor/scalable/apps/purr.svg`, so purr shows up in your app launcher, and offers the addons.
`./install.sh --uninstall` removes those three files and leaves your settings in `~/.local/state/purr` and
`~/.config/purr`. purr doesn't update itself on Linux: it shows a link to the new release instead.

## Getting around

| Keys | Action |
| --- | --- |
| `cmd+enter` | new window (split) |
| `cmd+t` | new tab |
| `ctrl+shift+l` | next layout |
| `cmd+k` | palette: sessions and commands (`?` lists every shortcut) |
| `cmd+g` | the git view (again to go back) |
| `cmd+shift+a` | toggle agent mode |
| `cmd+shift+1` / `2` | focus the workspaces / sessions panel |
| `cmd+plus` / `cmd+minus` | font size |

Everything else, including the full shortcut list, agent mode, hooks and the CLI, is in [docs/usage.md](docs/usage.md).

```sh
purr agent on              # agent mode, inside purr
purr agent default on      # ...and every time purr starts
purr ws new api ~/code/api # a workspace for a project
purr hooks install claude  # exact agent states from Claude Code
```

## Contributing

Bug reports, ideas and pull requests are welcome. For anything bigger than a fix, please open an issue first so
we can agree on the shape of it.

```sh
cargo run                                   # a debug build
cargo fmt --check                           # formatting
cargo clippy --all-targets -- -D warnings   # lints
cargo test                                  # tests
scripts/check-file-size.sh                  # no file over 400 lines of code
```

[CONTRIBUTING.md](CONTRIBUTING.md) covers the setup, the checks CI runs, the code-health rules, commit messages and a
map of the code.
Please report security issues privately, as described in [SECURITY.md](SECURITY.md).

## Credits

purr stands on [alacritty_terminal](https://github.com/alacritty/alacritty) for terminal emulation,
[wgpu](https://wgpu.rs) and [winit](https://github.com/rust-windowing/winit) for drawing and windows, and
[Catppuccin](https://catppuccin.com) for its colours. Its look and feel owe everything to
[kitty](https://sw.kovidgoyal.net/kitty/), [lazygit](https://github.com/jesseduffield/lazygit) and
[herdr](https://github.com/herdrdev/herdr).

## License

[MIT](LICENSE) © 2026 Meeshh

<p align="center"><sub>Made with 🐾 by <a href="https://github.com/meeshh">Meeshh</a></sub></p>
