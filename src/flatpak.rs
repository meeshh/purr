//! Running inside a Flatpak sandbox: detecting it, and starting the shell on the host.
//!
//! The sandbox has no view of the user's login shell, their processes or most of the file system, so
//! panes start their shell through `flatpak-spawn --host` (the `org.freedesktop.Flatpak` bus name is
//! allowed in the manifest). The shell's process id then lives outside the sandbox's pid namespace.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use alacritty_terminal::tty;

/// The app id of the Flatpak.
pub const APP_ID: &str = "io.github.meeshh.purr";

/// What a host agent runs to reach this purr: hooks install this instead of the binary's path.
pub const HOOK_COMMAND: &str = "flatpak run io.github.meeshh.purr";

/// Whether this process runs in a Flatpak sandbox (`/.flatpak-info` exists).
pub fn is_flatpak() -> bool {
    static FLATPAK: OnceLock<bool> = OnceLock::new();
    *FLATPAK.get_or_init(|| cfg!(target_os = "linux") && Path::new("/.flatpak-info").exists())
}

/// The user's login shell on the host, found once; `/bin/sh` when it can't be.
pub fn host_shell() -> String {
    static SHELL: OnceLock<String> = OnceLock::new();
    SHELL.get_or_init(lookup_host_shell).clone()
}

fn lookup_host_shell() -> String {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    std::process::Command::new("flatpak-spawn")
        .args(["--host", "getent", "passwd", &uid.to_string()])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| shell_from_passwd(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_else(|| "/bin/sh".to_string())
}

/// Field 7 of a passwd line: the login shell, if it is an absolute path.
fn shell_from_passwd(line: &str) -> Option<String> {
    let shell = line.lines().next()?.split(':').nth(6)?.trim();
    shell.starts_with('/').then(|| shell.to_string())
}

/// The shell for a pane in the sandbox: `flatpak-spawn` running the host's shell. `None` outside Flatpak.
pub fn shell_option(cwd: Option<&Path>, env: &HashMap<String, String>, extra: &[String]) -> Option<tty::Shell> {
    if !is_flatpak() {
        return None;
    }
    let (program, args) = host_command(&host_shell(), cwd, env, extra);
    Some(tty::Shell::new(program, args))
}

/// The program and arguments that start `shell` on the host, in `cwd`, with `env` and the terminal's
/// `TERM` and `COLORTERM` (set by alacritty's `setup_env`, which the host shell doesn't inherit).
pub fn host_command(shell: &str, cwd: Option<&Path>, env: &HashMap<String, String>, extra: &[String]) -> (String, Vec<String>) {
    let terminal: Vec<(String, String)> =
        ["TERM", "COLORTERM"].iter().filter_map(|k| std::env::var(k).ok().map(|v| ((*k).to_string(), v))).collect();
    argv(HostShell { program: shell, extra }, cwd, env, &terminal)
}

/// The host shell to start and the arguments to give it (`--posix` for bash).
struct HostShell<'a> {
    program: &'a str,
    extra: &'a [String],
}

fn argv(shell: HostShell, cwd: Option<&Path>, env: &HashMap<String, String>, terminal: &[(String, String)]) -> (String, Vec<String>) {
    let mut args: Vec<String> = ["--host", "--watch-bus"].map(String::from).to_vec();
    if let Some(cwd) = cwd {
        args.push(format!("--directory={}", cwd.display()));
    }
    let mut vars: Vec<(&String, &String)> = env.iter().collect();
    vars.sort();
    args.extend(vars.into_iter().map(|(k, v)| format!("--env={k}={v}")));
    args.extend(terminal.iter().filter(|(k, _)| !env.contains_key(k)).map(|(k, v)| format!("--env={k}={v}")));
    args.push("--".to_string());
    args.push(shell.program.to_string());
    args.extend(shell.extra.iter().cloned());
    ("flatpak-spawn".to_string(), args)
}

/// `$XDG_RUNTIME_DIR/app/io.github.meeshh.purr`: the one runtime directory the host also sees, so a
/// host agent's `flatpak run … hook` reaches the socket.
pub fn socket_dir() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(Path::new(&runtime).join("app").join(APP_ID))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
    }

    fn term() -> Vec<(String, String)> {
        vec![("TERM".into(), "xterm-256color".into()), ("COLORTERM".into(), "truecolor".into())]
    }

    #[test]
    fn argv_sorts_env_and_adds_the_terminal() {
        let vars = env(&[("PURR_SOCKET", "/run/s"), ("PURR_PANE", "3")]);
        let (program, args) = argv(HostShell { program: "/bin/zsh", extra: &[] }, Some(Path::new("/home/me/src")), &vars, &term());
        assert_eq!(program, "flatpak-spawn");
        assert_eq!(
            args,
            [
                "--host",
                "--watch-bus",
                "--directory=/home/me/src",
                "--env=PURR_PANE=3",
                "--env=PURR_SOCKET=/run/s",
                "--env=TERM=xterm-256color",
                "--env=COLORTERM=truecolor",
                "--",
                "/bin/zsh"
            ]
        );
    }

    #[test]
    fn argv_without_cwd_or_env() {
        let (_, args) = argv(HostShell { program: "/bin/sh", extra: &[] }, None, &HashMap::new(), &[]);
        assert_eq!(args, ["--host", "--watch-bus", "--", "/bin/sh"]);
    }

    #[test]
    fn argv_puts_extra_arguments_after_the_shell() {
        let extra = ["--posix".to_string()];
        let (_, args) = argv(HostShell { program: "/bin/bash", extra: &extra }, None, &HashMap::new(), &[]);
        assert_eq!(args, ["--host", "--watch-bus", "--", "/bin/bash", "--posix"]);
    }

    #[test]
    fn argv_keeps_the_panes_own_term() {
        let (_, args) = argv(HostShell { program: "/bin/sh", extra: &[] }, None, &env(&[("TERM", "dumb")]), &term());
        assert_eq!(args.iter().filter(|a| a.starts_with("--env=TERM=")).collect::<Vec<_>>(), ["--env=TERM=dumb"]);
    }

    #[test]
    fn reads_the_shell_from_a_passwd_line() {
        assert_eq!(shell_from_passwd("me:x:1000:1000:Me:/home/me:/usr/bin/fish\n").as_deref(), Some("/usr/bin/fish"));
        assert_eq!(shell_from_passwd("me:x:1000:1000:Me:/home/me:\n"), None);
        assert_eq!(shell_from_passwd("me:x:1000:1000:Me:/home/me:fish\n"), None);
        assert_eq!(shell_from_passwd("short:line"), None);
        assert_eq!(shell_from_passwd(""), None);
    }
}
