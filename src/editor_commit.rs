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
    let (program, args) = crate::lazygit::command(&shell, "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
    Some(Shell::new(program, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_sh_runs_the_script_itself() {
        let (program, args) = crate::lazygit::command("", "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
        assert_eq!(program, "/bin/sh");
        assert_eq!(args, ["-c", LAUNCH]);
    }

    #[test]
    fn login_shells_read_the_script_from_the_environment() {
        let (_, args) = crate::lazygit::command("/bin/zsh", "PURR_GIT_COMMIT_LAUNCH", LAUNCH);
        assert!(args[2].contains("$PURR_GIT_COMMIT_LAUNCH"));
    }
}
