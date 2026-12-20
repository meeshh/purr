# Addon: agent hooks, so agent mode knows exactly when Claude Code, Codex or Gemini CLI is working, waiting or done.
# shellcheck shell=sh

hooks_title="agent hooks"
hooks_about="exact working / waiting / done states from Claude Code, Codex and Gemini CLI"

# hooks_installed agent: whether purr's hook is already in that agent's settings.
hooks_installed() {
  case "$1" in
    claude) grep -qs 'hook claude' "$HOME/.claude/settings.json" ;;
    codex) grep -qs '"hook", "codex"' "$HOME/.codex/config.toml" ;;
    gemini) grep -qs 'hook gemini' "$HOME/.gemini/settings.json" ;;
  esac
}

# The agents on this machine that don't have purr's hook yet.
hooks_missing() {
  for agent in claude codex gemini; do
    if have "$agent" && ! hooks_installed "$agent"; then printf '%s ' "$agent"; fi
  done
}

hooks_status() {
  found=""
  for agent in claude codex gemini; do have "$agent" && found="$found $agent"; done
  if [ -z "$found" ]; then echo "no Claude Code, Codex or Gemini CLI here"; return 0; fi
  missing=$(hooks_missing)
  if [ -z "$missing" ]; then echo "installed for$found"; return 0; fi
  echo "not installed for ${missing% }"
  return 1
}

hooks_apply() {
  purr="$HOME/.local/bin/purr"
  [ -x "$purr" ] || purr=/Applications/purr.app/Contents/MacOS/purr
  [ -x "$purr" ] || { warn "purr isn't installed yet"; return 0; }
  for agent in $(hooks_missing); do
    ask "Install purr's hooks for $agent? (a backup of its settings is kept)" y || continue
    "$purr" hooks install "$agent"
  done
}
