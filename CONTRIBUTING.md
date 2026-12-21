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

Run the checks before you push:

```sh
scripts/check.sh
```

It runs `cargo fmt --check`, `cargo clippy --all-targets` with warnings as errors, `scripts/check-file-size.sh`,
`cargo test` and a build on the minimum Rust version. CI runs the same script without clippy (`--no-clippy`):
clippy runs only on your machine, so register the pre-push hook (steps at the top of `scripts/pre-push`) to have it
run before every push.

Branches of this repository (the maintainer's and Lisa's) skip that CI job: the checks run on the maintainer's
Mac before the push instead, through `scripts/pre-push` (registration steps at the top of that file). The hook checks the commit being pushed, in a temporary worktree, so a push from a checkout of another
branch checks what is pushed.

purr also builds on Linux (x86_64 and aarch64), and CI builds and tests it there on every pull request, this
repository's branches included. To run those checks yourself, from a Mac or Linux with Docker:

```sh
scripts/linux.sh                    # cargo fmt --check && cargo test --locked, on this machine's architecture
scripts/linux.sh --arch x86_64      # the other one, emulated (slower)
scripts/linux.sh -- cargo build     # any command, in the checkout
```

It runs them in the same Ubuntu 22.04 image CI uses ([ci/linux.Dockerfile](ci/linux.Dockerfile)), keeping cargo's
downloads and `target/` in Docker volumes between runs. To build on Linux directly instead, on Debian or Ubuntu
install the build dependencies first: `sudo apt-get install libfontconfig1-dev libfreetype6-dev libxkbcommon-dev
libwayland-dev libx11-dev pkg-config`.

- **Keep it small and focused.** One change per pull request, with tests for logic that can be tested without
  a window (parsing, state machines, layouts, encodings).
- **Document every `unsafe` block** with a `// SAFETY:` comment saying why it is sound. Clippy enforces this.
- **Treat terminal output as untrusted.** Anything a program prints (titles, OSC sequences, links, clipboard
  writes) can come from a file being viewed or a remote host. Don't let it run commands, open files or pose as
  purr.
- **Update the docs** in [docs/usage.md](docs/usage.md) when you change a shortcut, a command or a behaviour.

## CI runners

CI and releases run on GitHub's runners unless the repository has **self-hosted runners**: Macs that pick up the
jobs instead, so nothing waits for GitHub's queue. purr's own runners are on the maintainer's Mac. You don't need
any to contribute: pull requests from forks always run on GitHub's runners, so their code never runs on someone's
machine, and outside contributors' runs wait for the maintainer's approval.

