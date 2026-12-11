#!/bin/sh
# Builds purr.app in target/release. `./macos/bundle.sh install` also puts it in /Applications
# and drops the build copy, so Spotlight and Launchpad don't list purr twice.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
app=target/release/purr.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/purr "$app/Contents/MacOS/purr"
strip -x "$app/Contents/MacOS/purr"
cp macos/Info.plist "$app/Contents/Info.plist"
[ -f macos/purr.icns ] && cp macos/purr.icns "$app/Contents/Resources/purr.icns"
# A fixed identity keeps the designated requirement stable, so macOS privacy grants (Calendars…)
# survive rebuilds; ad hoc signing changes it every build. Falls back to ad hoc without the cert.
identity="${PURR_SIGN_IDENTITY:-purr Code Signing}"
if security find-identity -p codesigning | grep -q "\"$identity\""; then
  codesign --force --sign "$identity" "$app"
else
  echo "no \"$identity\" certificate, signing ad hoc (privacy grants reset on every build)"
  codesign --force --sign - "$app" >/dev/null 2>&1 || true
fi
echo "built $app"

[ "${1:-}" = install ] || exit 0
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
rm -rf /Applications/purr.app
cp -R "$app" /Applications/
"$lsregister" -u "$PWD/$app" >/dev/null 2>&1 || true
rm -rf "$app"
# Finder and the Dock cache icons by bundle; touching it makes them pick up a new one.
touch /Applications/purr.app
"$lsregister" -f /Applications/purr.app
# The `purr` command (agent mode, workspaces, hooks) is the app's own binary.
mkdir -p "$HOME/.local/bin"
ln -sf /Applications/purr.app/Contents/MacOS/purr "$HOME/.local/bin/purr"
echo "installed /Applications/purr.app (and ~/.local/bin/purr)"
