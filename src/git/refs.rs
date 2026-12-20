//! Branches, remote branches, commits and stashes, each read with a format string purr can split safely.

use super::Repo;

/// How many commits the commits section lists.
pub const LOG_LIMIT: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    /// git's "ahead 2, behind 1", "gone", or empty.
    pub track: String,
    pub when: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub author: String,
    pub when: String,
    pub subject: String,
    pub parents: usize,
    /// Not on the upstream yet.
    pub unpushed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    /// `stash@{0}`, what git commands take.
    pub name: String,
    pub subject: String,
}

pub fn branches(repo: &Repo) -> Result<Vec<Branch>, String> {
    let format = "--format=%(HEAD)%00%(refname:short)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(committerdate:relative)";
    let out = repo.git(&["for-each-ref", "--sort=-committerdate", format, "refs/heads"])?;
    Ok(parse_branches(&out))
}

pub fn parse_branches(out: &str) -> Vec<Branch> {
    out.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\0').collect();
            let [head, name, upstream, track, when] = f[..] else { return None };
            Some(Branch {
                name: name.to_string(),
                current: head == "*",
                upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
                track: track.to_string(),
                when: when.to_string(),
            })
        })
        .collect()
}

/// Remote branches as `origin/main`, without the remotes' `HEAD` pointers.
pub fn remote_branches(repo: &Repo) -> Result<Vec<String>, String> {
    let out = repo.git(&["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)%00%(symref)", "refs/remotes"])?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (name, symref) = l.split_once('\0')?;
            symref.is_empty().then(|| name.to_string())
        })
        .collect())
}

/// The commits behind HEAD, newest first; empty in a repository with no commits.
/// With a `base`, only the commits after it (`base..HEAD`).
pub fn commits(repo: &Repo, has_upstream: bool, base: Option<&str>) -> Result<Vec<Commit>, String> {
    let limit = format!("-n{LOG_LIMIT}");
    let rev = base.map_or_else(|| "HEAD".to_string(), |b| format!("{b}..HEAD"));
    let out = match repo.git(&["log", &limit, "--format=%H%x00%h%x00%an%x00%ar%x00%s%x00%P%x1e", &rev]) {
        Ok(out) => out,
        Err(e) if e.contains("does not have any commits") || e.contains("unknown revision") => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let unpushed = if has_upstream { repo.git(&["rev-list", "@{upstream}..HEAD"]).unwrap_or_default() } else { String::new() };
    let mut list = parse_commits(&out);
    for c in &mut list {
        c.unpushed = !has_upstream || unpushed.lines().any(|h| h == c.hash);
    }
    Ok(list)
}

pub fn parse_commits(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|rec| {
            let f: Vec<&str> = rec.trim_start_matches('\n').split('\0').collect();
            let [hash, short, author, when, subject, parents] = f[..] else { return None };
            Some(Commit {
                hash: hash.to_string(),
                short: short.to_string(),
                author: author.to_string(),
                when: when.to_string(),
                subject: subject.to_string(),
                parents: parents.split_whitespace().count(),
                unpushed: false,
            })
        })
        .collect()
}

pub fn stashes(repo: &Repo) -> Result<Vec<Stash>, String> {
    let out = repo.git(&["stash", "list", "--format=%gd%x00%s"])?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (name, subject) = l.split_once('\0')?;
            Some(Stash { name: name.to_string(), subject: subject.to_string() })
        })
        .collect())
}

/// Two letters for an author, as the commits section shows them: "Jane Doe" is "JD", "meeshh" is "me".
pub fn initials(author: &str) -> String {
    let words: Vec<&str> = author.split_whitespace().collect();
    match words[..] {
        [] => String::new(),
        [one] => one.chars().take(2).collect(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect::<String>().to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_branches() {
        let out = "*\0main\0origin/main\0ahead 1\u{0}2 hours ago\n \0feature/x\0\0\u{0}3 days ago\n";
        let b = parse_branches(out);
        assert_eq!(b.len(), 2);
        assert!(b[0].current);
        assert_eq!(b[0].upstream.as_deref(), Some("origin/main"));
        assert_eq!(b[0].track, "ahead 1");
        assert_eq!(b[1].name, "feature/x");
        assert_eq!(b[1].upstream, None);
    }

    #[test]
    fn parses_commits() {
        let out = "aaaa\0aa\0Jane Doe\u{0}2 hours ago\0fix: a\0pppp\x1e\nbbbb\0bb\0Jo\u{0}1 day ago\0merge\0p1 p2\x1e\n";
        let c = parse_commits(out);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].subject, "fix: a");
        assert_eq!(c[1].parents, 2);
    }

    #[test]
    fn author_initials() {
        assert_eq!(initials("Jane van Doe"), "JD");
        assert_eq!(initials("meeshh"), "me");
        assert_eq!(initials(""), "");
    }
}
