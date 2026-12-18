#!/bin/sh
# Builds purr and installs it for the current user on Linux:
#   ~/.local/bin/purr                                      the binary (also the command line)
#   ~/.local/share/applications/purr.desktop               the launcher entry
#   ~/.local/share/icons/hicolor/scalable/apps/purr.svg    its icon
#
#   ./linux/install.sh install     build and install
#   ./linux/install.sh --uninstall remove the three files
#
#   PURR_BIN=path   install this binary instead of building one
set -eu
cd "$(dirname "$0")/.."

bin_dst="$HOME/.local/bin/purr"
desktop_dst="$HOME/.local/share/applications/purr.desktop"
icon_dst="$HOME/.local/share/icons/hicolor/scalable/apps/purr.svg"

have() { command -v "$1" >/dev/null 2>&1; }

if [ "${1:-}" = --uninstall ]; then
  rm -f "$bin_dst" "$desktop_dst" "$icon_dst"
  echo "removed $bin_dst, $desktop_dst and $icon_dst"
  exit 0
fi
[ "${1:-}" = install ] || { echo "usage: $0 install | --uninstall" >&2; exit 2; }

# Which package manager to suggest: from /etc/os-release, else whatever is installed.
distro_family() {
  ids=""
  if [ -r /etc/os-release ]; then
    ids=$(. /etc/os-release && echo "${ID:-} ${ID_LIKE:-}")
  fi
  for id in $ids; do
    case "$id" in
      debian | ubuntu) echo apt; return ;;
      fedora | rhel | centos) echo dnf; return ;;
      arch) echo pacman; return ;;
    esac
  done
  for pm in apt-get dnf pacman; do
    if have "$pm"; then
      case "$pm" in apt-get) echo apt ;; *) echo "$pm" ;; esac
      return
    fi
  done
}

check_deps() {
  missing=""
  for tool in cargo cc pkg-config; do
    have "$tool" || missing="$missing $tool"
  done
  if have pkg-config && ! pkg-config --exists fontconfig freetype2; then
    missing="$missing fontconfig-dev freetype-dev"
  fi
  [ -n "$missing" ] || return 0
  echo "error: missing:$missing" >&2
  [ "${missing#* cargo}" != "$missing" ] && echo "Rust comes from https://rustup.rs" >&2
  case "$(distro_family)" in
    apt) echo "  sudo apt install build-essential pkg-config libfontconfig1-dev libfreetype6-dev" >&2 ;;
    dnf) echo "  sudo dnf install gcc pkgconf-pkg-config fontconfig-devel freetype-devel" >&2 ;;
    pacman) echo "  sudo pacman -S --needed base-devel pkgconf fontconfig freetype2" >&2 ;;
    *)
      echo "  apt:    sudo apt install build-essential pkg-config libfontconfig1-dev libfreetype6-dev" >&2
      echo "  dnf:    sudo dnf install gcc pkgconf-pkg-config fontconfig-devel freetype-devel" >&2
      echo "  pacman: sudo pacman -S --needed base-devel pkgconf fontconfig freetype2" >&2
      ;;
  esac
  exit 1
}

if [ -z "${PURR_BIN:-}" ]; then
  check_deps
  cargo build --release
  bin=target/release/purr
else
  bin="$PURR_BIN"
fi

install -Dm755 "$bin" "$bin_dst"
strip "$bin_dst" || true
mkdir -p "$(dirname "$desktop_dst")"
sed "s|@EXEC@|$bin_dst|" linux/purr.desktop >"$desktop_dst"
install -Dm644 macos/icon.svg "$icon_dst"
if have update-desktop-database; then update-desktop-database "$HOME/.local/share/applications" || true; fi
if have gtk-update-icon-cache; then gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" || true; fi
echo "installed $bin_dst"
