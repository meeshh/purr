//! The file tree in [2]: folders first, single-child chains collapsed into one row, closed folders hiding
//! what is inside.

use std::collections::{BTreeMap, HashSet};

use crate::git::status::FileEntry;

/// One row of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// A folder, or a chain of single-child folders as "a/b". `path` is the full path of the innermost one.
    Dir { path: String, name: String, depth: usize, open: bool },
    /// A file, as an index into the status's files.
    File { index: usize, depth: usize },
}

struct Entry<'a> {
    index: usize,
    parts: Vec<&'a str>,
}

struct Builder<'a> {
    closed: &'a HashSet<String>,
    out: Vec<Node>,
}

/// The tree rows for `files`; the children of a folder in `closed` are left out.
pub fn build(files: &[FileEntry], closed: &HashSet<String>) -> Vec<Node> {
    let entries: Vec<Entry> =
        files.iter().enumerate().map(|(index, f)| Entry { index, parts: f.path.split('/').filter(|p| !p.is_empty()).collect() }).collect();
    let all: Vec<&Entry> = entries.iter().filter(|e| !e.parts.is_empty()).collect();
    let mut b = Builder { closed, out: Vec::new() };
    b.level(&all, 0, 0);
    b.out
}

impl Builder<'_> {
    fn level(&mut self, items: &[&Entry], at: usize, depth: usize) {
        let mut dirs: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
        let mut files: Vec<&Entry> = Vec::new();
        for e in items {
            if e.parts.len() > at + 1 {
                dirs.entry(e.parts[at]).or_default().push(*e);
            } else {
                files.push(*e);
            }
        }
        for group in dirs.values() {
            let end = chain_end(group, at);
            let path = group[0].parts[..end].join("/");
            let open = !self.closed.contains(&path);
            self.out.push(Node::Dir { name: group[0].parts[at..end].join("/"), path, depth, open });
            if open {
                self.level(group, end, depth + 1);
            }
        }
        files.sort_by_key(|e| e.parts[at]);
        self.out.extend(files.iter().map(|e| Node::File { index: e.index, depth }));
    }
}

/// How far the single-child chain starting at component `at` runs: the index after its last folder.
fn chain_end(group: &[&Entry], at: usize) -> usize {
    let mut end = at + 1;
    while group.iter().all(|e| e.parts.len() > end + 1 && e.parts[end] == group[0].parts[end]) {
        end += 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::status::FileKind;

    fn files(paths: &[&str]) -> Vec<FileEntry> {
        paths.iter().map(|p| FileEntry { path: p.to_string(), orig: None, x: '.', y: 'M', kind: FileKind::Tracked }).collect()
    }

    fn dir(path: &str, name: &str, depth: usize, open: bool) -> Node {
        Node::Dir { path: path.into(), name: name.into(), depth, open }
    }

    #[test]
    fn folders_come_first_and_chains_collapse() {
        let f = files(&["z.txt", "a/b/c.txt", "a/b/d.txt", "m/x.txt", "m/y/z.txt", "b.txt"]);
        let nodes = build(&f, &HashSet::new());
        assert_eq!(
            nodes,
            vec![
                dir("a/b", "a/b", 0, true),
                Node::File { index: 1, depth: 1 },
                Node::File { index: 2, depth: 1 },
                dir("m", "m", 0, true),
                dir("m/y", "y", 1, true),
                Node::File { index: 4, depth: 2 },
                Node::File { index: 3, depth: 1 },
                Node::File { index: 5, depth: 0 },
                Node::File { index: 0, depth: 0 },
            ]
        );
    }

    #[test]
    fn closed_folders_hide_their_children() {
        let f = files(&["a/b/c.txt", "a/b/d.txt", "e.txt"]);
        let closed: HashSet<String> = ["a/b".to_string()].into();
        let nodes = build(&f, &closed);
        assert_eq!(nodes, vec![dir("a/b", "a/b", 0, false), Node::File { index: 2, depth: 0 }]);
    }

    #[test]
    fn a_folder_with_a_file_and_a_folder_does_not_collapse() {
        let f = files(&["a/f.txt", "a/b/c.txt"]);
        let nodes = build(&f, &HashSet::new());
        assert_eq!(nodes[0], dir("a", "a", 0, true));
        assert_eq!(nodes[1], dir("a/b", "b", 1, true));
    }
}
