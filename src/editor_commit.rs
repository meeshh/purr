//! `git commit` in a tab of its own, so git opens the user's `$EDITOR` for the message. The tab closes when
//! git is done; if git fails, it waits for a key so the error can be read.

use std::collections::HashMap;

use alacritty_terminal::tty::Shell;

/// Runs `git commit`; on failure, shows git's output and waits before the tab closes.
const LAUNCH: &str =
    r#"git commit; s=$?; if [ $s -ne 0 ]; then printf '\n  git commit failed. Press enter to close this tab. '; read -r _; fi; exit $s"#;

/// The program to run in a commit pane, and what it needs in `env`.
pub fn prepare(env: &mut HashMap<String, String>) -> Option<Shell> {
    env.insert("PURR_GIT_COMMIT_LAUNCH".into(), LAUNCH.into());
    let shell = std::env::var("SHELL").unwrap_or_default();
    let (program, args) = command(&shell, "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
    Some(Shell::new(program, args))
}

/// Login shells purr knows take `-l -c`, so git sees the same PATH as the user's shells.
const LOGIN_SHELLS: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "ksh"];

/// The launch script (in the env var `var`) runs under the user's login shell when it is one purr knows, so
/// its programs are found wherever their shell finds them; otherwise `script` runs under plain `sh`.
fn command(shell: &str, var: &str, script: &str) -> (String, Vec<String>) {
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
    fn plain_sh_runs_the_script_itself() {
        let (program, args) = command("", "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
        assert_eq!(program, "/bin/sh");
        assert_eq!(args, ["-c", LAUNCH]);
    }

    #[test]
    fn login_shells_read_the_script_from_the_environment() {
        let (_, args) = command("/bin/zsh", "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
        assert!(args[2].contains("$PURR_GIT_COMMIT_LAUNCH"));
    }

    #[test]
    fn known_shells_run_the_script_as_login_shells() {
        let (program, args) = command("/opt/homebrew/bin/fish", "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
        assert_eq!(program, "/opt/homebrew/bin/fish");
        assert_eq!(args[..2], ["-l", "-c"]);
    }

    #[test]
    fn other_shells_fall_back_to_sh() {
        let (program, args) = command("/opt/homebrew/bin/nu", "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
        assert_eq!(program, "/bin/sh");
        assert_eq!(args, ["-c", LAUNCH]);
    }
}
