# Addon: FiraCode Nerd Font Mono, the font purr draws with.
# shellcheck shell=sh

font_title="FiraCode Nerd Font"
font_about="the font purr draws with, icons included"

font_installed() {
  if [ "$(os)" = Darwin ]; then
    ls "$HOME/Library/Fonts" /Library/Fonts 2>/dev/null | grep -qi 'FiraCodeNerdFontMono'
  else
    { fc-list 2>/dev/null | grep -qi 'FiraCode Nerd Font Mono'; } ||
      { ls "$HOME/.local/share/fonts" "$HOME/.local/share/fonts/purr" 2>/dev/null | grep -qi 'FiraCodeNerdFontMono'; }
  fi
}

# Linux: downloads the font from the Nerd Fonts release into ~/.local/share/fonts/purr.
font_download() {
  if ! have curl || ! have tar || ! have fc-cache; then
    warn "curl, tar and fc-cache are needed. Get the font from https://www.nerdfonts.com/font-downloads (FiraCode)."
    return 0
  fi
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT INT TERM
  curl -fsSL -o "$tmp/FiraCode.tar.xz" \
    https://github.com/ryanoasis/nerd-fonts/releases/latest/download/FiraCode.tar.xz || {
    warn "the download failed. Get the font from https://www.nerdfonts.com/font-downloads (FiraCode)."
    return 0
  }
  mkdir -p "$tmp/out" "$HOME/.local/share/fonts/purr"
  tar -xJf "$tmp/FiraCode.tar.xz" -C "$tmp/out" --wildcards 'FiraCodeNerdFontMono-*.ttf' || {
    warn "couldn't unpack the font (tar needs xz support)."
    return 0
  }
  cp "$tmp"/out/FiraCodeNerdFontMono-*.ttf "$HOME/.local/share/fonts/purr/"
  fc-cache -f
  note "installed into ~/.local/share/fonts/purr"
}

# Prints the state; succeeds when there is nothing left to do.
font_status() {
  if font_installed; then echo "installed"; return 0; fi
  echo "not installed"
  return 1
}

font_apply() {
  ask "Install FiraCode Nerd Font?" y || return 0
  if [ "$(os)" != Darwin ]; then
    font_download
  elif have brew; then
    brew install --cask font-fira-code-nerd-font
  else
    warn "Homebrew isn't installed. Get the font from https://www.nerdfonts.com/font-downloads (FiraCode)."
  fi
}
