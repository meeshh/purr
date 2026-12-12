//! lazygit in a tab of its own, dressed in purr's look: no frames around its sections, just headings, in
//! Catppuccin Mocha with purr's green accent. lazygit itself stays the user's: purr never edits its config, it
//! adds a theme file in front of it, and the user's own settings still win.

use std::collections::HashMap;
use std::path::PathBuf;

use alacritty_terminal::tty::Shell;

/// purr's lazygit settings. `border: hidden` drops the frames so a section is a heading over its rows, like
/// purr's own panels; the accent colours the heading of the focused section.
pub const THEME: &str = r##"# Written by purr each time it opens lazygit. Your own lazygit config is read after this file, so put
# changes there: anything you set wins.
gui:
  border: hidden
  nerdFontsVersion: "3"
  showRandomTip: false
  showCommandLog: false
  theme:
    activeBorderColor: ["#a6e3a1", bold]
    inactiveBorderColor: ["#7f849c"]
    searchingActiveBorderColor: ["#f9e2af", bold]
    optionsTextColor: ["#89b4fa"]
    selectedLineBgColor: ["#313244"]
    inactiveViewSelectedLineBgColor: ["#313244"]
    cherryPickedCommitFgColor: ["#a6e3a1"]
    cherryPickedCommitBgColor: ["#45475a"]
    markedBaseCommitFgColor: ["#89b4fa"]
    markedBaseCommitBgColor: ["#f9e2af"]
    unstagedChangesColor: ["#f38ba8"]
    defaultFgColor: ["#cdd6f4"]
    authorColors:
      "*": "#b4befe"
"##;

/// Runs lazygit with purr's theme first and the user's config (if any) after it. A missing file in
/// `LG_CONFIG_FILE` stops lazygit, so the user's is only listed when it exists. Without lazygit, it says how
/// to get it and waits for a key, so the tab doesn't vanish unexplained.
const LAUNCH: &str = r#"PATH="$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$HOME/go/bin:$HOME/.nix-profile/bin"
if ! command -v lazygit >/dev/null 2>&1; then
  printf '\n  lazygit is not installed.\n\n  Get it with: brew install lazygit\n  (or run purr'"'"'s install.sh again and pick the lazygit addon)\n\n  Press enter to close this tab. '
  read -r _
  exit 1
fi
cfg="$PURR_LAZYGIT_THEME"
own="$(lazygit --print-config-dir 2>/dev/null)/config.yml"
[ -f "$own" ] && cfg="$cfg,$own"
LG_CONFIG_FILE="$cfg" exec lazygit"#;

/// Login shells purr knows take `-l -c`, so lazygit sees the same PATH as the user's shells.
const LOGIN_SHELLS: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "ksh"];

fn theme_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/purr/lazygit.yml"))
}

/// The program to run in a lazygit pane, and what it needs in `env`. Writes the theme file first; None if
/// it can't, in which case the pane gets a plain shell.
pub fn prepare(env: &mut HashMap<String, String>) -> Option<Shell> {
    let theme = theme_path()?;
    if let Err(e) = crate::files::write_atomic(&theme, THEME, 0o644) {
        eprintln!("[purr] could not write {}: {e}", theme.display());
        return None;
    }
    env.insert("PURR_LAZYGIT_THEME".into(), theme.to_string_lossy().into_owned());
    env.insert("PURR_LAZYGIT_LAUNCH".into(), LAUNCH.into());
    let shell = std::env::var("SHELL").unwrap_or_default();
    let (program, args) = command(&shell, "PURR_LAZYGIT_LAUNCH", LAUNCH);
    Some(Shell::new(program, args))
}

/// The launch script (in the env var `var`) runs under the user's login shell when it is one purr knows, so
/// its programs are found wherever their shell finds them; otherwise `script` runs under plain `sh`.
pub(crate) fn command(shell: &str, var: &str, script: &str) -> (String, Vec<String>) {
    let name = shell.rsplit('/').next().unwrap_or_default();
    if LOGIN_SHELLS.contains(&name) {
        // The same line works in sh, bash, zsh and fish.
        let line = format!(r#"exec /bin/sh -c "${var}""#);
        (shell.to_string(), vec!["-l".into(), "-c".into(), line])
    } else {
        ("/bin/sh".to_string(), vec!["-c".into(), script.into()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_shells_run_the_script_as_login_shells() {
        let (program, args) = command("/opt/homebrew/bin/fish", "PURR_LAZYGIT_LAUNCH", LAUNCH);
        assert_eq!(program, "/opt/homebrew/bin/fish");
        assert_eq!(args[..2], ["-l", "-c"]);
        assert!(args[2].contains("$PURR_LAZYGIT_LAUNCH"));
    }

    #[test]
    fn other_shells_fall_back_to_sh() {
        let (program, args) = command("/opt/homebrew/bin/nu", "PURR_LAZYGIT_LAUNCH", LAUNCH);
        assert_eq!(program, "/bin/sh");
        assert_eq!(args, ["-c", LAUNCH]);
        assert_eq!(command("", "PURR_LAZYGIT_LAUNCH", LAUNCH).0, "/bin/sh");
    }

    #[test]
    fn theme_drops_the_frames() {
        assert!(THEME.contains("border: hidden"));
        assert!(THEME.contains("#a6e3a1"));
    }
}
