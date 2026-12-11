# purr

A small GPU terminal for macOS, modelled on a kitty setup: Catppuccin Mocha, FiraCode Nerd Font Mono 14,
0.95 opacity with blur, no title bar, a slanted powerline tab bar, and kitty's windows, tabs and layouts.

Terminal emulation and the PTY come from `alacritty_terminal`; rendering is wgpu (Metal) with CoreText glyphs.

## Build and install

```sh
./macos/bundle.sh            # → target/release/purr.app
./macos/bundle.sh install    # → /Applications/purr.app (icon: macos/icon.svg → purr.icns)
```

`cargo run` for a dev build, `cargo test` for the tests.

## Layouts

`horizontal`, `fat` and `grid` (what `ctrl+shift+l` cycles), plus `stack`. One window gets no border;
with several, the active one has a magenta border, the others grey (yellow after a bell), and their text is dimmed.

## Shortcuts

| Keys | Action |
| --- | --- |
| `cmd+enter`, `ctrl+shift+enter` | new window (pane), in the current directory |
| `cmd+shift+d`, `ctrl+shift+w` | close window |
| `ctrl+shift+]` / `ctrl+shift+[` | next / previous window |
| `cmd+1..9`, `ctrl+shift+1..9` | go to window n |
| `ctrl+shift+f` / `ctrl+shift+b` / ``ctrl+shift+` `` | move window forward / back / to the top |
| `cmd+t`, `ctrl+shift+t` | new tab |
| `ctrl+shift+q` | close tab |
| `cmd+shift+]`, `ctrl+shift+right`, `ctrl+tab` | next tab |
| `cmd+shift+[`, `ctrl+shift+left`, `ctrl+shift+tab` | previous tab |
| `ctrl+shift+.` / `ctrl+shift+,` | move tab forward / back |
| `ctrl+shift+l` | next layout |
| `cmd+shift+h` / `cmd+shift+s` | horizontal / stack layout |
| `cmd+n` / `cmd+shift+w` / `cmd+q` | new OS window / close OS window / quit |
| `cmd+c` / `cmd+v` | copy / paste (bracketed when the program asks) |
| `cmd+plus` / `cmd+minus` / `cmd+0` | font size |
| `cmd+up/down`, `cmd+page up/down`, `cmd+home/end` | scrollback |
| `cmd+k` | command palette (was: clear) |
| `cmd+shift+k` | clear the scrollback and screen |
| `cmd+shift+a` | toggle agent mode |
| `ctrl+cmd+1..9` | go to workspace n (agent mode) |
| `ctrl+cmd+]` / `ctrl+cmd+[` | next / previous workspace (agent mode) |
| `ctrl+cmd+f` | fullscreen |
| `cmd+w` | sends `ESC[87;5u` (from keymaps.conf) |
| `cmd+backspace` / `cmd+delete` | `^U` / `^K` |
| `cmd+left/right`, `opt+left/right` | line start/end, word back/forward |

Mouse: click to focus a window or tab, drag to select (double-click word, triple-click line,
shift to select inside mouse-aware programs), wheel scrolls, `cmd+click` opens a URL.

## Agent mode

Off by default, and purr then looks and behaves as before. Turn it on with `cmd+shift+a`, `purr agent on`, or the
palette (`cmd+k`, then type `>`); `purr agent default on` makes it the default at launch.

- **Workspaces.** Each window holds named workspaces, each with its own tabs and windows. `purr ws new <name> [dir]`
  (or "New workspace" in the palette) makes one; `ctrl+cmd+1..9` and `ctrl+cmd+]` / `[` switch. Closing a workspace
  or its last tab deletes it; closing an OS window parks its workspaces, and the palette offers "Reopen workspace <name>".
- **Sidebar.** A 30-column strip on the left: the window's workspaces (number, name, git branch, and a yellow `●`
  when a pane is waiting for you), and below them the panes of the active workspace with their state. Click to jump.
- **States.** `shell`, `working`, `waiting` (the agent wants input) and `done`. purr spots Claude Code, Codex, Gemini,
  OpenCode, Aider, Amp, Goose, Cursor Agent, Copilot and Qwen by their process. Without hooks, `working` turns into
  `done` after 3 s of quiet output; a bell or an OSC 9/777 notification means `waiting`.
- **Alerts.** When a pane starts waiting or finishes and you aren't looking at it, purr plays a sound (Glass / Pop)
  and shows a banner; clicking the banner jumps to the pane. `purr sound on|off` and `purr banner on|off` mute them.
  macOS asks for notification permission on the first banner (banners need the installed `purr.app`).
- **Palette.** `cmd+k` lists every pane across windows, waiting ones first, fuzzy-matched on workspace, branch,
  agent, title and folder. Enter jumps there. Start the query with `>` for actions (toggle agent mode, mute sounds,
  reopen a workspace, …).
- **Hooks.** `purr hooks install claude` and `purr hooks install codex` add purr's hook to `~/.claude/settings.json`
  and `~/.codex/config.toml` (backups: `<file>.purr-bak`) for exact states and session ids. Gemini isn't supported yet.
- **CLI.** Every pane gets `PURR_SOCKET` and `PURR_PANE`, so the `purr` command works inside purr. Put it on your PATH with
  `ln -s /Applications/purr.app/Contents/MacOS/purr ~/.local/bin/purr`.
- **State file.** `~/Library/Application Support/purr/state.toml` holds the settings and, in agent mode, the workspaces.
  On quit (`cmd+q`) it is saved with each workspace's window slot; on the next launch with agent mode as the default,
  purr reopens those windows with fresh shells in the saved folders and types `claude --resume <id>` (or the
  Codex / Gemini equivalent) without running it. With agent mode off, saved workspaces are ignored and left in the file.

## Debugging

`PURR_SNAPSHOT=/path/frame.bmp` saves each rendered frame. Debug builds also take
`PURR_DEMO="new_window,new_tab,next_layout"` and `PURR_DEMO_TYPE="ls"` to set up a scene without a keyboard.
