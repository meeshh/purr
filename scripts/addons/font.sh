# Addon: FiraCode Nerd Font Mono, the font purr draws with.
# shellcheck shell=sh

font_title="FiraCode Nerd Font"
font_about="the font purr draws with, icons included"

font_installed() {
  ls "$HOME/Library/Fonts" /Library/Fonts 2>/dev/null | grep -qi 'FiraCodeNerdFontMono'
}

# Prints the state; succeeds when there is nothing left to do.
font_status() {
  if font_installed; then echo "installed"; return 0; fi
  echo "not installed"
  return 1
}

font_apply() {
  ask "Install FiraCode Nerd Font?" y || return 0
  if have brew; then
    brew install --cask font-fira-code-nerd-font
  else
    warn "Homebrew isn't installed. Get the font from https://www.nerdfonts.com/font-downloads (FiraCode)."
  fi
}
