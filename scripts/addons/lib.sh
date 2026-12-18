# Shared helpers for the addon scripts. Sourced by scripts/addons.sh, never run on its own.
# shellcheck shell=sh

# The line purr puts above anything it adds to a shell's startup file, so it can be found (and removed) later.
PURR_MARK="# added by purr installer"

say() { printf '\033[1;32m==>\033[0m %s\n' "$*"; }
note() { printf '    %s\n' "$*"; }
warn() { printf '\033[1;33m  ! \033[0m%s\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

# Homebrew and cargo install outside the PATH a fresh shell may have.
for bindir in /opt/homebrew/bin /usr/local/bin "$HOME/.cargo/bin" "$HOME/.local/bin" "$HOME/go/bin"; do
  case ":$PATH:" in *":$bindir:"*) ;; *) [ -d "$bindir" ] && PATH="$PATH:$bindir" ;; esac
done

# ask "question" y|n: the answer as an exit status. Without a terminal, or with --yes, the default stands;
# an addon named in --addons is a yes.
ask() {
  if [ "${ADDONS_ASSUME:-}" = yes ]; then return 0; fi
  if [ "${ADDONS_INTERACTIVE:-0}" != 1 ]; then [ "$2" = y ]; return; fi
  if [ "$2" = y ]; then hint="[Y/n]"; else hint="[y/N]"; fi
  printf '\033[1m  ? \033[0m%s %s ' "$1" "$hint"
  read -r reply </dev/tty || reply=""
  case "$reply" in
    [Yy]*) return 0 ;;
    [Nn]*) return 1 ;;
    *) [ "$2" = y ] ;;
  esac
}

# The account's login shell, which is what purr runs, falling back to $SHELL.
login_shell() {
  if [ "$(os)" = Darwin ]; then
    shell=$(dscl . -read "/Users/$(id -un)" UserShell 2>/dev/null | sed 's/^UserShell: //')
  else
    shell=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7)
  fi
  [ -n "$shell" ] || shell="${SHELL:-}"
  basename "$shell"
}

os() { uname -s; }

# distro_install pkg: the command that installs a package with this system's package manager, or nothing.
distro_install() {
  if have apt-get; then echo "sudo apt install $1"
  elif have dnf; then echo "sudo dnf install $1"
  elif have pacman; then echo "sudo pacman -S $1"
  fi
}

# The startup file a shell reads in every interactive session, or nothing for shells purr doesn't know.
rc_file() {
  case "$1" in
    fish) printf '%s\n' "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish" ;;
    zsh) printf '%s\n' "${ZDOTDIR:-$HOME}/.zshrc" ;;
    bash) printf '%s\n' "$HOME/.bashrc" ;;
  esac
}

# add_to_rc file line: appends `line` under purr's mark. A symlinked file usually lives in a dotfiles repo (or
# a read-only nix store), so it is left alone and the line printed to add by hand.
add_to_rc() {
  if [ -L "$1" ]; then
    warn "$1 is a link (a dotfiles repo?), so purr leaves it alone. Add this line yourself:"
    note "$2"
    return 1
  fi
  mkdir -p "$(dirname "$1")"
  printf '\n%s\n%s\n' "$PURR_MARK" "$2" >>"$1"
  note "added to $1: $2"
}

# remove_from_rc file: drops each purr mark and the line under it.
remove_from_rc() {
  [ -f "$1" ] && [ ! -L "$1" ] || return 0
  tmp="$1.purr-tmp.$$"
  # A blank line is held back until the next line shows it isn't the one add_to_rc put above a mark.
  awk -v mark="$PURR_MARK" '
    skip { skip = 0; next }
    $0 == mark { blank = 0; skip = 1; next }
    blank { print ""; blank = 0 }
    $0 == "" { blank = 1; next }
    { print }
    END { if (blank) print "" }
  ' "$1" >"$tmp" &&
    cat "$tmp" >"$1"
  rm -f "$tmp"
}

# brew_or formula fallback-command…: installs with Homebrew when it's there, otherwise runs the fallback.
brew_or() {
  formula=$1
  shift
  if have brew; then
    brew install "$formula"
  elif [ $# -gt 0 ]; then
    "$@"
  else
    return 1
  fi
}
