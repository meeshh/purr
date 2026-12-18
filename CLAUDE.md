# purr

A macOS terminal in Rust. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: its code health limits (70-line
functions, cognitive complexity 15, 4 arguments, 400-line files) are enforced by clippy and
`scripts/check-file-size.sh`, and `#[allow(...)]` for them isn't accepted. Restructure instead.

- Clippy runs only locally (`scripts/check.sh` and the pre-push hook), not in CI, so run `scripts/check.sh` before
  pushing; nothing after the push will catch a clippy failure.
- Checks: `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`,
  `scripts/check-file-size.sh`. CI builds with `RUSTFLAGS=-D warnings`, so a warning fails it.
- Don't `cargo run` or `./install.sh` from an automated session: purr is a GUI app, and a debug run reads and writes
  the real `~/Library/Application Support/purr/state.toml`. Test logic without a window, in unit tests.
- Every `unsafe` block gets a `// SAFETY:` comment. Terminal output is untrusted input.
- Update `docs/usage.md` when a shortcut, command or behaviour changes.
- Commits and PR titles are Conventional Commits (the PR title check enforces it; squash merges use the title).
- Don't edit `Cargo.toml`'s `version` in a feature change: releases bump it (see Releasing in CONTRIBUTING.md).
