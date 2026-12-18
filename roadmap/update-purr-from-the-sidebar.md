---
title: Update purr from the sidebar
status: superseded
priority: medium
area: sidebar
origin: idea
summary: Show purr's version under the Sessions panel, offer new releases there, and install them on restart or on the next quit. Updates are checked with a free ed25519 signature, and purr always asks before interrupting work.
tags: [sidebar, updates, release, macos]
created: 2026-12-17
updated: 2026-12-18
---

# Update purr from the sidebar

## Why
I should see which version I'm running and when a newer one exists, and install it with one click. A restart kills every shell and agent, so purr must ask first. If I say later, the update installs when I quit. No paid Apple Developer account.

## Where it stands
- `src/whats_new.rs`: `VERSION`, `release_url()`, a version parser, and the What's New notice after an update (`src/app/mod.rs:44`).
- `src/window/chrome.rs:107` `draw_sidebar` / `:92` `sidebar_boxes()` draw the Sessions panel. `chrome.rs` is ~260 lines.
- `src/macos/mod.rs:135` `ask()` is a modal confirm. There's no HTTP client and no quit confirmation.
- `macos/bundle.sh` signs ad hoc unless the keychain has an identity, and always passes `--timestamp`. `release.yml` imports `MACOS_CERTIFICATE` when set. Installs come from the release zip, the Homebrew cask (`macos/cask.sh`), or a source build with `install.sh`.

## Plan
- [ ] `examples/sign_release.rs` with two modes: `keygen` makes an ed25519 key pair, `sign <zip>` writes `<zip>.sig` using `UPDATE_SIGNING_KEY`. Add `ed25519-dalek` to `[dependencies]`.
- [ ] `release.yml`: sign the zip and upload `purr.zip.sig` when the secret is set. `bundle.sh`: write `PurrChannel` (`release` from `release.sh`, `source` from `install.sh`) into `Info.plist`, and skip `--timestamp` for a self-signed identity. `cask.sh`: `auto_updates true`.
- [ ] New `src/update/`: a background `/usr/bin/curl` check of the GitHub latest-release API at launch and every 24h, results sent through `EventLoopProxy`. Config key `update_check` turns it off.
- [ ] State machine `Current → Available → Downloading → Ready`, plus `LinkOnly` (source build, no `.sig`, or `/Applications` not writable). Pure logic, unit tested.
- [ ] Download into `Application Support/purr/update/`, check the signature before unpacking, `ditto -x -k`, check the staged version. On any failure, delete the staging folder.
- [ ] Sidebar footer in its own file, with a `SidebarHit::Update`: `purr 0.1.9` / `Update to X` / `Downloading X…` / `Restart to update`. In `LinkOnly` the link opens `release_url`.
- [ ] Clicking `Restart to update` calls `macos::ask`, counting panes with a foreground process other than the shell, and agents. **Restart** swaps and relaunches with a detached `sh` that waits for the pid, then runs `open`. **Later** keeps the footer.
- [ ] On any exit with `Ready`: if the staged version is still newer, swap `/Applications/purr.app`, and roll back if that fails. At launch, delete stale staging.
- [ ] Tests: state transitions, signature good/tampered/wrong key/missing, API parsing, the stale-staging rule. Update `docs/usage.md` and CONTRIBUTING.md (Releasing).

## Needs from you
- An ed25519 key pair (`cargo run --example sign_release -- keygen`): the private key goes in the `UPDATE_SIGNING_KEY` secret, the public key goes into the code.
- A self-signed code-signing certificate from Keychain Access, exported to the `MACOS_CERTIFICATE` / `MACOS_CERTIFICATE_PASSWORD` secrets.

## Open questions
- Hard-code `meeshh/purr` and the zip asset name in one constant, or derive them from `menu::WEBSITE`? Leaning toward one constant.

## Done when
- An older release build shows `Update to X`. Clicking downloads and stages it, and the footer reads `Restart to update`.
- **Later**, quit, launch: the new version runs and shows What's New. **Restart** relaunches into it, and the prompt counts running processes correctly.
- A tampered zip never gets staged. Source builds and a read-only `/Applications` only link. `update_check = false` makes no network calls.
- `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`, `scripts/check-file-size.sh` pass.
