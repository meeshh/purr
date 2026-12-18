//! Snippets: saved commands and prompts that the palette types into the active pane. `purr snippet` keeps them in
//! `snippets.toml` in purr's config directory; the app only reads that file, each time the palette opens.

use std::io::Read;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The longest snippet `purr snippet add` takes from stdin.
const MAX_TEXT: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    pub text: String,
    /// Press Return after typing it.
    pub run: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct File {
    snippets: Vec<Snippet>,
}

fn path() -> Option<PathBuf> {
    crate::dirs::config_dir().map(|d| d.join("snippets.toml"))
}

/// The saved snippets, by name. A missing or broken file has none.
pub fn load() -> Vec<Snippet> {
    let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else { return Vec::new() };
    toml::from_str::<File>(&text).map(|f| f.snippets).unwrap_or_default()
}

fn save(snippets: Vec<Snippet>) -> Result<(), String> {
    let path = path().ok_or("no HOME")?;
    let text = toml::to_string_pretty(&File { snippets }).map_err(|e| e.to_string())?;
    crate::files::write_atomic(&path, &text, 0o600).map_err(|e| format!("cannot save {}: {e}", path.display()))
}

/// Adds `s`, replacing a snippet of the same name, and keeps the list sorted by name.
fn add(list: &mut Vec<Snippet>, s: Snippet) {
    list.retain(|o| o.name != s.name);
    list.push(s);
    list.sort_by_key(|s| s.name.to_lowercase());
}

/// One line per snippet: its name, whether it runs, and its text with line breaks shown as `⏎`.
fn listing(list: &[Snippet]) -> String {
    let lines: Vec<String> =
        list.iter().map(|s| format!("{}\t{}\t{}", s.name, if s.run { "runs" } else { "types" }, s.text.replace('\n', "⏎"))).collect();
    lines.join("\n")
}

/// The palette's row for a snippet: its name and the start of its text.
pub fn label(s: &Snippet) -> String {
    const PREVIEW: usize = 40;
    let one_line = s.text.replace('\n', " ⏎ ");
    let mut preview: String = one_line.chars().take(PREVIEW).collect();
    if one_line.chars().count() > PREVIEW {
        preview.push('…');
    }
    format!("Snippet: {} · {preview}", s.name)
}

const USAGE: &str = "usage: purr snippet add <name> [--run] <text>…   (text - reads stdin)
       purr snippet rm <name>
       purr snippet list";

/// `purr snippet add|rm|list`.
pub fn cli(rest: &[&str]) -> Result<String, String> {
    match rest {
        ["list"] => Ok(listing(&load())),
        ["rm", name] => {
            let mut list = load();
            let before = list.len();
            list.retain(|s| s.name != *name);
            if list.len() == before {
                return Err(format!("no snippet named {name}"));
            }
            save(list).map(|()| String::new())
        }
        ["add", name, words @ ..] if !words.is_empty() && !name.is_empty() => {
            let run = words.first() == Some(&"--run");
            let words = if run { &words[1..] } else { words };
            let text = if words == ["-"] { read_stdin()? } else { words.join(" ") };
            if text.is_empty() {
                return Err(USAGE.to_string());
            }
            let mut list = load();
            add(&mut list, Snippet { name: (*name).to_string(), text, run });
            save(list).map(|()| String::new())
        }
        _ => Err(USAGE.to_string()),
    }
}

fn read_stdin() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin().take(MAX_TEXT).read_to_string(&mut text).map_err(|e| format!("cannot read stdin: {e}"))?;
    Ok(text.trim_end_matches('\n').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snip(name: &str, text: &str, run: bool) -> Snippet {
        Snippet { name: name.into(), text: text.into(), run }
    }

    #[test]
    fn add_replaces_and_sorts() {
        let mut list = Vec::new();
        add(&mut list, snip("test", "cargo test", true));
        add(&mut list, snip("Review", "review the diff\nthen summarise", false));
        add(&mut list, snip("test", "cargo test --locked", true));
        assert_eq!(list, vec![snip("Review", "review the diff\nthen summarise", false), snip("test", "cargo test --locked", true)]);
        assert_eq!(listing(&list), "Review\ttypes\treview the diff⏎then summarise\ntest\truns\tcargo test --locked");
    }

    #[test]
    fn file_round_trip() {
        let file = File { snippets: vec![snip("a", "x\ny", true)] };
        assert_eq!(toml::from_str::<File>(&toml::to_string_pretty(&file).unwrap()).unwrap(), file);
        assert_eq!(toml::from_str::<File>("").unwrap(), File::default());
    }

    #[test]
    fn labels_preview_the_text() {
        assert_eq!(label(&snip("t", "cargo test", true)), "Snippet: t · cargo test");
        let long = label(&snip("p", &"x".repeat(50), false));
        assert!(long.ends_with('…') && long.chars().count() == "Snippet: p · ".chars().count() + 41);
    }

    #[test]
    fn usage_errors() {
        assert!(cli(&[]).is_err());
        assert!(cli(&["add", "name"]).is_err());
        assert!(cli(&["add", "name", "--run"]).is_err());
    }
}
