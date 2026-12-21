# Addon: shell integration. Copies a small snippet that makes zsh or bash mark prompts and commands (OSC 133),
# and adds one line to the shell's startup file to load it. fish 4 does this on its own.
# shellcheck shell=sh

shell_integration_title="shell integration"
shell_integration_about="lets purr jump between prompts and show which commands failed in shells purr doesn't start (ssh, tmux); purr's own zsh and bash panes get it automatically"

# $dir is scripts/addons, set by addons.sh.
shell_integration_src="$dir/../shell-integration"
shell_integration_dest="$HOME/.config/purr"

shell_integration_line() {
  printf '[ -r "$HOME/.config/purr/shell-integration.%s" ] && . "$HOME/.config/purr/shell-integration.%s"' "$1" "$1"
}

shell_integration_configured() {
  rc=$(rc_file "$1")
  [ -n "$rc" ] && grep -qsF "purr/shell-integration.$1" "$rc"
}

shell_integration_status() {
  shell=$(login_shell)
  case "$shell" in
    fish) echo "fish 4 does this itself"; return 0 ;;
    zsh | bash) ;;
    *) echo "purr can't set up $shell for you"; return 0 ;;
  esac
  if shell_integration_configured "$shell"; then echo "set up in $shell"; return 0; fi
  echo "not set up in $shell (purr's own panes have it anyway)"
  return 1
}

shell_integration_apply() {
  shell=$(login_shell)
  case "$shell" in
    zsh | bash) ;;
    *) note "Nothing to do for $shell."; return 0 ;;
  esac
  rc=$(rc_file "$shell")
  line=$(shell_integration_line "$shell")
  note "Setting up for $shell (your login shell). This copies a snippet to ~/.config/purr and adds one line to $rc:"
  note "  $line"
  ask "Add it?" y || { note "Skipped."; return 0; }
  mkdir -p "$shell_integration_dest"
  cp "$shell_integration_src/purr.$shell" "$shell_integration_dest/shell-integration.$shell"
  shell_integration_configured "$shell" && return 0
  add_to_rc "$rc" "$line" || true
  zoxide_bash_profile_hint "$shell"
}

# On uninstall: the rc lines go with the other addons' (see zoxide_unapply); this removes the copied snippets.
shell_integration_unapply() {
  rm -f "$shell_integration_dest"/shell-integration.*
}
