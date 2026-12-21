//! Shell integration for the shells purr starts: zsh and bash load purr's OSC 133 snippet on their own, without
//! purr editing any file of the user's.
//!
//! zsh reads its startup files from `$ZDOTDIR`, so purr points that at a directory with a `.zshenv` shim that
//! puts it back, loads the user's files and then the snippet. bash is started as `bash --posix` with `ENV` set to
//! an init file: a `PROMPT_COMMAND` in the environment would be overwritten by the user's `.bashrc`, and posix
//! mode reads only `$ENV`, so purr takes over startup and loads the usual files itself. Other shells (fish 4 marks
//! prompts itself) are left alone.

use std::collections::HashMap;
use std::ffi::{CStr, OsStr};
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use alacritty_terminal::tty;

#[cfg(test)]
mod tests;

const SNIPPET_ZSH: &str = include_str!("../../scripts/shell-integration/purr.zsh");
const SNIPPET_BASH: &str = include_str!("../../scripts/shell-integration/purr.bash");
const ZSHENV: &str = include_str!("zshenv");
const BASH_INIT: &str = include_str!("init.bash");

/// Where the integration files go: `shell-integration` in the state directory.
pub fn dir() -> Option<PathBuf> {
    Some(crate::dirs::state_dir()?.join("shell-integration"))
}

/// Writes the files the shells load into `dir`, which only the user can read; files that already match are left alone.
pub fn install(dir: &Path) -> io::Result<()> {
    for sub in [dir.to_path_buf(), dir.join("zsh"), dir.join("bash")] {
        make_private_dir(&sub)?;
    }
    let files = [
        (dir.join("purr.zsh"), SNIPPET_ZSH),
        (dir.join("purr.bash"), SNIPPET_BASH),
        (dir.join("zsh/.zshenv"), ZSHENV),
        (dir.join("bash/init.bash"), BASH_INIT),
    ];
    files.iter().try_for_each(|(path, content)| write_if_changed(path, content))
}

fn make_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

fn write_if_changed(path: &Path, content: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|have| have == content) {
        return Ok(());
    }
    // Write beside the file and rename, so a shell starting meanwhile never reads half a file.
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let result = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| {
        io::Write::write_all(&mut f, content.as_bytes())?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// What to add to a shell's start: environment variables and arguments.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Injection {
    pub env: Vec<(String, String)>,
    pub args: Vec<String>,
}

/// The injection for `shell` (a path, or a login name such as `-zsh`), with the integration files in `dir`.
/// `zdotdir` and `env_var` are the user's own `ZDOTDIR` and `ENV`, handed on so the shims can restore them.
pub fn plan(shell: &str, dir: &Path, zdotdir: Option<&OsStr>, env_var: Option<&OsStr>) -> Injection {
    let name = shell.rsplit('/').next().unwrap_or(shell).trim_start_matches('-');
    let path = |p: &str| dir.join(p).to_string_lossy().into_owned();
    let mut env = Vec::new();
    match name {
        "zsh" => {
            env.push(("ZDOTDIR".to_string(), path("zsh")));
            env.push(("PURR_SHELL_INTEGRATION".to_string(), path("purr.zsh")));
            if let Some(z) = zdotdir {
                env.push(("PURR_ORIG_ZDOTDIR".to_string(), z.to_string_lossy().into_owned()));
            }
            Injection { env, args: Vec::new() }
        }
        "bash" => {
            env.push(("ENV".to_string(), path("bash/init.bash")));
            env.push(("PURR_SHELL_INTEGRATION".to_string(), path("purr.bash")));
            if let Some(e) = env_var {
                env.push(("PURR_ORIG_ENV".to_string(), e.to_string_lossy().into_owned()));
            }
            Injection { env, args: vec!["--posix".to_string()] }
        }
        _ => Injection::default(),
    }
}

/// The login name and shell from the password database.
fn passwd_entry() -> Option<(String, String)> {
    let mut buf = vec![0 as libc::c_char; 4096];
    // SAFETY: passwd is plain data (integers and pointers), for which all zeroes is a valid value.
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getuid has no preconditions; pwd and buf are live for the call, buf's length is passed, and
    // `found` is a valid out pointer.
    let rc = unsafe { libc::getpwuid_r(libc::getuid(), &raw mut pwd, buf.as_mut_ptr(), buf.len(), &raw mut found) };
    if rc != 0 || found.is_null() || pwd.pw_name.is_null() || pwd.pw_shell.is_null() {
        return None;
    }
    // SAFETY: on success the pointers are non-null (checked) and point to NUL-terminated strings inside `buf`,
    // which outlives these reads.
    let (name, shell) = unsafe { (CStr::from_ptr(pwd.pw_name), CStr::from_ptr(pwd.pw_shell)) };
    Some((name.to_string_lossy().into_owned(), shell.to_string_lossy().into_owned()))
}

/// The shell alacritty would start: `$SHELL`, else the password database's, else `/bin/sh`.
fn user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| passwd_entry().map(|(_, shell)| shell).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "/bin/sh".to_string())
}

/// `s` in single quotes for `sh`.
#[cfg(target_os = "macos")]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// What alacritty runs on macOS for a shell (`login` starts it as a login shell), with `args` added to the shell.
#[cfg(target_os = "macos")]
fn login_command(shell: &str, args: &[String], user: &str, hushlogin: bool) -> (String, Vec<String>) {
    let name = shell.rsplit('/').next().unwrap_or(shell);
    let mut exec = format!("exec -a -{name} {}", sh_quote(shell));
    for arg in args {
        exec.push(' ');
        exec.push_str(&sh_quote(arg));
    }
    let flags = if hushlogin { "-qflp" } else { "-flp" };
    ("/usr/bin/login".to_string(), [flags, user, "/bin/zsh", "-fc", &exec].map(String::from).to_vec())
}

#[cfg(target_os = "macos")]
fn start_shell(shell: &str, args: &[String]) -> tty::Shell {
    let user = std::env::var("USER").ok().filter(|u| !u.is_empty()).or_else(|| passwd_entry().map(|(name, _)| name));
    let hushlogin = std::env::var_os("HOME").is_some_and(|home| Path::new(&home).join(".hushlogin").exists());
    let (program, args) = login_command(shell, args, user.as_deref().unwrap_or(""), hushlogin);
    tty::Shell::new(program, args)
}

#[cfg(not(target_os = "macos"))]
fn start_shell(shell: &str, args: &[String]) -> tty::Shell {
    tty::Shell::new(shell.to_string(), args.to_vec())
}

/// The shell for a pane, with the integration's environment added to `env`. `None` keeps alacritty's default
/// command: when the integration is off (`dir` is `None`), or the shell needs no arguments (zsh).
pub fn shell_command(dir: Option<&Path>, cwd: Option<&Path>, env: &mut HashMap<String, String>) -> Option<tty::Shell> {
    if crate::flatpak::is_flatpak() {
        // The sandbox's own ZDOTDIR and ENV say nothing about the host's.
        let inj = match dir {
            Some(dir) => plan(&crate::flatpak::host_shell(), dir, None, None),
            None => Injection::default(),
        };
        env.extend(inj.env);
        return crate::flatpak::shell_option(cwd, env, &inj.args);
    }
    let shell = user_shell();
    let inj = plan(&shell, dir?, std::env::var_os("ZDOTDIR").as_deref(), std::env::var_os("ENV").as_deref());
    env.extend(inj.env);
    (!inj.args.is_empty()).then(|| start_shell(&shell, &inj.args))
}