To get the same in your fork (so your own pushes don't wait either), on a Mac with
[Docker Desktop](https://docs.docker.com/desktop/) and the GitHub CLI signed in (`gh auth login`):

```sh
scripts/runner.sh setup     # two runners in ~/actions-runners, started at login, and LOCAL_RUNNERS=true
scripts/runner.sh status    # what GitHub and this Mac say about them
scripts/runner.sh remove    # back to GitHub's runners
```

`setup` takes `--count N` for more or fewer runners (each runs one job at a time) and `--repo OWNER/NAME` when
origin isn't the repository you mean. Run it again any time: it updates the runners, re-registers any that GitHub
dropped (it does that to runners that stay offline too long) and starts them. Each runner has its own Rust
toolchain in its folder, so CI never changes yours.

How the workflows choose: with the repository variable `LOCAL_RUNNERS` set to `true` (which `setup` does), jobs
ask for a `[self-hosted, macOS]` runner; without it, for GitHub's. The Linux jobs run in Docker on the Mac
through `scripts/linux.sh`, x86_64 under emulation, in the same image either way.

Keep in mind:

- **The Mac has to be awake** and logged in. Jobs queue while it sleeps and start when it wakes; GitHub gives up
  on a job after 24 hours. `scripts/runner.sh setup` warns when the Mac sleeps on its own; `sudo pmset -c sleep 0`
  keeps it awake on power.
- **Docker Desktop has to be running** for the Linux jobs: turn on "Start Docker Desktop when you sign in" in its
  settings.
- Logs are in `~/Library/Logs/actions.runner.*`, and the Actions tab shows which runner took a job.

## Code health

purr follows rules modelled on [CodeScene](https://codescene.io)'s code health checks. They keep each piece small
enough to read in one go, and CI enforces them:

| Rule | Limit | Checked by |
| --- | --- | --- |
| Large method | 70 lines per function | clippy `too_many_lines` |
| Complex method, bumpy road | cognitive complexity of 15 | clippy `cognitive_complexity` |
| Deep nesting | 5 levels of blocks | clippy `excessive_nesting` |
| Too many arguments | 4, counting `self` | clippy `too_many_arguments` |
| Bool arguments and flags | 2 per function, 3 per struct | clippy `fn_params_excessive_bools`, `struct_excessive_bools` |
| Large file | 400 lines of code, not counting the test module | `scripts/check-file-size.sh` |

The limits live in [clippy.toml](clippy.toml). When you hit one, restructure rather than silence it:

- **A long or complex function:** pull out steps with names that say what they do, or turn an `if` chain into a
  table (see `bindings.rs`).
- **Too many arguments:** group the ones that travel together into a small struct (see `Painter` and `Text` in
  `window/draw.rs`).
- **A large file:** split it by concern into a module directory, as `app/`, `window/` and `macos/` are.

`#[allow(...)]` for these lints isn't accepted.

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
| `src/main.rs` | startup: the CLI, the shell, the event loop |
| `src/app/` | the app: its OS windows and saved state (`mod.rs`), event-loop callbacks (`events.rs`), and menu, palette and socket commands (`commands.rs`) |
| `src/window/` | one OS window: workspaces, tabs and panes, input, drawing (`draw.rs`, `cells.rs` with each pane's cached instances in `pane_cache.rs`, `chrome.rs`), the palette and agent alerts |
| `src/pane.rs` | a shell in a PTY, with alacritty's terminal state |
| `src/agents.rs` | spotting coding agents and tracking whether they're working, waiting or done |
| `src/cli.rs`, `src/cli_pane.rs`, `src/ipc.rs` | the `purr` command (`purr pane` in its own file) and the socket it talks to the running app over |
| `src/bindings.rs`, `src/input.rs` | shortcuts, and keys and mouse events as bytes for the terminal |
| `src/gpu.rs`, `src/glyphs.rs`, `src/shader.wgsl` | rendering with wgpu and CoreText glyphs |
| `src/stats.rs`, `scripts/bench.sh` | `PURR_STATS` frame timings and an output benchmark, for measuring the renderer |
| `src/macos/`, `src/menu.rs` | `AppKit`: blur and alerts, notifications (`notifications.rs`) and the menu bar (`menu_bar.rs`, built from `menu.rs`) |
| `src/config.rs` | the look: fonts, sizes and the Catppuccin Mocha colours |
| `src/git/` | running git and reading its output: status, branches, commits, partial patches, rebase todo edits |
| `src/gitview/` | the git view: sections, keys, dialogs and a worker thread, rendered as a frame of cells (`window/git_tab.rs` draws it) |
| `src/update/`, `src/whats_new.rs` | updating purr: checking for a release and upgrading through Homebrew; and the notice that offers the release notes after an update |
| `install.sh`, `scripts/addons.sh`, `scripts/addons/` | building and installing, and the optional addons (one file each) |
| `macos/` | the app bundle: `Info.plist`, entitlements, the icon, and the bundle, release and cask scripts |

## Releasing

From Lisa (the project's pipeline): press **Ship** on the board. Its Ship lane bumps the patch version in
`Cargo.toml` and `Cargo.lock` through a `chore(release)` pull request when the current version is already tagged,
creates the GitHub release (which creates the tag), then waits for the Release workflow below to add the build
and update the cask.

By hand:

1. Bump `version` in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, and merge that as
   `chore(release): 0.2.0`.
2. Tag the merge on `main` and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.

The [Release workflow](.github/workflows/release.yml) checks that the tag matches `Cargo.toml`, builds a universal
`purr.app` with `macos/release.sh`, publishes a GitHub release with generated notes (or adds the build to the release when one was made first), and writes the cask in
[meeshh/homebrew-tap](https://github.com/meeshh/homebrew-tap) with `macos/cask.sh`. Signing, notarization and the tap
update each run only when their secrets are set; the workflow file lists them. Once it succeeds, the
[Linux release workflow](.github/workflows/release-linux.yml) adds the Linux tarballs to the same release; it runs
apart, so a Linux failure never fails the macOS release, and it can be re-run or started by hand with the tag.
`macos/release.sh` also runs locally and leaves the zip in `dist/`.

### Code signing

purr updates through the Homebrew tap, so the `HOMEBREW_TAP_TOKEN` secret must be set, or the release never reaches
the tap. Set up code signing once:

1. Make a self-signed code-signing certificate in Keychain Access: Certificate Assistant → Create a Certificate, with
   identity type "Self Signed Root" and certificate type "Code Signing". Export it as a `.p12` with a password, then
   base64 it into the `MACOS_CERTIFICATE` secret (`base64 -i cert.p12`) and the password into
   `MACOS_CERTIFICATE_PASSWORD`. Keep using the same certificate: the signature on the app is part of its designated
   requirement, and macOS privacy grants (Calendars, Reminders…) follow that requirement across updates.

Release notes need no hand work. [PR labels](.github/workflows/pr-labels.yml) labels each pull request from its
title's type (`feat` → `enhancement`, `fix` → `bug`, `perf` → `performance`, `!` → `breaking change`, anything else
→ `internal`), and [`.github/release.yml`](.github/release.yml) groups the generated notes by those labels and leaves
`internal` pull requests out. Releases can be followed at <https://github.com/meeshh/purr/releases.atom>.

## Security

Please don't report security problems in a public issue. Use GitHub's
[private vulnerability reporting](https://github.com/meeshh/purr/security/advisories/new) instead.
