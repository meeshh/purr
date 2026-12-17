#!/bin/sh
# Builds a universal (Apple silicon + Intel) purr.app and zips it for a GitHub release:
#   dist/purr-<version>-macos-universal.zip
#
# Signing and notarization are used when their environment is set, and skipped otherwise
# (the app is then signed ad hoc, and Gatekeeper quarantines it on other Macs):
#   PURR_SIGN_IDENTITY   "Developer ID Application: Name (TEAMID)", already in a keychain
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD
#                        an Apple ID, its team and an app-specific password, for notarytool
#
# Prints the zip's path on the last line.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }

# Match LSMinimumSystemVersion in Info.plist.
export MACOSX_DEPLOYMENT_TARGET=11.0
targets="aarch64-apple-darwin x86_64-apple-darwin"
for target in $targets; do
  rustup target add "$target" >/dev/null
  cargo build --release --locked --target "$target"
done
lipo -create -output target/release/purr-universal \
  target/aarch64-apple-darwin/release/purr target/x86_64-apple-darwin/release/purr

PURR_BIN=target/release/purr-universal PURR_VERSION="$version" PURR_CHANNEL=release macos/bundle.sh
app=target/release/purr.app

mkdir -p dist
zip="dist/purr-$version-macos-universal.zip"
rm -f "$zip"
if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ]; then
  echo "notarizing"
  ditto -c -k --keepParent "$app" "$zip"
  xcrun notarytool submit "$zip" --wait \
    --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD"
  xcrun stapler staple "$app"
  rm -f "$zip"
else
  echo "no Apple credentials, not notarizing"
fi
# ditto keeps the bundle's symlinks, extended attributes and stapled ticket; zip(1) can lose them.
ditto -c -k --keepParent "$app" "$zip"
echo "$zip"
