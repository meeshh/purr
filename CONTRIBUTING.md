# Contributing to purr

Thanks for wanting to help. purr is a small project with a strong opinion about how it looks and behaves, so
it's worth opening an issue to talk about a feature before you build it. Bug fixes and small improvements can
go straight to a pull request.

## Getting set up

You need macOS 11 or later, [Rust](https://rustup.rs) 1.88 or newer and the Xcode command line tools
(`xcode-select --install`).

```sh
git clone https://github.com/meeshh/purr.git
cd purr
cargo run            # a debug build, straight from the source
./install.sh         # build purr.app and install it, as a user would
```

A plain `cargo run` binary has no app bundle, so macOS won't show its banners. Use `./install.sh` to try
notifications.

Debug builds understand a few environment variables that help with testing without a keyboard; see
[Debugging](docs/usage.md#debugging). A debug run reads and writes the real
`~/Library/Application Support/purr/state.toml`. To keep your own workspaces safe, run it with a throwaway
`HOME`: `HOME=$(mktemp -d) cargo run`.

## Before you open a pull request

CI runs these checks, and so should you:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- **Keep it small and focused.** One change per pull request, with tests for logic that can be tested without
  a window (parsing, state machines, layouts, encodings).
- **Document every `unsafe` block** with a `// SAFETY:` comment saying why it is sound. Clippy enforces this.
- **Treat terminal output as untrusted.** Anything a program prints (titles, OSC sequences, links, clipboard
  writes) can come from a file being viewed or a remote host. Don't let it run commands, open files or pose as
  purr.
- **Update the docs** in [docs/usage.md](docs/usage.md) when you change a shortcut, a command or a behaviour.

## Commit messages

Commits and pull request titles follow [Conventional Commits](https://www.conventionalcommits.org):
`type(optional-scope): summary`, in the imperative mood and without a trailing period. Use one of `feat`, `fix`,
`chore`, `docs`, `refactor`, `perf`, `test`, `build`, `ci`, `style` or `revert`. Mark breaking changes with `!`
after the type and a `BREAKING CHANGE:` footer.

```
fix: keep the cursor visible after a resize
feat(palette): search sessions by git branch
```

## Code layout

| Path | What lives there |
| --- | --- |
| `src/main.rs` | the app: windows, events, the control socket's commands, saving state |
| `src/window/` | one OS window: tabs, panes, layouts, input, the sidebar, the palette and drawing |
| `src/pane.rs` | a shell in a PTY, with alacritty's terminal state |
| `src/agents.rs` | spotting coding agents and tracking whether they're working, waiting or done |
| `src/cli.rs`, `src/ipc.rs` | the `purr` command and the socket it talks to the running app over |
| `src/bindings.rs`, `src/input.rs` | shortcuts, and keys and mouse events as bytes for the terminal |
| `src/gpu.rs`, `src/glyphs.rs`, `src/shader.wgsl` | rendering with wgpu and CoreText glyphs |
| `src/macos.rs`, `src/menu.rs` | `AppKit`: blur, alerts, notifications and the menu bar |
| `src/config.rs` | the look: fonts, sizes and the Catppuccin Mocha colours |

## Security

Please don't report security problems in a public issue. Use GitHub's
[private vulnerability reporting](https://github.com/meeshh/purr/security/advisories/new) instead.
