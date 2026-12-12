# Addon: lazygit, for what purr's own git view doesn't do yet. L in the git view (or "Open in lazygit" in the
# palette) opens it in a tab of its own, in purr's look.
# shellcheck shell=sh

lazygit_title="lazygit"
lazygit_about="for what purr's git view (cmd+g) doesn't do: L opens it there, styled like purr"

lazygit_status() {
  if have lazygit; then echo "installed, L in the git view opens it"; return 0; fi
  echo "not installed"
  return 1
}

lazygit_apply() {
  ask "Install lazygit?" y || return 0
  if have brew; then
    brew install lazygit
  elif have go; then
    go install github.com/jesseduffield/lazygit@latest
  else
    warn "neither Homebrew nor Go is here: see https://github.com/jesseduffield/lazygit#installation"
  fi
}
