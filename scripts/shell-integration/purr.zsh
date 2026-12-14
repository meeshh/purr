# purr shell integration for zsh: marks prompts and commands with OSC 133 so purr can jump between them.
# Installed by scripts/addons.sh; sourced from ~/.zshrc.

[[ -o interactive ]] || return 0
(( ${+_purr_shell_integration} )) && return 0
_purr_shell_integration=1

_purr_precmd() {
  local last=$?
  printf '\e]133;D;%s\a\e]133;A\a' "$last"
  # B ends the prompt, so purr can read the command line typed after it.
  [[ $PS1 == *'133;B'* ]] || PS1+=$'%{\e]133;B\a%}'
}

_purr_preexec() {
  printf '\e]133;C\a'
}

autoload -Uz add-zsh-hook
add-zsh-hook precmd _purr_precmd
add-zsh-hook preexec _purr_preexec
