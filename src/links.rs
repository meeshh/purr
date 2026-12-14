//! Links under the mouse: OSC 8 hyperlinks and plain-text URLs, and what cmd+click does with them.
//!
//! Terminal output is untrusted, so a link only opens when its scheme and host are on the allowed
//! list below, and a local file is revealed in Finder rather than run when it could be a program.

use std::ffi::OsString;
use std::fs::Metadata;
use std::ops::Range;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Hyperlink};

use crate::input;

/// What an allowed link points at.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// A web or mail link, with a lower-case scheme.
    Web(String),
    /// A local file. `reveal` shows it in Finder instead of opening it.
    File { path: PathBuf, reveal: bool },
}

/// Extensions of files `open` would run, or that are bundles or scripts.
const REVEAL_EXTENSIONS: [&str; 25] = [
    "app",
    "command",
    "tool",
    "terminal",
    "fileloc",
    "webloc",
    "inetloc",
    "url",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "pkg",
    "mpkg",
    "jar",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "py",
    "rb",
    "pl",
];

/// The target of `uri`, or None when its scheme or host isn't allowed or it is malformed.
/// A file target comes back with `reveal` unset: see [`resolve`].
pub fn parse(uri: &str) -> Option<Target> {
    parse_with_host(uri, &local_hostname())
}

fn parse_with_host(uri: &str, hostname: &str) -> Option<Target> {
    if uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = uri.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    match scheme.as_str() {
        "http" | "https" if rest.len() > 2 && rest.starts_with("//") => Some(Target::Web(format!("{scheme}:{rest}"))),
        "mailto" if !rest.is_empty() => Some(Target::Web(format!("mailto:{rest}"))),
        "file" => parse_file(rest, hostname),
        _ => None,
    }
}

/// The part of a `file:` URI after the colon: `//host/path`.
fn parse_file(rest: &str, hostname: &str) -> Option<Target> {
    let after = rest.strip_prefix("//")?;
    let (host, path) = after.split_at(after.find('/')?);
    if !is_local_host(host, hostname) {
        return None;
    }
    let path = PathBuf::from(OsString::from_vec(percent_decode(path)?));
    if !path.is_absolute() {
        return None;
    }
    Some(Target::File { path, reveal: false })
}

fn is_local_host(host: &str, hostname: &str) -> bool {
    let bare = |h: &str| {
        let h = h.to_ascii_lowercase();
        h.strip_suffix(".local").map_or(h.clone(), str::to_string)
    };
    host.is_empty() || host.eq_ignore_ascii_case("localhost") || bare(host) == bare(hostname)
}

/// `%XX` escapes to bytes. None for a bad escape or a NUL.
fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    (!out.contains(&0)).then_some(out)
}

fn local_hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: `buf` is valid for `buf.len()` bytes, which is what `gethostname` may write.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return String::new();
    }
    let len = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// Checks a file target against the filesystem: None when the path doesn't exist, else the
/// target with `reveal` set. Web targets pass through.
pub fn resolve(target: Target) -> Option<Target> {
    match target {
        Target::File { path, .. } => {
            let meta = std::fs::metadata(&path).ok()?;
            let reveal = reveal_only(&path, &meta);
            Some(Target::File { path, reveal })
        }
        web @ Target::Web(_) => Some(web),
    }
}

/// Whether `path` is shown in Finder rather than opened: folders, executables, scripts and app files.
pub fn reveal_only(path: &Path, meta: &Metadata) -> bool {
    meta.is_dir()
        || meta.permissions().mode() & 0o111 != 0
        || path.extension().and_then(|e| e.to_str()).is_some_and(|e| REVEAL_EXTENSIONS.iter().any(|r| e.eq_ignore_ascii_case(r)))
}

/// A link under the mouse.
pub struct Link {
    pub uri: String,
    pub span: Span,
}

/// Which cells a link covers.
#[derive(Clone, PartialEq)]
pub enum Span {
    /// Every cell carrying this OSC 8 hyperlink, on any line.
    Osc8(Hyperlink),
    /// A URL found in the text of one line.
    Text { line: Line, cols: Range<usize> },
}

impl Span {
    pub fn contains(&self, cell: &Cell, point: Point) -> bool {
        match self {
            Span::Osc8(h) => cell.hyperlink().as_ref() == Some(h),
            Span::Text { line, cols } => *line == point.line && cols.contains(&point.column.0),
        }
    }
}

/// The link at `point`: an OSC 8 hyperlink, else a URL in the row's text.
pub fn link_at<T>(term: &Term<T>, point: Point) -> Option<Link> {
    if let Some(h) = term.grid()[point].hyperlink() {
        return Some(Link { uri: h.uri().to_string(), span: Span::Osc8(h) });
    }
    let row = &term.grid()[point.line];
    let text: String = (0..term.columns()).map(|c| row[Column(c)].c).collect();
    let (cols, uri) = input::url_span(&text, point.column.0)?;
    Some(Link { uri, span: Span::Text { line: point.line, cols } })
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
