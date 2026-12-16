use alacritty_terminal::event::VoidListener;
use alacritty_terminal::term::Config;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

use super::*;

const HOST: &str = "Mac-Mini.local";

fn file(path: &str) -> Option<Target> {
    Some(Target::File { path: PathBuf::from(path), reveal: false })
}

#[test]
fn only_web_mail_and_local_file_schemes_pass() {
    assert_eq!(parse_with_host("javascript:alert(1)", HOST), None);
    assert_eq!(parse_with_host("ftp://example.com/x", HOST), None);
    assert_eq!(parse_with_host("file://otherhost/x", HOST), None);
    assert_eq!(parse_with_host("FILE:///tmp", HOST), file("/tmp"));
    assert_eq!(parse_with_host("file://localhost/tmp", HOST), file("/tmp"));
    assert_eq!(parse_with_host("file://mac-mini/tmp", HOST), file("/tmp"));
    assert_eq!(parse_with_host("file://MAC-MINI.LOCAL/tmp", HOST), file("/tmp"));
    assert_eq!(parse_with_host("HTTPS://example.com", HOST), Some(Target::Web("https://example.com".into())));
    assert_eq!(parse_with_host("mailto:a@b.c", HOST), Some(Target::Web("mailto:a@b.c".into())));
}

#[test]
fn rejects_whitespace_and_control_characters() {
    assert_eq!(parse_with_host("https://a.com/x y", HOST), None);
    assert_eq!(parse_with_host("https://a.com/\x1b[0m", HOST), None);
    assert_eq!(parse_with_host("file:///tmp/a\nb", HOST), None);
}

#[test]
fn decodes_file_paths() {
    assert_eq!(parse_with_host("file:///tmp/a%20b%C3%A9", HOST), file("/tmp/a b\u{e9}"));
    assert_eq!(parse_with_host("file:///tmp/a%00b", HOST), None);
    assert_eq!(parse_with_host("file:///tmp/a%zz", HOST), None);
    assert_eq!(parse_with_host("file:///tmp/a%2", HOST), None);
    assert_eq!(parse_with_host("file://relative", HOST), None);
    assert_eq!(parse_with_host("file:relative/path", HOST), None);
}

#[test]
fn reveal_only_for_folders_programs_and_scripts() {
    let dir = std::env::temp_dir().join(format!("purr-links-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exec = dir.join("run");
    let command = dir.join("x.command");
    let notes = dir.join("notes.txt");
    for f in [&exec, &command, &notes] {
        std::fs::write(f, "x").unwrap();
    }
    std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reveal = |p: &Path| reveal_only(p, &std::fs::metadata(p).unwrap());
    let results = (reveal(&dir), reveal(&exec), reveal(&command), reveal(&notes));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(results, (true, true, true, false));
}

#[test]
fn resolve_drops_missing_files() {
    assert_eq!(resolve(Target::File { path: "/nonexistent/purr-links".into(), reveal: false }), None);
}

fn term_with(bytes: &[u8]) -> Term<VoidListener> {
    let mut term = Term::new(Config::default(), &TermSize::new(40, 5), VoidListener);
    Processor::<StdSyncHandler>::new().advance(&mut term, bytes);
    term
}

fn point(col: usize) -> Point {
    Point::new(Line(0), Column(col))
}

#[test]
fn finds_osc8_links() {
    let term = term_with(b"\x1b]8;;https://example.com\x1b\\click me\x1b]8;;\x1b\\ after");
    let link = link_at(&term, point(2)).unwrap();
    assert_eq!(link.uri, "https://example.com");
    for col in 0..8 {
        assert!(link.span.contains(&term.grid()[point(col)], point(col)), "col {col}");
    }
    assert!(!link.span.contains(&term.grid()[point(9)], point(9)));
    assert!(link_at(&term, point(9)).is_none());
}

#[test]
fn falls_back_to_urls_in_the_text() {
    let term = term_with(b"see https://example.com/x now");
    let link = link_at(&term, point(10)).unwrap();
    assert_eq!(link.uri, "https://example.com/x");
    assert!(link.span.contains(&term.grid()[point(4)], point(4)));
    assert!(!link.span.contains(&term.grid()[point(2)], point(2)));
    assert!(link_at(&term, point(1)).is_none());
}

#[test]
fn follows_urls_across_wrapped_rows() {
    // 40 columns: "go " and the first 37 characters of the URL fill row 0, the rest wraps onto row 1.
    let url = "https://example.com/a/very/long/path/that/wraps?q=1";
    let term = term_with(format!("go {url} done\r\nhttps://next.example").as_bytes());
    let at = |line, col| Point::new(Line(line), Column(col));
    for p in [at(0, 3), at(0, 39), at(1, 0), at(1, 13)] {
        let link = link_at(&term, p).unwrap_or_else(|| panic!("{p:?}"));
        assert_eq!(link.uri, url);
        assert!(link.span.contains(&term.grid()[at(1, 5)], at(1, 5)));
        assert!(!link.span.contains(&term.grid()[at(0, 1)], at(0, 1)));
        assert!(!link.span.contains(&term.grid()[at(1, 15)], at(1, 15)));
    }
    // A hard newline ends the line: the next row's URL is its own.
    assert_eq!(link_at(&term, at(2, 3)).unwrap().uri, "https://next.example");
}
