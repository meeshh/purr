# Security policy

purr is a terminal, so it handles untrusted input all day: whatever programs, files and remote hosts print.
Problems where that output can run commands, read or change the clipboard, open files or apps, or reach the
control socket are the kind I most want to hear about.

## Reporting a vulnerability

Please don't open a public issue. Report it privately through GitHub's
[private vulnerability reporting](https://github.com/meeshh/purr/security/advisories/new), with the steps to
reproduce it and the purr version (`purr --version`).

You'll get a reply within a week. Once a fix is out, the advisory is published with credit to you, unless you'd
rather stay anonymous.

## Secure keyboard entry

purr turns on macOS secure input while the focused pane asks for a password (echo off, canonical mode, as with
`sudo`, `ssh` and `gpg`), and shows a 🔒 at the bottom right. It turns off when the prompt ends or purr loses focus.
The **Secure Keyboard Entry** menu item keeps it on whenever purr is focused. While it is on, other apps can't read
keystrokes through event taps. If purr exits, macOS clears it.

## Supported versions

Only the latest release and the `main` branch get security fixes.

## Data purr stores

- `state.toml` (`~/Library/Application Support/purr/`, mode `0600`) holds your settings and, in agent mode, the
  saved workspaces: folders, branches and agent session ids.
- In agent mode, quitting also saves each pane's last 5,000 lines of output to `scrollback/` next to it (files `0600`,
  folder `0700`). That text can contain secrets that were printed to the terminal. It is skipped for apps on the
  alternate screen (editors, `less`, and so on). On the next launch it is replayed with only colours and text
  styles kept, so it can't run anything, then deleted.
- To delete it: close the workspace, run "Forget saved scrollback" from the command palette, or remove the
  `scrollback/` folder.
