# Using purr

## Layouts

`horizontal`, `fat` and `grid` (what `ctrl+shift+l` cycles), plus `stack`. Zoom (`cmd+shift+enter`) is temporary: a zoomed tab is saved with its real layout. One window gets no border;
with several, the active one has a pale green border, the others grey (yellow after a bell), and their text is dimmed.

"Broadcast input to tab" (palette or View menu) sends what you type, paste or IME-commit in the focused window to every shell window in the tab. Git and commit-editor windows are skipped, each window gets keys encoded for its own mode, and a multi-line paste asks once. Receiving windows have peach borders and the tab bar shows `[broadcast]`. The same action, `esc` twice quickly (the second `esc` reaches only the focused window), or opening or closing a window in the tab turns it off.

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
| `cmd+shift+enter` | zoom the window to fill the tab; again restores the layout (the tab shows 🔍; a new or closed window unzooms) |
| `cmd+n` / `cmd+shift+w` / `cmd+q` | new OS window / close OS window / quit |
| `cmd+c` / `cmd+v` | copy / paste (bracketed when the program asks; otherwise a paste with line breaks asks first in a prompt in the window: `enter` pastes, `esc` cancels) |
| `cmd+plus` / `cmd+minus` / `cmd+0` | font size |
| `cmd+up/down`, `cmd+page up/down`, `cmd+home/end` | scrollback |
| `cmd+f` | search the scrollback: type to highlight, `enter` / `shift+enter` previous / next match, `cmd+r` regex, `cmd+i` case, `esc` closes and goes back to the bottom |
| `cmd+shift+up` / `cmd+shift+down` | jump to the previous / next prompt (needs shell integration; down past the last one goes to the bottom) |
| `cmd+shift+o` | select the output of the last command; `cmd+c` copies it |
| `cmd+shift+m`, `ctrl+shift+alt+m` | move the session to another workspace (agent mode) |
| `cmd+shift+x`, `ctrl+shift+alt+x` | detach the session to the Stray workspace (agent mode) |
| `cmd+shift+j`, `ctrl+shift+alt+j` | hide the session |
| `cmd+shift+u`, `ctrl+shift+alt+u` | show a hidden session |
| `cmd+k` | command palette (was: clear) |
| `cmd+shift+k` | clear the scrollback and screen |
| `cmd+shift+a` | toggle agent mode |
| `cmd+g` | the git view; again to go back (see [Git view](#git-view)) |
| `cmd+shift+1` / `cmd+shift+2` | focus the workspaces / sessions panel (agent mode) |
| `cmd+shift+0`, `esc` | back to the terminal from a panel |
| `ctrl+cmd+1..9` | go to workspace n (agent mode) |
| `ctrl+cmd+]` / `ctrl+cmd+[` | next / previous workspace (agent mode) |
| `ctrl+cmd+f` | fullscreen |
| ``ctrl+` `` | show / hide the Quick Terminal, from any app (macOS) |
| `cmd+w` | sends `ESC[87;5u` (from keymaps.conf) |
| `cmd+backspace` / `cmd+delete` | `^U` / `^K` |
| `cmd+left/right`, `opt+left/right` | line start/end, word back/forward |
| `shift+enter`, `opt+enter` | a new line in line editors such as Claude Code's (`CSI 13;2u` with the kitty keyboard protocol, otherwise `ESC CR`) |

Programs that ask for kitty keyboard flag 2 (report event types) also get repeat and release events for arrow, page,
function and editing keys and escape (`CSI 1;1:3 A` for the release of up); enter, tab, backspace and text keys
repeat as presses and send nothing on release. Other programs see no change.

**On Linux**, Hide minimizes the window and background blur is macOS only. Also, `cmd` becomes `ctrl+shift`, `cmd+shift` becomes `ctrl+shift+alt` and `ctrl+cmd` becomes `ctrl+alt`.
Close tab and move split forward / back are `ctrl+shift+alt+q` / `f` / `b`, because `ctrl+shift+q` and `ctrl+shift+f`
quit and search there. The `cmd` readline keys (`cmd+w`, `cmd+backspace` / `cmd+delete`, `cmd+left/right`), `cmd+h` and
`cmd+opt+page up/down` don't exist on Linux. Plain `ctrl` keys (`ctrl+c`, …) go to the shell.

The search is plain text, and case-insensitive unless the query has a capital letter. In the search bar, `cmd+r`
switches to a regular expression (a pattern that doesn't compile shows "bad pattern"), and `cmd+i` goes from that smart
case to matching case, to ignoring it, and back (`ctrl+shift+r` / `ctrl+shift+i` on Linux). The bar shows the options that are on and where you are among the
matches (`3/17`); a search stops counting at 10,000 matches.

Mouse: click to focus a window or tab, drag to select (double-click word, triple-click line,
shift to select inside mouse-aware programs), wheel scrolls, `cmd+click` (`ctrl+click` on Linux) opens a web or mail link in your browser, including OSC 8 links such as `ls --hyperlink` and URLs that wrap onto the next row, and it works in programs that use the mouse too (an agent, vim, htop). A local `file://` link opens in its default app, except that folders, executables and scripts or app files are revealed in Finder. The link under the mouse is underlined, and holding `cmd` over it shows a pointing hand.

Drag and drop: dropping files on a window types their paths into the pane you are typing in, each followed by a
space, with spaces and other characters the shell treats specially escaped by a backslash (as Terminal.app does). They
arrive as a paste, so Claude Code and other agents that look for pasted image paths attach a dropped image. A screenshot
dragged straight from macOS's floating thumbnail is copied to `$TMPDIR/purr-drops` first, since macOS deletes the
original soon after the drop.

**Reset Terminal** (Edit menu or the palette) turns off what a crashed or killed program left on: mouse
reporting (clicks typing `[<0;12;5M`), bracketed paste, application cursor keys, the
alternate screen, a hidden cursor, colours and the line-drawing charset. The shell keeps running and the text stays.
**Copy Scrollback** (Edit menu or the palette) copies everything the pane holds as text, and, when an agent's hook
reported its session, the palette offers to copy the session id.

Clipboard: programs can copy with OSC 52 (vim, tmux, ssh sessions), but only from the pane you are typing in,
and up to 4 MiB. They can never read the clipboard.

## Menu bar

purr has a full macOS menu bar. **purr** holds About, the agent mode, agent-mode-at-launch, sound, banner and
Secure Keyboard Entry switches (with checkmarks), Hide and Quit. **Shell** makes and closes windows, tabs, splits and workspaces, and moves, detaches, hides and shows sessions.
**Edit** has copy, paste, copy scrollback, clear and reset terminal. **View** has the palette, the shortcut list, the git view, the panels, layouts, Zoom Split, Broadcast Input to Tab, Toggle Quick Terminal, font size and
full screen. **Window** steps through tabs and workspaces and lists the open windows. **Help** has the shortcut list
and the project page, and **What's New in purr** opens the release notes. After an update, the first launch shows a
notice that opens the release notes: click it, press esc or wait for it to go away. A fresh install never shows it. Items show their shortcut only where the shortcut does exactly the same thing.

## Secure keyboard entry

purr turns on macOS secure input while the focused pane asks for a password (echo off, canonical mode, as `sudo`,
`ssh` and `gpg` set it). Other apps can't read your keystrokes then. A 🔒 shows at the bottom right while it is on.
It turns off when the prompt ends or purr loses focus. **purr > Secure Keyboard Entry** keeps it on whenever purr is
focused; the choice is saved.

## Quick Terminal

On macOS, ``ctrl+` `` from any app slides a borderless purr window down from under the menu bar, on the screen with
the mouse: full width, 40% of the height, on every Space and above other windows. With Reduce Motion on, it appears
instantly instead of sliding.

- The same key slides it back up, and so does clicking another app. The app you came from gets focus back when you
  hide it with the key.
- Its shell keeps running while it is hidden.
- It has one tab. Splits work. Agent mode doesn't apply to it, and it isn't restored on the next launch.
- Closing its last pane hides it; the next toggle gives you a fresh shell.
- purr has to be running. Closing the last normal window still quits purr, as does `cmd+q`.
- **View > Toggle Quick Terminal** and the palette do the same as the key.
- Change the key with `quick_terminal_key = "cmd+shift+space"` in `state.toml`, or turn the feature off with
  `quick_terminal = false`. Both are read at launch. A key that doesn't parse prints an error and leaves the
  Quick Terminal without a hotkey.
- The key is system-wide, so it no longer reaches the shell in purr (``ctrl+` `` is rarely used there).
- Linux has no quick terminal yet.

## Agent mode

Off by default, and purr then looks and behaves as before. Turn it on with `cmd+shift+a`, `purr agent on`, or the
palette (`cmd+k`); `purr agent default on` makes it the default at launch.

- **Workspaces.** Each window holds named workspaces, each with its own tabs and windows. `purr ws new <name> [dir]`
  (or "New workspace" in the palette) makes one; `ctrl+cmd+1..9` and `ctrl+cmd+]` / `[` switch. Closing a workspace
  or its last tab deletes it; closing an OS window parks its workspaces, and the palette offers "Reopen workspace <name>".
- **Agent worktrees.** "New agent workspace" in the palette asks for a branch name; `purr ws agent <branch> [--agent claude]`
  does the same from a shell inside purr. Either makes a git worktree for the branch of the repository you are in, at
  `<repo's parent>/worktrees/<repo>/<last part of the branch>`, never inside the repo. The branch starts from
  `origin/<default branch>` (fetched first, best effort) with no upstream, so a plain `git push` can't go to the default
  branch. A workspace opens in it and the agent's command (`claude` by default) is typed but not run. The sidebar shows
  a green "merged" note on the workspace once its branch has been merged into `origin/<default>` (or its upstream is
  gone, as after a squash merge and branch deletion on the remote). That is checked every 2 minutes, after a fetch.
  "Remove worktree" (palette, while the workspace is active) asks first if there are uncommitted changes or the branch
  isn't merged; then it closes the workspace and removes the folder and the branch. Worktrees are saved with their
  workspace, so they come back after a relaunch.
- **Sidebar.** Two framed panels on the left, on the terminal's background but a little more see-through
  (`SIDEBAR_OPACITY`, 0.80 against the terminal's 0.95). **[1] Workspaces** lists the window's
  workspaces (number, name, git branch, and a `●`: yellow when a pane is waiting for you, green when an agent finished
  and you haven't looked at it yet) with the active one's tabs
  nested under it. **[2] Sessions** lists the active workspace's panes with their tab and state, each running agent under
  the title it gave its terminal when that names its task (Claude Code's does), or else the agent's name, and how long
  it has been in its state (`waiting 12m`, `working 3m`, `done 1h`), with a `2 waiting · 3 working` summary on the
  panel's title line. Click to jump.
  Each workspace has a colour. A bar at the left of its rows (workspace, tabs, sessions) shows it at full strength for
  the active workspace and faint for the others, and the active tab and the frame of the pane you type into are in
  the active workspace's colour. Colours follow the workspace's position, so they shift when an earlier workspace closes. Other workspaces'
  sessions keep their `name:tab` prefix.
- **Panels, lazygit style.** Only the place the keyboard is gets a coloured frame: a panel (pale green) or a pane (the workspace's colour), never both.
  `cmd+shift+1` and `cmd+shift+2` put the keyboard in a panel, and `ctrl+shift+]` / `[` step through the panels and
  the panes as one ring (workspaces, sessions, pane 1, pane 2, …); in a panel the terminal's cursor goes hollow. In a panel: `j`/`k` or the arrows move, `enter` opens (a workspace, a tab or a
  session), `r` reviews a session's changes (see below), `m` moves a session and `h` hides or shows it, `1`/`2` and `tab` switch panels, `n` makes a workspace, `t` a tab, and `esc` (or `0`, `q`) goes back.
- **Moving and hiding sessions.** `cmd+shift+m` (or "Move session to workspace…") asks where the active session
  goes: another workspace of the window, **Stray**, or **New workspace…**. The pane moves to a new last tab there and
  its process keeps running. Moving a workspace's last pane closes that workspace. `cmd+shift+x` ("Detach session to
  Stray") moves it to Stray without asking; Stray is made on demand, and closes like any workspace once it is empty.
  Move and detach need agent mode.
  `cmd+shift+j` ("Hide session") takes the pane out of its tab without ending it: it is not drawn, but it keeps
  running, still alerts, and is saved, so it comes back hidden after a relaunch. `cmd+shift+u` ("Show hidden
  session…") brings it back, asking which when several are hidden; hide and show work with agent mode off too. A
  shown pane returns to its old tab at its old place; if that tab is gone it gets a new tab in the current
  workspace. The sessions panel lists hidden sessions as dimmed rows marked `hidden` (`hidden ●` when unseen): the
  active workspace's, and other workspaces' running agents. `enter` or a click shows one. In the panel, `m` moves the
  session under the cursor and `h` hides it, or shows it when it is hidden. The palette also lists hidden panes, marked "(hidden)".
- **Review changes.** purr notes the commit a folder is at when an agent starts in a pane. `r` on a session in the
  sessions panel, a click on its status (`working`, `done`, …) or "Review the session's changes" in the palette opens
  the [git view](#git-view) filtered to what changed since then, and `cmd+g` goes back to the session. The commit is
  remembered across restarts, and kept when the agent exits, so you can review after it finishes. Restarting an agent
  in the pane records a new one, except for the resume right after a relaunch. A pane outside a repository, or in one
  with no commits yet, has none; "Review changes" then opens the plain git view.
- **States.** `shell`, `working`, `waiting` (the agent wants input) and `done`, shown as `done ●` until you look at
  the pane (it's the active pane of the focused window). purr spots Claude Code, Codex, Gemini,
  OpenCode, Aider, Amp, Goose, Cursor Agent, Copilot and Qwen by their process. Without hooks, `working` turns into
  `done` after 3 s of quiet output; a bell or an OSC 9/777 notification means `waiting`.
  With Claude's hooks, a session that starts, is cleared (`/clear`), is interrupted, stops on an API error or sits idle
  at its prompt reads `done` without the `●` or an alert, and only a permission or question prompt reads `waiting`.
  Claude Code older than 2.1.335 doesn't report interrupts (it warns about the unknown `Interrupt` hook and skips it),
  so there an interrupted turn settles within a minute. A Gemini CLI session that starts also reads plain `done`.
- **Microphone.** A `☎` after a session's note in the sessions panel, and a `☎` badge on the pane's top border,
  mean a process in that pane (the shell or anything it started, such as Claude Code's `/voice`) has the microphone
  live. It clears about 3 s after the microphone stops. It needs macOS 14 or later; there is none on Linux. The first
  time a program in purr uses the microphone, macOS asks for microphone access for purr.
- **Alerts.** When a pane starts waiting or finishes and you aren't looking at it, purr plays a sound (Glass / Pop)
  and shows a banner titled with the agent (and workspace), with the pane's title below; clicking it jumps to the pane. `purr sound on|off` and `purr banner on|off` mute them.
  macOS asks for notification permission on the first banner (banners need the installed `purr.app`).
  On Linux, banners are desktop notifications (freedesktop, so any desktop with a notification server), and
  clicking one jumps to the pane. Sounds come from the freedesktop sound theme through `canberra-gtk-play` or
  `paplay`, and are silent if neither is installed.
  Any command that runs 10 s or more and ends in a pane you aren't looking at plays Pop (Basso if it failed) and
  shows "<command> finished" or "<command> failed" with the exit code, workspace and branch. This needs shell
  integration (re-source it after updating: it now also marks where the command line starts) and works without agent
  mode. Agents and full-screen programs are skipped; `purr sound` and `purr banner` apply.
- **Palette.** `cmd+k` searches sessions and commands together: every pane across windows (waiting ones first, longest-waiting first,
  fuzzy-matched on workspace, branch, agent, title and folder), then commands with their shortcut: go to a workspace
  or tab, new workspace or tab, splits, layouts, panels, font size, agent mode settings, reopening a workspace, forgetting saved scrollback, ….
  Start the query with `>` for commands only, or `?` (or "Show keyboard shortcuts") for every shortcut; enter runs it.
- **Hooks.** `purr hooks install claude`, `codex` and `gemini` add purr's hook to `~/.claude/settings.json`,
  `~/.codex/config.toml` and `~/.gemini/settings.json` (backups: `<file>.purr-bak-<time>`) for exact states and session ids.
- **Allow or deny from the banner.** With the Claude hooks installed, agent mode on and banners on, a Claude Code
  permission request in a pane you aren't looking at shows a banner with **Allow** and **Deny** buttons (the tool and
  its command, file or address below the agent's name). Allow or Deny answers Claude without opening purr. Looking at
  the pane, clicking the banner (which also jumps to the pane), dismissing it, or waiting 60 s leaves the decision to
  Claude, which then shows its usual prompt. A command too long to read in a banner gets **Deny** only: open purr to
  review it. Re-run `purr hooks install claude` once to add the `PermissionRequest`,
  `Interrupt` and `StopFailure` events to existing installs.
- **CLI.** Every pane gets `PURR_SOCKET` and `PURR_PANE`, so the `purr` command works inside purr. `./install.sh` puts it in
  `~/.local/bin` (a link to the app on macOS, the binary itself on Linux); outside purr everything but `purr agent on|off`, `purr ws new` and `purr ws agent` works.
- **Panes from the command line.** `purr pane` lets a script, or an agent in one pane, drive the others:
  - `purr pane list` prints one line per pane, tab-separated: id, workspace, tab number, state, agent (`-` for
    none), title and folder. `PURR_PANE` is the id of the pane you're in.
  - `purr pane read <id> [lines]` prints the pane's screen, or its last `lines` lines of scrollback and screen.
  - `purr pane send <id> [--enter] <text>…` types the text into the pane as a paste (bracketed when the program asked
    for it), then Return with `--enter`. `-` as the text reads it from stdin. With `--wait` it then waits until the
    agent has started on the text and stopped working, and prints the state it ended in (`done`, `waiting` or
    `shell`); an agent that hasn't started within 10 s is taken as it is.
  - `purr pane wait <id>` waits until the pane's agent isn't `working` and prints its state.
  `--timeout <seconds>` makes `send --wait` and `wait` give up (exit status 1). States come from agent mode's tracking,
  so outside agent mode only agents with purr's hooks report them. The socket only accepts your own user's programs.
- **State file.** `~/Library/Application Support/purr/state.toml` holds the settings and, in agent mode, the workspaces.
  On Linux: `$XDG_STATE_HOME/purr/state.toml` (default `~/.local/state/purr/`).
  On quit (`cmd+q`) it is saved with each workspace's window slot; on the next launch with agent mode as the default,
  purr reopens those windows with fresh shells in the saved folders and types `claude --resume <id>` (or the
  Codex / Gemini equivalent) without running it. With agent mode off, saved workspaces are ignored and left in the file.
  On quit, each pane's scrollback (the last 5,000 lines, colours kept, not full-screen apps) is saved under
  `scrollback/` next to it (files `0600`, folder `0700`). The next launch shows it dimmed above a
  "restored from …" divider and deletes the file. Closing a workspace deletes its files, and "Forget saved
  scrollback" in the palette deletes them all.

## Snippets

Saved commands and prompts, typed into the active pane from the palette (`cmd+k`, then the snippet's name). Each is
typed as a paste, and a snippet saved with `--run` also presses Return.

```sh
purr snippet add test --run cargo test --locked
purr snippet add review "Review the staged diff and list anything risky"
pbpaste | purr snippet add pr-template -     # the text from stdin
purr snippet list                            # name, runs or types, text
purr snippet rm test
```

They live in `~/Library/Application Support/purr/snippets.toml` (on Linux: `$XDG_CONFIG_HOME/purr/snippets.toml`, default
`~/.config/purr/`); adding one with an existing name replaces it. The
palette reads the file each time it opens, so a new snippet shows up straight away, and these commands work with or
without purr running.

## Git view

`cmd+g` (or "Git" in the palette or the View menu) opens purr's git view in a tab of its own, for the repository
the current pane is in. The git tab takes the keyboard, even from a sidebar panel. Press `cmd+g` again (or `q`) to go back to the pane you came
from, leaving the tab open; `cmd+shift+d` closes it, like any split, and takes you back there too. Each workspace keeps
one git tab, which isn't brought back after a restart. It refreshes itself every two seconds while it's on screen, so changes
made in an editor or a shell show up on their own.

It has lazygit's sections, drawn like purr's panels: a heading over each, hairlines between them, and the focused
section's heading and selection in purr's green. **[1] Status** (branch, ahead/behind, a rebase or merge in
progress), **[2] Files**, **[3] Local branches - Remotes**, **[4] Commits** and **[5] Stash** down the left, and the
big **[0]** view on the right showing the selected file's diff, commit, branch history or stash.

| Keys | Where | Action |
| --- | --- | --- |
| `1`-`5`, `h`/`l`, `tab` | everywhere | pick a section |
| `j`/`k`, arrows, `home`/`end` | everywhere | move |
| `J`/`K`, `page up`/`page down` | everywhere | scroll the [0] view |
| `f` / `p` / `P` | everywhere (`f` is fixup in commits) | fetch / pull / push (a rejected push offers force with lease) |
| `m` | everywhere | continue, abort or skip a rebase, merge, cherry-pick or revert that stopped |
| `ctrl+r` | everywhere | refresh now |
| `F` | everywhere, while reviewing a session | show everything again |
| `?` | everywhere | every key |
| `space` / `a` | files | stage or unstage the file / everything |
| `enter` | files | stage single lines: `j`/`k` move, `space` stages the line (or the `v` range), `a` the hunk, `tab` switches to the staged side to unstage, `esc` goes back |
| `` ` `` | files | switch between the tree and the flat list |
| `enter` / `space` / `d` | files, on a folder | collapse or open it / stage or unstage everything in it / `d` asks you to discard file by file |
| `c` / `C` | files | commit what's staged in a dialog / in your `$EDITOR` (a `git commit` tab opens; it closes when the commit is done) |
| `A` | files | add what's staged to the last commit |
| `d` / `s` | files | discard the file's changes (asks first) / stash everything |
| `enter` | files, on a conflicted file | resolve its conflicts one by one (see below) |
| `/` | files, branches, commits, stash | search the list; `enter` keeps it, then `n` / `N` step through the matches and `esc` clears it |
| `space` / `n` | branches | check out / new branch from here |
| `d` / `R` | branches | delete (asks, and offers a force delete if unmerged) / rename |
| `M` / `r` | branches | merge into the current branch / rebase the current branch onto it |
| `[` / `]` | branches | local / remote branches (checking out `origin/x` makes a local `x`) |
| `r` | commits | reword: the commit message dialog, filled in with the subject and body |
| `s` / `f` / `d` | commits | squash / fix up into the commit below, drop (each asks first) |
| `ctrl+j` / `ctrl+k` | commits | move the commit down (older) / up (newer) |
| `A` / `t` | commits | add what's staged to this commit / revert it |
| `space` / `g` / `d` | stash | apply / pop / drop |

**Reviewing a session.** Opened through "Review changes" (see [Agent mode](#agent-mode)), the view is filtered to what
changed since the session started: the headings read `[1] Status · since <hash>` and `[4] Commits since <hash>`, [4]
lists only the commits after that one, and [1] shows the whole diff since it (commits and uncommitted changes), not the
history graph. Files, branches and stash are unchanged, and staging, committing and discarding work as usual. `F`
shows everything again. Agents sharing one working tree (the same folder) can't be told apart: their uncommitted changes
show up together. Give each its own worktree ("New agent workspace") to keep them apart.

**Mouse.** Click a row in a section to select it, or a changed line in the [0] view to start staging there (among
conflicts, to pick one). The wheel scrolls the [0] view, and moves the selection in a section.

**File tree.** [2] groups files under folders (folders first, a chain of single-child folders as `a/b/`), red while
anything in the folder isn't staged and green once it is. The [0] view shows the diffs of everything under the selected
folder. `` ` `` goes back to the flat list.

**Search.** `/` starts a search in the focused list: type, and the selection jumps to the first row containing the text
(ignoring case) at or after where you were, wrapping around. `enter` keeps it (`n` / `N` next and previous, `esc`
clears), `esc` while typing puts the selection back.

**Commit message.** `c` (and `r` on a commit) opens a dialog with a subject and a body. `enter` in the subject commits,
`enter` in the body adds a line, `tab` (or the arrows) switches between them, `ctrl+s` commits from either, `ctrl+u`
clears the field and `esc` cancels. The subject can't be empty. `C` runs `git commit` in a tab of its own instead, with
your editor; a failed commit waits for `enter` so you can read why.

**Conflicts.** `enter` on a conflicted file shows the file with its conflicts coloured (ours green, theirs blue) and
the selected one highlighted. `j`/`k` move between them, `o` keeps ours, `t` keeps theirs, `b` keeps both. `O` / `T` take
one side for the whole file (asks first). When none are left the file is staged; `m` then continues the merge or rebase.

History edits run `git rebase -i --autostash` with purr itself as the sequence editor (`purr rebase-todo`), so no
editor opens. They refuse to rewrite across merge commits; run `git rebase -i` yourself for those. Confirmations warn when a commit
is already pushed. git runs with prompts turned off, so a push that needs a password fails with git's message instead
of hanging; use an SSH agent or a credential helper.

## Addons

`./install.sh` ends by offering tools that go well with purr. Each is optional and stays its own tool: purr only
installs it (with Homebrew, or cargo or Go without it) and never manages it afterwards. On Linux, the font goes to
`~/.local/share/fonts/purr` (it needs `curl`, `tar` and `fc-cache`), and zoxide is installed with cargo; without cargo,
purr prints your distro's package command instead.

| Addon | What purr does |
| --- | --- |
| `font` | installs FiraCode Nerd Font, the font purr draws with |
| `zoxide` | installs zoxide and, if you say yes, adds its one `zoxide init` line to your login shell's startup file (fish, zsh or bash), under a `# added by purr installer` comment |
| `shell-integration` | for zsh and bash, copies the OSC 133 snippet to `~/.config/purr` and adds a line to your startup file that sources it (fish 4 needs nothing); only needed for shells purr doesn't start (ssh, tmux) |
| `hooks` | runs `purr hooks install` for Claude Code, Codex and Gemini CLI, if they're installed |

Addons already set up are skipped: zoxide counts as set up when your startup file already has a `zoxide init` line,
yours or purr's. A startup file that is a symlink (a dotfiles repo, home-manager) is never edited; purr prints the
line to add instead. The shell is your account's login shell, the one purr runs, not `$SHELL`.

Run `scripts/addons.sh` any time to add what you skipped; `--list` shows the state of each, `--yes` sets up
everything, and `--addons zoxide,font` just those. Without a terminal it changes nothing unless given `--yes` or
`--addons`. `./install.sh --uninstall` leaves the addons installed and only offers to remove the lines purr added (and deletes the copied shell-integration snippets).

## Shell integration

purr understands the OSC 133 prompt marks a shell can print. With them, `cmd+shift+up` / `down` jump between prompts,
`cmd+shift+o` selects one command's output, and a red mark in the left margin shows a prompt whose command failed.

fish 4 prints the marks out of the box. purr loads its integration into every zsh and bash pane it starts, without
editing your startup files:

- zsh: through a temporary `ZDOTDIR` that is put back before your `.zshenv` loads.
- bash: through `--posix` and `ENV`, which load your usual startup files and then the snippet. Marks need bash 4.4 or newer.

To turn it off, set `shell_integration = false` in `state.toml` (in `~/Library/Application Support/purr/` on macOS, `$XDG_STATE_HOME/purr/` on Linux, default `~/.local/state/purr/`).

The `shell-integration` addon (`scripts/addons.sh --addons shell-integration`) is still for shells purr doesn't start,
such as over ssh or in tmux: it copies the snippet to `~/.config/purr/shell-integration.zsh` (or `.bash`) and adds one
line to your startup file that sources it.

Marks are kept for the scrollback and cleared by `cmd+shift+k`, by `clear` and when the window's width in columns
changes. Programs on the alternate screen (vim, less) don't get marks, and the jump and select shortcuts do nothing there.

## Kitty graphics

purr shows inline images sent with the kitty graphics protocol (`kitten icat`, `chafa -f kitty`, `timg -pk` and the
like): PNG (`f=100`) and raw RGB or RGBA (`f=24`, `f=32`, with `s` and `v`), optionally zlib-compressed (`o=z`),
sent directly (`t=d`, in chunks with `m=1`) or by file (`t=f`). Query (`a=q`), transmit (`a=t`), display (`a=p`,
`a=T`) and delete (`a=d`) work, with image and placement ids, a source rectangle (`x`, `y`, `w`, `h`), a size in
cells (`c`, `r`), a pixel offset (`X`, `Y`) and `C=1` to leave the cursor where it is. Images are drawn under the text,
and the cursor moves past them as the protocol says.

- `t=f` reads absolute paths to local regular files only. `t=t` and `t=s` (temporary files, shared memory) are not
  supported and answer `EINVAL`.
- Caps: 64 MiB per transfer, 8192 pixels per side, 128 MiB per decoded image, 256 MiB and 1000 images per pane, and
  4096 placements. Past the quota the oldest images go first.
- Images are cleared by `clear` and `cmd+shift+k`, scroll away with the scrollback, and are dropped when the window's
  width in columns changes. An image shown on the alternate screen is gone when the program leaves it.
- Unicode placeholders, animation and relative placements are not supported.

## Environment

Every pane's shell gets `TERM_PROGRAM=purr` and `TERM_PROGRAM_VERSION` (so tools and prompts can tell they run in
purr, whatever terminal launched the app), `COLORTERM=truecolor`, and `FORCE_HYPERLINK=1`, since purr opens OSC 8
links. Panes also get `PURR_SOCKET` and `PURR_PANE` for the `purr` command (see [Agent mode](#agent-mode)).

purr draws block elements (`▀ ▄ █ ▌ ░`, quadrants and eighths) itself, filling the whole cell, so the QR codes that
tools like `npx expo start` print have no gaps between rows and a phone camera can read them. Sixel images aren't
supported; purr shows images sent with the [kitty graphics protocol](#kitty-graphics).

purr draws a cell's whole grapheme cluster: combining accents sit over their letter, and on macOS emoji joined to
the character before them (skin tones, keycaps, the variation selector) are drawn as one glyph. A ZWJ sequence
like 👩‍💻 and a flag still show as separate emoji, because the terminal grid puts each emoji in its own cell. On
Linux, emoji sequences show their first code point for now.

On macOS purr draws the font's ligatures (FiraCode's `->`, `=>`, `!=`, `>=`, `::`, `|>`) for runs of punctuation
with the same style and colour. The cell under the cursor and the edges of a selection or search match split a
ligature, so you see its characters. `ligatures = false` in `state.toml` turns them off from the next launch. Linux
draws the characters separately for now.

## Updates

purr checks for a newer release at launch and then once a day, by the clock, so a night the Mac spends asleep
counts. A release is offered only once its build for your platform is attached to it (a release is published a few
minutes before its build). The version sits faint under the logo in the top-right
corner. When an update is pending, the logo lights up over the text with a label:

- `Update to 0.2.0`: a Homebrew install runs `brew upgrade --cask purr` in the background; other installs open the
  release page.
- `Updating…`: brew is working; nothing to click.
- `Restart`: click to restart now. purr asks first and says what a restart closes (every shell, and the programs and
  agents running in them).
- `Update failed`: the details are in `~/Library/Application Support/purr/update/brew.log`; click to retry.

On Linux packages show the package manager's text instead (purr never updates itself there).

The command palette has the same entries (`Update purr to 0.2.0`, `Restart to update purr`, `Retry the purr update`)
whenever there is something to do, so it works outside agent mode too.

Clicks pass through the faint logo: only the label, once it lights up, takes a click.

To turn the daily check off, set `update_check = false` in `state.toml` (in `~/Library/Application Support/purr/` on macOS, `$XDG_STATE_HOME/purr/` on Linux, default `~/.local/state/purr/`).

## Debugging

`PURR_SNAPSHOT=/path/frame.bmp` saves each rendered frame. `PURR_STATS=1` writes frame timings to stderr once a second while
purr draws (`PURR_STATS=/path/stats.log` appends them to a file): frames drawn, the time to build and to submit
them (average/most), how many panes were drawn again and how many reused from the last frame, and the time from a
key press to the next frame. A pane is drawn again only when its output changed or the window got an event, so
output streaming in one pane leaves the others alone. `scripts/bench.sh` (run in a pane) prints plain, coloured
and Unicode output and reports how fast the terminal took it. Debug builds also take
`PURR_DEMO="new_window,new_tab,next_layout,git"` and `PURR_DEMO_TYPE="ls"` to set up a scene without a keyboard.
