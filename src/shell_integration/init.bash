set +o posix
# purr's startup file for bash. purr starts bash as `bash --posix` with ENV pointing here, so bash reads only
# this file; it puts ENV back, loads the startup files bash would have read, then purr's shell integration
# (OSC 133 marks). Works in bash 3.2.

if [ -n "${PURR_ORIG_ENV+set}" ]; then
  export ENV=$PURR_ORIG_ENV
  unset PURR_ORIG_ENV
else
  unset ENV
fi

_purr_snippet=$PURR_SHELL_INTEGRATION
unset PURR_SHELL_INTEGRATION

if shopt -q login_shell; then
  [ -r /etc/profile ] && builtin source /etc/profile
  if [ -r "$HOME/.bash_profile" ]; then
    builtin source "$HOME/.bash_profile"
  elif [ -r "$HOME/.bash_login" ]; then
    builtin source "$HOME/.bash_login"
  elif [ -r "$HOME/.profile" ]; then
    builtin source "$HOME/.profile"
  fi
else
  [ -r /etc/bash.bashrc ] && builtin source /etc/bash.bashrc
  [ -r "$HOME/.bashrc" ] && builtin source "$HOME/.bashrc"
fi

[ -r "$_purr_snippet" ] && builtin source "$_purr_snippet"
unset _purr_snippet
