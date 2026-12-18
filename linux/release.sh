#!/bin/bash
# Builds the Linux release tarball: dist/purr-$PURR_VERSION-linux-<arch>.tar.gz and its .sha256.
#   PURR_VERSION=x.y.z   required
#   TARGET=triple        the Rust target (default: this machine's)
# The last line printed is the tarball's path.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${PURR_VERSION:?set PURR_VERSION, e.g. PURR_VERSION=0.2.0}"
TARGET="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
case "$TARGET" in
  x86_64-*) arch=x86_64 ;;
  aarch64-*) arch=aarch64 ;;
  *) echo "unsupported target: $TARGET" >&2; exit 1 ;;
esac

cargo build --release --locked --target "$TARGET"
bin="target/$TARGET/release/purr"
strip "$bin"

name="purr-$PURR_VERSION-linux-$arch"
stage="dist/$name"
rm -rf "$stage" "dist/$name.tar.gz" "dist/$name.tar.gz.sha256"
mkdir -p "$stage/shell-integration"
cp "$bin" "$stage/purr"
sed 's|@EXEC@|purr|' linux/purr.desktop >"$stage/purr.desktop"
cp macos/icon.svg "$stage/purr.svg"
cp scripts/shell-integration/purr.bash scripts/shell-integration/purr.zsh "$stage/shell-integration/"
cp LICENSE "$stage/"

tar -C dist -czf "dist/$name.tar.gz" "$name"
(cd dist && sha256sum "$name.tar.gz" >"$name.tar.gz.sha256")
echo "dist/$name.tar.gz"
