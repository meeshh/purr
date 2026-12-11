# Using purr

## Layouts

`horizontal`, `fat` and `grid` (what `ctrl+shift+l` cycles), plus `stack`. One window gets no border;
with several, the active one has a pale green border, the others grey (yellow after a bell), and their text is dimmed.

## Shortcuts

| Keys | Action |
| --- | --- |
| `cmd+enter`, `ctrl+shift+enter` | new window (pane), in the current directory |
| `cmd+shift+d`, `ctrl+shift+w` | close window |
| `ctrl+shift+]` / `ctrl+shift+[` | next / previous window (and sidebar panel, in agent mode) |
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
| `cmd+c` / `cmd+v` | copy / paste (bracketed when the program asks; otherwise a paste with line breaks asks first) |
| `cmd+plus` / `cmd+minus` / `cmd+0` | font size |
| `cmd+up/down`, `cmd+page up/down`, `cmd+home/end` | scrollback |
| `cmd+k` | command palette (was: clear) |
| `cmd+shift+k` | clear the scrollback and screen |
| `cmd+shift+a` | toggle agent mode |
| `cmd+shift+1` / `cmd+shift+2` | focus the workspaces / sessions panel (agent mode) |
| `cmd+shift+0`, `esc` | back to the terminal from a panel |
| `ctrl+cmd+1..9` | go to workspace n (agent mode) |
| `ctrl+cmd+]` / `ctrl+cmd+[` | next / previous workspace (agent mode) |
| `ctrl+cmd+f` | fullscreen |
| `cmd+w` | sends `ESC[87;5u` (from keymaps.conf) |
| `cmd+backspace` / `cmd+delete` | `^U` / `^K` |
| `cmd+left/right`, `opt+left/right` | line start/end, word back/forward |

Mouse: click to focus a window or tab, drag to select (double-click word, triple-click line,
shift to select inside mouse-aware programs), wheel scrolls, `cmd+click` opens a web or mail link.

Clipboard: programs can copy with OSC 52 (vim, tmux, ssh sessions), but only from the pane you are typing in,
and up to 4 MiB. They can never read the clipboard.

## Menu bar

purr has a full macOS menu bar. **purr** holds About, the agent mode, agent-mode-at-launch, sound and banner
switches (with checkmarks), Hide and Quit. **Shell** makes and closes windows, tabs, splits and workspaces.
**Edit** has copy, paste and clear. **View** has the palette, the shortcut list, the panels, layouts, font size and
full screen. **Window** steps through tabs and workspaces and lists the open windows. **Help** has the shortcut list
and the project page. Items show their shortcut only where the shortcut does exactly the same thing.

## Agent mode

Off by default, and purr then looks and behaves as before. Turn it on with `cmd+shift+a`, `purr agent on`, or the
palette (`cmd+k`); `purr agent default on` makes it the default at launch.

- **Workspaces.** Each window holds named workspaces, each with its own tabs and windows. `purr ws new <name> [dir]`
  (or "New workspace" in the palette) makes one; `ctrl+cmd+1..9` and `ctrl+cmd+]` / `[` switch. Closing a workspace
  or its last tab deletes it; closing an OS window parks its workspaces, and the palette offers "Reopen workspace <name>".
- **Sidebar.** Two framed panels on the left, on the terminal's background but a little more see-through
  (`SIDEBAR_OPACITY`, 0.80 against the terminal's 0.95). **[1] Workspaces** lists the window's
  workspaces (number, name, git branch, and a yellow `●` when a pane is waiting for you) with the active one's tabs
  nested under it. **[2] Sessions** lists the active workspace's panes with their tab and state. Click to jump.
- **Panels, lazygit style.** Only the place the keyboard is gets a pale green frame: a panel or a pane, never both.
  `cmd+shift+1` and `cmd+shift+2` put the keyboard in a panel, and `ctrl+shift+]` / `[` step through the panels and
  the panes as one ring (workspaces, sessions, pane 1, pane 2, …); in a panel the terminal's cursor goes hollow. In a panel: `j`/`k` or the arrows move, `enter` opens (a workspace, a tab or a
  session), `1`/`2` and `tab` switch panels, `n` makes a workspace, `t` a tab, and `esc` (or `0`, `q`) goes back.
- **States.** `shell`, `working`, `waiting` (the agent wants input) and `done`. purr spots Claude Code, Codex, Gemini,
  OpenCode, Aider, Amp, Goose, Cursor Agent, Copilot and Qwen by their process. Without hooks, `working` turns into
  `done` after 3 s of quiet output; a bell or an OSC 9/777 notification means `waiting`.
- **Alerts.** When a pane starts waiting or finishes and you aren't looking at it, purr plays a sound (Glass / Pop)
  and shows a banner titled with the agent (and workspace), with the pane's title below; clicking it jumps to the pane. `purr sound on|off` and `purr banner on|off` mute them.
  macOS asks for notification permission on the first banner (banners need the installed `purr.app`).
- **Palette.** `cmd+k` searches sessions and commands together: every pane across windows (waiting ones first,
  fuzzy-matched on workspace, branch, agent, title and folder), then commands with their shortcut: go to a workspace
  or tab, new workspace or tab, splits, layouts, panels, font size, agent mode settings, reopening a workspace, ….
  Start the query with `>` for commands only, or `?` (or "Show keyboard shortcuts") for every shortcut; enter runs it.
- **Hooks.** `purr hooks install claude` and `purr hooks install codex` add purr's hook to `~/.claude/settings.json`
  and `~/.codex/config.toml` (backups: `<file>.purr-bak-<time>`) for exact states and session ids. Gemini isn't supported yet.
- **CLI.** Every pane gets `PURR_SOCKET` and `PURR_PANE`, so the `purr` command works inside purr. `./macos/bundle.sh install` links it into
  `~/.local/bin`; outside purr everything but `purr agent on|off` and `purr ws new` works.
- **State file.** `~/Library/Application Support/purr/state.toml` holds the settings and, in agent mode, the workspaces.
  On quit (`cmd+q`) it is saved with each workspace's window slot; on the next launch with agent mode as the default,
  purr reopens those windows with fresh shells in the saved folders and types `claude --resume <id>` (or the
  Codex / Gemini equivalent) without running it. With agent mode off, saved workspaces are ignored and left in the file.

## Debugging

`PURR_SNAPSHOT=/path/frame.bmp` saves each rendered frame. Debug builds also take
`PURR_DEMO="new_window,new_tab,next_layout"` and `PURR_DEMO_TYPE="ls"` to set up a scene without a keyboard.
