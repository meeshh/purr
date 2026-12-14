#!/bin/sh
# purr's addons: tools that go well with purr, each optional and each still its own tool afterwards.
# install.sh runs this after a build; run it on its own any time to add what you skipped.
#
# Usage:
#   scripts/addons.sh                       ask about each addon that isn't set up yet
#   scripts/addons.sh --yes                 set up every addon without asking
#   scripts/addons.sh --addons zoxide,font  set up just these, without asking
#   scripts/addons.sh --list                show what's set up and change nothing
#   scripts/addons.sh --uninstall           offer to remove the lines purr added to shell startup files
#
# Addons: font, zoxide, lazygit, hooks, shell-integration.
set -eu

dir=$(cd "$(dirname "$0")/addons" && pwd)
. "$dir/lib.sh"
ADDONS="font zoxide lazygit hooks shell-integration"
for a in $ADDONS; do . "$dir/$a.sh"; done

# Prompts go to the terminal even when this script's stdin isn't one (curl … | sh).
if [ -t 1 ] && { : </dev/tty; } 2>/dev/null; then ADDONS_INTERACTIVE=1; else ADDONS_INTERACTIVE=0; fi

# An addon's functions and variables are named after it, with _ for any - (shell-integration: shell_integration_).
fn() { printf '%s' "$1" | tr - _; }
title() { eval "printf '%s' \"\$$(fn "$1")_title\""; }
about() { eval "printf '%s' \"\$$(fn "$1")_about\""; }

# One line per addon: a tick when it's set up, its state, and what it is.
list() {
  say "addons"
  for a in $ADDONS; do
    if state=$("$(fn "$a")_status"); then mark='\033[32m✓\033[0m'; else mark='\033[2m·\033[0m'; fi
    printf "  $mark %-20s %s\n" "$(title "$a")" "$state"
    printf '    \033[2m%s\033[0m\n' "$(about "$a")"
  done
}

# Runs `apply` for each addon in $1 that isn't set up yet.
apply() {
  for a in $1; do
    "$(fn "$a")_status" >/dev/null && continue
    printf '\n\033[1m%s\033[0m: %s\n' "$(title "$a")" "$(about "$a")"
    "$(fn "$a")_apply" || warn "$(title "$a") didn't finish; run scripts/addons.sh --addons $a to try again"
  done
}

check_names() {
  for a in $1; do
    case " $ADDONS " in *" $a "*) ;; *) printf 'unknown addon: %s (choose from: %s)\n' "$a" "$ADDONS" >&2; exit 2 ;; esac
  done
}

case "${1:-}" in
  "")
    list
    if [ "$ADDONS_INTERACTIVE" != 1 ]; then
      note "Not in a terminal, so nothing was changed. Use --yes or --addons to set them up."
      exit 0
    fi
    apply "$ADDONS"
    ;;
  --yes)
    ADDONS_ASSUME=yes
    apply "$ADDONS"
    ;;
  --addons)
    names=$(printf '%s' "${2:-}" | tr ',' ' ')
    [ -n "$names" ] || { echo "--addons needs a list, e.g. --addons zoxide,lazygit" >&2; exit 2; }
    check_names "$names"
    ADDONS_ASSUME=yes
    apply "$names"
    ;;
  --list) list ;;
  --uninstall) zoxide_unapply; shell_integration_unapply ;;
  -h | --help) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//' ;;
  *) echo "unknown option: $1 (try --help)" >&2; exit 2 ;;
esac
