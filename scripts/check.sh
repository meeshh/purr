#!/bin/sh
# The checks: formatting, clippy (warnings are errors), file size, tests and a build on the minimum Rust version
# (Cargo.toml's rust-version, which the README promises). CI and the pre-push hook both run this file, so they
# can't drift apart. Clippy runs only on developers' machines, through the pre-push hook: CI passes --no-clippy.
#
# Usage: scripts/check.sh [--no-clippy]
set -eu
clippy=true
[ "${1:-}" = "--no-clippy" ] && clippy=false
cd "$(dirname "$0")/.."
export RUSTFLAGS="${RUSTFLAGS:--D warnings}"

cargo fmt --check
if [ "$clippy" = true ]; then cargo clippy --all-targets --locked; fi
scripts/check-file-size.sh
cargo test --locked

msrv=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
rustup toolchain install "$msrv" --profile minimal
cargo "+$msrv" check --locked
