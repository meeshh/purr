# Addon: zoxide, a smarter cd. purr only installs it and, if asked, adds its one line to the shell's startup
# file; zoxide stays an ordinary tool of its own.
# shellcheck shell=sh

zoxide_title="zoxide"
zoxide_about="a smarter cd: z foo jumps to the folder you use most that matches foo"

zoxide_init_line() {
  case "$1" in
    fish) echo 'zoxide init fish | source' ;;
    *) echo "eval \"\$(zoxide init $1)\"" ;;
  esac
}

# Whether the shell already starts zoxide, by purr's line or the user's own.
zoxide_configured() {
  rc=$(rc_file "$1")
  [ -n "$rc" ] || return 1
  grep -qs 'zoxide init' "$rc" && return 0
  [ "$1" = fish ] && grep -rqs 'zoxide init' "$(dirname "$rc")/conf.d"
}

zoxide_status() {
  shell=$(login_shell)
  if ! have zoxide; then echo "not installed"; return 1; fi
  case "$shell" in
    fish | zsh | bash) ;;
    *) echo "installed (purr can't set up $shell for you)"; return 0 ;;
  esac
  if zoxide_configured "$shell"; then echo "installed, set up in $shell"; return 0; fi
  echo "installed, not set up in $shell yet"
  return 1
}

zoxide_install() {
  if have brew; then
    brew install zoxide
  elif have cargo; then
    cargo install zoxide --locked
  elif [ "$(os)" = Linux ]; then
    cmd=$(distro_install zoxide)
    warn "cargo isn't here${cmd:+, so install zoxide with your package manager: $cmd}"
    note "or see https://github.com/ajeetdsouza/zoxide#installation"
    return 1
  else
    warn "neither Homebrew nor cargo is here: see https://github.com/ajeetdsouza/zoxide#installation"
    return 1
  fi
}

zoxide_apply() {
  if ! have zoxide; then
    ask "Install zoxide?" y || return 0
    zoxide_install || return 0
  fi
  shell=$(login_shell)
  rc=$(rc_file "$shell")
  line=$(zoxide_init_line "$shell")
  if [ -z "$rc" ]; then
    note "purr doesn't know how $shell starts up. See https://github.com/ajeetdsouza/zoxide#installation"
    return 0
  fi
  zoxide_configured "$shell" && return 0
  note "Setting up for $shell (your login shell). This adds one line to $rc:"
  note "  $line"
  if ask "Add it?" y; then
    add_to_rc "$rc" "$line" || true
    zoxide_bash_profile_hint "$shell"
  else
    note "Skipped. Add the line yourself whenever you like."
  fi
}

# Terminals on macOS open login shells, and bash reads ~/.bash_profile then, not ~/.bashrc.
zoxide_bash_profile_hint() {
  [ "$1" = bash ] && [ "$(os)" = Darwin ] || return 0
  grep -qs 'bashrc' "$HOME/.bash_profile" && return 0
  warn "bash login shells read ~/.bash_profile, which doesn't load ~/.bashrc. Add this to ~/.bash_profile:"
  note '[ -f ~/.bashrc ] && . ~/.bashrc'
}

# On uninstall: zoxide stays (it's yours now); only the lines purr added can go. remove_from_rc drops every purr
# line in a file, zoxide's and shell integration's alike, so this asks once for all of them.
zoxide_unapply() {
  for shell in fish zsh bash; do
    rc=$(rc_file "$shell")
    grep -qsF "$PURR_MARK" "$rc" || continue
    if ask "Remove the lines purr added to $rc?" n; then
      remove_from_rc "$rc"
      note "removed from $rc"
    fi
  done
}
