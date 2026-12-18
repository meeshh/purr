#!/bin/sh
# The checks CI runs on a pull request: formatting, clippy (warnings are errors), file size, tests and a build
# on the minimum Rust version (Cargo.toml's rust-version, which the README promises). CI and the pre-push hook
# both run this file, so they can't drift apart.
#
# Usage: scripts/check.sh
set -eu
cd "$(dirname "$0")/.."
export RUSTFLAGS="${RUSTFLAGS:--D warnings}"

cargo fmt --check
cargo clippy --all-targets --locked
scripts/check-file-size.sh
cargo test --locked

msrv=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
rustup toolchain install "$msrv" --profile minimal
cargo "+$msrv" check --locked
