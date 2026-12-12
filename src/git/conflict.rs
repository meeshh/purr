//! Merge conflict markers in a file: where each conflict is, and the file with one of them resolved.

use std::ops::Range;

/// Which side of a conflict to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Ours,
    Theirs,
    Both,
}

/// One conflict, as line indices: `start` is the `<<<<<<<` line, `end` the `>>>>>>>` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub start: usize,
    pub end: usize,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
}

fn marker(line: &str, ch: char) -> bool {
    let line = line.trim_end_matches(['\n', '\r']);
    let bytes = line.as_bytes();
    let c = ch as u8;
    bytes.len() >= 7 && bytes[..7].iter().all(|b| *b == c) && bytes.get(7).is_none_or(|b| *b == b' ')
}

/// Where the conflicts are. A conflict missing its end marker is not one. The `|||||||` base section of
/// diff3 style is skipped over.
pub fn find(text: &str) -> Vec<Conflict> {
    let mut found = Vec::new();
    // (start, ours end, separator)
    let mut open: Option<(usize, Option<usize>, Option<usize>)> = None;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        open = match open {
            _ if marker(line, '<') => Some((i, None, None)),
            Some((s, None, None)) if marker(line, '|') => Some((s, Some(i), None)),
            Some((s, base, None)) if marker(line, '=') => Some((s, base.or(Some(i)), Some(i))),
            Some((s, Some(ours_end), Some(sep))) if marker(line, '>') => {
                found.push(Conflict { start: s, end: i, ours: s + 1..ours_end, theirs: sep + 1..i });
                None
            }
            other => other,
        };
    }
    found
}

/// The text with conflict number `index` replaced by the side(s) `pick` keeps. None if there is no such one.
pub fn resolve(text: &str, index: usize, pick: Pick) -> Option<String> {
    let conflict = find(text).into_iter().nth(index)?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len());
    out.extend(lines[..conflict.start].iter().copied());
    if matches!(pick, Pick::Ours | Pick::Both) {
        out.extend(lines[conflict.ours.clone()].iter().copied());
    }
    if matches!(pick, Pick::Theirs | Pick::Both) {
        out.extend(lines[conflict.theirs.clone()].iter().copied());
    }
    out.extend(lines[conflict.end + 1..].iter().copied());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\nz\n";

    #[test]
    fn finds_a_plain_conflict() {
        let c = find(PLAIN);
        assert_eq!(c, [Conflict { start: 1, end: 5, ours: 2..3, theirs: 4..5 }]);
    }

    #[test]
    fn plain_picks() {
        assert_eq!(resolve(PLAIN, 0, Pick::Ours).unwrap(), "a\nours\nz\n");
        assert_eq!(resolve(PLAIN, 0, Pick::Theirs).unwrap(), "a\ntheirs\nz\n");
        assert_eq!(resolve(PLAIN, 0, Pick::Both).unwrap(), "a\nours\ntheirs\nz\n");
        assert_eq!(resolve(PLAIN, 1, Pick::Ours), None);
    }

    #[test]
    fn diff3_base_is_never_kept() {
        let text = "<<<<<<< HEAD\nours\n||||||| base\nold\n=======\ntheirs\n>>>>>>> topic\n";
        let c = find(text);
        assert_eq!(c, [Conflict { start: 0, end: 6, ours: 1..2, theirs: 5..6 }]);
        assert_eq!(resolve(text, 0, Pick::Both).unwrap(), "ours\ntheirs\n");
    }

    #[test]
    fn crlf_survives() {
        let text = "a\r\n<<<<<<< HEAD\r\nours\r\n=======\r\ntheirs\r\n>>>>>>> t\r\nz\r\n";
        assert_eq!(resolve(text, 0, Pick::Theirs).unwrap(), "a\r\ntheirs\r\nz\r\n");
    }

    #[test]
    fn no_trailing_newline_survives() {
        let text = "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> t\nlast";
        assert_eq!(resolve(text, 0, Pick::Ours).unwrap(), "ours\nlast");
        let end = "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> t";
        assert_eq!(resolve(end, 0, Pick::Theirs).unwrap(), "theirs\n");
    }

    #[test]
    fn resolves_the_middle_of_several() {
        let text =
            "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n<<<<<<< a\n3\n=======\n4\n>>>>>>> b\nmid2\n<<<<<<< a\n5\n=======\n6\n>>>>>>> b\n";
        assert_eq!(find(text).len(), 3);
        let out = resolve(text, 1, Pick::Theirs).unwrap();
        assert_eq!(find(&out).len(), 2);
        assert!(out.contains("mid\n4\nmid2\n"));
    }

    #[test]
    fn an_unfinished_conflict_is_not_one() {
        assert!(find("<<<<<<< HEAD\nours\n=======\ntheirs\n").is_empty());
        assert!(find("plain\n").is_empty());
    }
}
