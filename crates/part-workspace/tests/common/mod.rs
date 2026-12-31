//! Finds the sources of a workspace that name a kind of change, for the tests that keep the changes
//! in the tools of `modeling_module::tool`. `modeling-workspace` uses it too.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![root.clone()];
    let mut files: Vec<PathBuf> = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("the sources are there") {
            let path = entry.expect("the folder can be read").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files
        .into_iter()
        .map(|path| {
            let name = path.strip_prefix(&root).expect("it lies in the sources");
            let text = std::fs::read_to_string(&path).expect("a source is text");
            (name.to_string_lossy().replace('\\', "/"), code(&text))
        })
        .collect()
}

/// `text` without its comments.
fn code(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// What follows `word` in `text`, wherever it stands as a word of its own.
pub fn after<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = &'a str> {
    text.match_indices(word)
        .filter(|(at, _)| !text[..*at].ends_with(is_word))
        .map(|(at, _)| &text[at + word.len()..])
        .filter(|rest| !rest.starts_with(is_word))
}

/// The names `text` gives `changes`, a type of changes.
fn names<'a>(text: &'a str, changes: &'a str) -> BTreeSet<&'a str> {
    let renamed = after(text, changes).filter_map(|rest| {
        let name = rest.trim_start().strip_prefix("as ")?.trim_start();
        name.split(|c| !is_word(c)).next()
    });
    let aliases = text.match_indices("type ").filter_map(|(at, _)| {
        let (name, meaning) = text[at + "type ".len()..].split_once('=')?;
        let meaning = meaning.split(';').next()?;
        (after(meaning, changes).next().is_some()).then(|| name.trim())
    });
    std::iter::once(changes)
        .chain(renamed)
        .chain(aliases)
        .collect()
}

/// How often `text` names a kind of `changes`, also through an import of the kinds themselves.
pub fn kinds_named(text: &str, changes: &str) -> usize {
    names(text, changes)
        .into_iter()
        .flat_map(|name| after(text, name))
        .filter_map(|rest| rest.trim_start().strip_prefix("::"))
        .filter(|rest| {
            let kind = rest.trim_start();
            kind.starts_with(|c: char| c.is_uppercase() || c == '{' || c == '*')
        })
        .count()
}

/// The files whose text holds one of what `count` counts.
pub fn files(count: impl Fn(&str) -> usize) -> BTreeSet<String> {
    sources()
        .into_iter()
        .filter(|(_, text)| count(text) > 0)
        .map(|(file, _)| file)
        .collect()
}

/// The files of `places`, without their reasons.
pub fn allowed(places: &[(&str, &str)]) -> BTreeSet<String> {
    places.iter().map(|(file, _)| (*file).to_owned()).collect()
}
