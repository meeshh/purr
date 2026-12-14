#!/bin/sh
# Builds purr from source and installs it:
#   /Applications/purr.app   the app
#   ~/.local/bin/purr        the command line (agent mode, workspaces, hooks)
#
# Then it offers addons that go well with purr: FiraCode Nerd Font, zoxide, lazygit and agent hooks.
#
# Usage:
#   ./install.sh                      build and install, then ask about each addon
#   ./install.sh --yes                ...and set up every addon without asking
#   ./install.sh --addons zoxide,font ...and set up just these
#   ./install.sh --no-addons          ...and skip the addons
#   ./install.sh --uninstall          remove the app and the command (keeps your state, hooks and addons)
#
# Run outside a checkout (e.g. downloaded on its own), it clones the repository into a
# temporary folder first.
set -eu

repo_url="https://github.com/meeshh/purr.git"
app="/Applications/purr.app"
link="$HOME/.local/bin/purr"

say() { printf '\033[1;32m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

uninstall() {
  say "removing $app and $link"
  rm -rf "$app"
  if [ -L "$link" ]; then rm -f "$link"; fi
  say "done. Your settings stay in ~/Library/Application Support/purr;"
  say "agent hooks stay in ~/.claude/settings.json and ~/.codex/config.toml until you remove them."
  say "addons (zoxide, lazygit, the font) are yours to keep; only the shell lines purr added can go:"
  addons=$(cd "$(dirname "$0")" && pwd)/scripts/addons.sh
  if [ -x "$addons" ]; then "$addons" --uninstall; fi
}

addon_args=""
case "${1:-}" in
  --uninstall) uninstall; exit 0 ;;
  "") ;;
  --yes|--no-addons) addon_args=$1 ;;
  --addons) [ -n "${2:-}" ] || die "--addons needs a list, e.g. --addons zoxide,lazygit"; addon_args="--addons $2" ;;
  -h|--help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) die "unknown option: $1 (try --help)" ;;
esac

[ "$(uname -s)" = Darwin ] || die "purr runs on macOS only"
major=$(sw_vers -productVersion | cut -d. -f1)
[ "$major" -ge 11 ] || die "purr needs macOS 11 or later"

# rustup puts cargo in ~/.cargo/bin, which a fresh shell may not have on PATH yet.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null 2>&1 || die "Rust is not installed: get it from https://rustup.rs, then run this again"
command -v codesign >/dev/null 2>&1 || die "the Xcode command line tools are missing: run 'xcode-select --install'"

here=$(cd "$(dirname "$0")" && pwd)
if [ -f "$here/macos/bundle.sh" ] && [ -f "$here/Cargo.toml" ]; then
  src="$here"
else
  command -v git >/dev/null 2>&1 || die "git is needed to fetch the source"
  src=$(mktemp -d)
  trap 'rm -rf "$src"' EXIT
  say "cloning $repo_url"
  git clone --depth 1 "$repo_url" "$src"
fi

say "building purr (the first build takes a few minutes)"
"$src/macos/bundle.sh" install

case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) say "add ~/.local/bin to your PATH to use the purr command outside purr" ;;
esac
say "installed. Open purr from Launchpad or Spotlight."

# shellcheck disable=SC2086 # addon_args is one or two words on purpose
[ "$addon_args" = --no-addons ] || "$src/scripts/addons.sh" $addon_args
