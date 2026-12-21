use super::*;

fn dir() -> &'static Path {
    Path::new("/state/shell-integration")
}

fn get<'a>(inj: &'a Injection, key: &str) -> Option<&'a str> {
    inj.env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

#[test]
fn zsh_gets_a_zdotdir_and_the_snippet() {
    let inj = plan("/bin/zsh", dir(), None, None);
    assert_eq!(get(&inj, "ZDOTDIR"), Some("/state/shell-integration/zsh"));
    assert_eq!(get(&inj, "PURR_SHELL_INTEGRATION"), Some("/state/shell-integration/purr.zsh"));
    assert_eq!(get(&inj, "PURR_ORIG_ZDOTDIR"), None);
    assert!(inj.args.is_empty());
}

#[test]
fn zsh_hands_on_the_users_zdotdir() {
    let inj = plan("/bin/zsh", dir(), Some(OsStr::new("/home/me/.zsh")), None);
    assert_eq!(get(&inj, "PURR_ORIG_ZDOTDIR"), Some("/home/me/.zsh"));
}

#[test]
fn bash_runs_in_posix_mode_with_env() {
    let inj = plan("/bin/bash", dir(), None, None);
    assert_eq!(get(&inj, "ENV"), Some("/state/shell-integration/bash/init.bash"));
    assert_eq!(get(&inj, "PURR_SHELL_INTEGRATION"), Some("/state/shell-integration/purr.bash"));
    assert_eq!(get(&inj, "PURR_ORIG_ENV"), None);
    assert_eq!(inj.args, ["--posix"]);
}

#[test]
fn bash_hands_on_the_users_env() {
    let inj = plan("/usr/bin/bash", dir(), None, Some(OsStr::new("/home/me/.env")));
    assert_eq!(get(&inj, "PURR_ORIG_ENV"), Some("/home/me/.env"));
}

#[test]
fn other_shells_are_left_alone() {
    assert_eq!(plan("/usr/bin/fish", dir(), None, None), Injection::default());
    assert_eq!(plan("/bin/sh", dir(), Some(OsStr::new("/z")), None), Injection::default());
}

#[test]
fn a_login_name_counts_as_its_shell() {
    assert_eq!(get(&plan("-zsh", dir(), None, None), "ZDOTDIR"), Some("/state/shell-integration/zsh"));
    assert_eq!(plan("-bash", dir(), None, None).args, ["--posix"]);
}

#[cfg(target_os = "macos")]
#[test]
fn login_command_picks_flags_by_hushlogin() {
    let (program, args) = login_command("/bin/bash", &["--posix".to_string()], "me", false);
    assert_eq!(program, "/usr/bin/login");
    assert_eq!(args, ["-flp", "me", "/bin/zsh", "-fc", "exec -a -bash '/bin/bash' '--posix'"]);
    assert_eq!(login_command("/bin/bash", &[], "me", true).1[0], "-qflp");
}

#[cfg(target_os = "macos")]
#[test]
fn login_command_quotes_the_shell_path() {
    let (_, args) = login_command("/opt/my shell/bash", &[], "me", false);
    assert_eq!(args[4], "exec -a -bash '/opt/my shell/bash'");
    let (_, args) = login_command("/opt/it's/bash", &[], "me", false);
    assert_eq!(args[4], r"exec -a -bash '/opt/it'\''s/bash'");
}

#[test]
fn install_writes_the_files_privately() {
    let root = std::env::temp_dir().join(format!("purr-shell-integration-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let target = root.join("shell-integration");
    install(&target).unwrap();
    install(&target).unwrap();
    let expected = [("purr.zsh", SNIPPET_ZSH), ("purr.bash", SNIPPET_BASH), ("zsh/.zshenv", ZSHENV), ("bash/init.bash", BASH_INIT)];
    for (name, content) in expected {
        assert_eq!(fs::read_to_string(target.join(name)).unwrap(), content, "{name}");
        assert_eq!(fs::metadata(target.join(name)).unwrap().permissions().mode() & 0o777, 0o600, "{name}");
    }
    for sub in ["", "zsh", "bash"] {
        assert_eq!(fs::metadata(target.join(sub)).unwrap().permissions().mode() & 0o777, 0o700, "dir {sub:?}");
    }
    fs::remove_dir_all(&root).unwrap();
}
