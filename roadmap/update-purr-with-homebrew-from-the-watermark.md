---
title: Update purr with Homebrew from the watermark
status: planned
priority: medium
area: updates
origin: idea
summary: Replace the signed self-updater with a silent `brew upgrade` started from the top-right watermark. When an update exists, the logo and the label under it become bright and clickable, on top of the terminal text. macOS only for now.
tags: [updates, homebrew, macos, watermark]
created: 2026-12-18
updated: 2026-12-18
---

# Update purr with Homebrew from the watermark

## Why
The update link opens the GitHub release, or runs a self-updater that needs its own signing key and staging code. Brew already publishes the cask, so it should do the upgrade quietly. The version and the update should sit with the watermark, not take a row in the sidebar.

## Where it stands
- `release.yml:137` writes `Casks/purr.rb` (from `macos/cask.sh`) to `meeshh/homebrew-tap`. The cask has `auto_updates true`, so a plain `brew upgrade` skips it. It also has `uninstall quit: "dev.purr.terminal"`.
- `src/update/` has a GitHub check in `fetch.rs`/`release.rs`, the state machine in `machine.rs`/`mod.rs`, ed25519 checks in `verify.rs`, and staging, swap and relaunch in `install.rs`. `PUBLIC_KEY_HEX` and the `ed25519-dalek` dependency support it. So do `examples/sign_release.rs` and the `.sig` step in `release.yml` (`UPDATE_SIGNING_KEY`).
- `src/app/update.rs`: `LinkOnly` opens `release_url`. `Ready` asks through `confirm_restart` and then relaunches (`events.rs:86`).
- `src/window/update_footer.rs` draws the line under Sessions (agent mode only), using `footer_height`.
- `src/window/draw.rs:121` `draw_logo` draws the faint logo in the back layer, under the text. `config.rs:33-36` sets its size, inset and alpha.
- `roadmap/update-purr-from-the-sidebar.md` plans the self-updater this replaces.

## Plan
- [ ] `macos/cask.sh`: drop `auto_updates true`. Check whether `uninstall quit:` runs during `brew upgrade`. If it does, move it out of `uninstall` so an upgrade never quits purr.
- [ ] Delete the self-updater:
  - Delete `verify.rs`, the staging and swap code in `install.rs`, `examples/sign_release.rs`, `ed25519-dalek`, `PUBLIC_KEY_HEX`, `.sig` in `release.rs`, the `.sig` step in `release.yml`, and `PurrChannel` in `bundle.sh`.
  - Keep `fetch.rs`'s latest-release check and `update_check`.
- [ ] `src/update/brew.rs`:
  - `brew_install()` is true when `/opt/homebrew/Caskroom/purr` or `/usr/local/Caskroom/purr` exists, and finds `brew` next to it.
  - `spawn_upgrade()` runs `brew upgrade --cask --greedy purr` detached (`setsid`/`nohup`), logs to `Application Support/purr/update/brew.log`, and sends the exit status through `EventLoopProxy`.
- [ ] State machine: `Current → Available → Updating → Ready`, with `Failed` (click retries) and `LinkOnly` for non-brew installs. The pure logic is unit tested.
- [ ] `src/app/update.rs` clicks:
  - Brew `Available`: run the upgrade.
  - `LinkOnly`: open `release_url`.
  - `Ready`: `confirm_restart`, then relaunch with `open -n /Applications/purr.app` after this process exits.
- [ ] New `src/window/watermark.rs`:
  - Faint version label (`0.1.12`) under the logo, in the back layer.
  - While an update is pending (anything except `Current`), draw the logo and label in the overlay layer at full brightness. The label reads `Update to X` / `Updating…` / `Restart` / `Update failed`, on a small chip.
  - Logo and label share one hit rect that takes priority over the pane. When faint, no hit rect.
  - Move `draw_logo` here.
- [ ] Remove `update_footer.rs`'s sidebar line and `footer_height`. Move `busy_counts` somewhere it fits. Keep the palette entry.
- [ ] `docs/usage.md` § Updates. README: brew is the update path. CONTRIBUTING (Releasing): no signing key. Set the old roadmap item to `status: superseded`.

## Needs from you
- `HOMEBREW_TAP_TOKEN` set, so every release updates the tap.

## Done when
- A brew-installed older version shows the bright logo and `Update to X` over the pane text. A click shows `Updating…`, then `Restart`. Restarting launches the new version, faint again, with What's New.
- A failed brew run shows `Update failed`, `brew.log` has the output, and a click retries.
- A zip or source install shows `Update to X`, and clicking it opens the release page.
- While faint, a click on the logo reaches the terminal. `update_check = false` makes no network calls.
- `brew upgrade` never quits purr.
- `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`, `scripts/check-file-size.sh` pass.
