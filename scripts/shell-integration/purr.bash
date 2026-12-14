# purr shell integration for bash: marks prompts and commands with OSC 133 so purr can jump between them.
# Installed by scripts/addons.sh; sourced from ~/.bashrc. Needs bash 4.4 for PS0.

case $- in *i*) ;; *) return 0 2>/dev/null ;; esac
if [ "${BASH_VERSINFO[0]}" -lt 4 ] || { [ "${BASH_VERSINFO[0]}" -eq 4 ] && [ "${BASH_VERSINFO[1]}" -lt 4 ]; }; then
  return 0 2>/dev/null
fi
[ -n "${_purr_shell_integration:-}" ] && return 0 2>/dev/null
_purr_shell_integration=1

# Must run first in PROMPT_COMMAND, so $? is still the command's status.
_purr_prompt() {
  local last=$?
  printf '\e]133;D;%s\a\e]133;A\a' "$last"
  # B ends the prompt, so purr can read the command line typed after it.
  [[ $PS1 == *'133;B'* ]] || PS1+='\[\e]133;B\a\]'
  return "$last"
}

if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
  PROMPT_COMMAND=(_purr_prompt "${PROMPT_COMMAND[@]}")
elif [ -n "${PROMPT_COMMAND:-}" ]; then
  PROMPT_COMMAND="_purr_prompt;${PROMPT_COMMAND}"
else
  PROMPT_COMMAND="_purr_prompt"
fi

# PS0 is printed after a command line is read, before it runs.
PS0=$'\e]133;C\a'"${PS0:-}"
