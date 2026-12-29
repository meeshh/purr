//! Looking up another process: its working directory, executable and arguments.
//! macOS asks `libproc` and `sysctl`; Linux reads `/proc`.

use std::path::PathBuf;

/// The working directory of a process, if it is a folder that still exists.
#[cfg(target_os = "linux")]
pub fn cwd(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok().filter(|p| p.is_dir())
}

/// The parent of a process.
#[cfg(target_os = "linux")]
pub fn parent(pid: libc::pid_t) -> Option<libc::pid_t> {
    parse_stat_ppid(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The parent pid in `/proc/<pid>/stat`: the second field after the `)` that closes the command name.
#[cfg(any(target_os = "linux", test))]
fn parse_stat_ppid(stat: &str) -> Option<libc::pid_t> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// The parent of a process.
#[cfg(target_os = "macos")]
pub fn parent(pid: libc::pid_t) -> Option<libc::pid_t> {
    // SAFETY: a plain C struct of integers and byte arrays, for which all zeroes is valid.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is writable and exactly `size` bytes long.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast::<libc::c_void>(), size) };
    (read == size).then_some(info.pbi_ppid as libc::pid_t)
}

/// The executable's basename and the arguments of a process.
#[cfg(target_os = "linux")]
pub fn info(pid: libc::pid_t) -> Option<(String, Vec<String>)> {
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let path = path.to_string_lossy();
    let path = path.strip_suffix(" (deleted)").unwrap_or(&path);
    let exe = path.rsplit('/').next().unwrap_or(path).to_string();
    let args = parse_cmdline(&std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default());
    Some((exe, args))
}

/// The working directory of a process, if it is a folder that still exists.
#[cfg(target_os = "macos")]
pub fn cwd(pid: libc::pid_t) -> Option<PathBuf> {
    // SAFETY: a plain C struct of integers and byte arrays, for which all zeroes is valid.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: `info` is writable and exactly `size` bytes long.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&raw mut info).cast::<libc::c_void>(), size) };
    if read != size {
        return None;
    }
    let bytes: &[u8] = bytemuck::cast_slice(info.pvi_cdir.vip_path.as_flattened());
    let path = std::ffi::CStr::from_bytes_until_nul(bytes).ok()?;
    let path = PathBuf::from(path.to_str().ok()?);
    path.is_dir().then_some(path)
}

/// The executable's basename and the arguments of a process.
#[cfg(target_os = "macos")]
pub fn info(pid: libc::pid_t) -> Option<(String, Vec<String>)> {
    let mut path = [0u8; 4096];
    // SAFETY: `path` is writable for the length passed.
    let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast::<libc::c_void>(), path.len() as u32) };
    if len <= 0 {
        return None;
    }
    let path = std::str::from_utf8(&path[..len as usize]).ok()?;
    let exe = path.rsplit('/').next().unwrap_or(path).to_string();

    // KERN_PROCARGS2: argc, the exec path, NUL padding, then argv and the environment.
    let mut size: libc::size_t = 0;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: with a null buffer, sysctl only writes the needed size into `size`.
    let rc = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &raw mut size, std::ptr::null_mut(), 0) };
    if rc != 0 || size < 4 {
        return Some((exe, Vec::new()));
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` is writable for `size` bytes, and sysctl writes back how many it used.
    let rc = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast::<libc::c_void>(), &raw mut size, std::ptr::null_mut(), 0) };
    if rc != 0 || size < 4 {
        return Some((exe, Vec::new()));
    }
    buf.truncate(size);
    Some((exe, parse_procargs(&buf)))
}

/// The arguments in `/proc/<pid>/cmdline`: NUL-terminated strings, argv[0] first.
#[cfg(any(target_os = "linux", test))]
fn parse_cmdline(buf: &[u8]) -> Vec<String> {
    let buf = buf.strip_suffix(&[0]).unwrap_or(buf);
    if buf.is_empty() {
        return Vec::new();
    }
    buf.split(|&b| b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

#[cfg(any(target_os = "macos", test))]
fn parse_procargs(buf: &[u8]) -> Vec<String> {
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
    let mut rest = &buf[4..];
    // Skip the exec path, then the padding after it.
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    rest = &rest[end..];
    let start = rest.iter().position(|&b| b != 0).unwrap_or(rest.len());
    rest = &rest[start..];
    rest.split(|&b| b == 0).take(argc).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procargs_parse() {
        let mut buf = 2i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/bin/node\0\0\0claude\0--x\0HOME=/\0");
        assert_eq!(parse_procargs(&buf), vec!["claude", "--x"]);
    }

    #[test]
    fn stat_ppid_parse() {
        assert_eq!(parse_stat_ppid("42 (my (odd) cmd) S 7 42 42 0"), Some(7));
        assert_eq!(parse_stat_ppid("garbage"), None);
    }

    #[test]
    fn cmdline_parse() {
        assert_eq!(parse_cmdline(b"claude\0--x\0"), vec!["claude", "--x"]);
        assert_eq!(parse_cmdline(b"node\0app"), vec!["node", "app"]);
    }

    #[test]
    fn cmdline_empty() {
        assert!(parse_cmdline(b"").is_empty());
    }

    #[test]
    fn cmdline_keeps_empty_argument() {
        assert_eq!(parse_cmdline(b"a\0\0b\0"), vec!["a", "", "b"]);
    }

    #[test]
    fn cmdline_invalid_utf8() {
        assert_eq!(parse_cmdline(b"a\xffb\0"), vec!["a\u{FFFD}b"]);
    }
}
