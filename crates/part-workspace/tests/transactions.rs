//! The workspace writes a part through the tools of `modeling_module::tool` alone. Its sources name
//! a kind of transaction only where they read one, which this checks (`docs/architecture.md` section
//! 3.3, The step tool).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The files that name transactions and why none of them builds one.
const READS: [(&str, &str); 3] = [
    (
        "draft.rs",
        "finds the change in the history that deleted a step",
    ),
    (
        "history.rs",
        "names the changes Undo and Redo reach, for their tips",
    ),
    (
        "material_dialog.rs",
        "names the bodies whose material a change set, for the tip of Undo",
    ),
];

/// What writes a transaction into the part or into the open draft.
const WAYS: [&str; 4] = [
    "apply_persistent",
    "EditDraft",
    "CheckpointDraft",
    "record_edits",
];

/// The files that write a transaction without the `Writes` of a tool.
const DIRECT_WRITES: [(&str, &str); 1] = [(
    "numbers.rs",
    "the units of the assembly around an inline part, a change of the assembly",
)];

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
fn after<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = &'a str> {
    text.match_indices(word)
        .filter(|(at, _)| !text[..*at].ends_with(is_word))
        .map(|(at, _)| &text[at + word.len()..])
        .filter(|rest| !rest.starts_with(is_word))
}

/// The names `text` gives the transactions of a part.
fn names(text: &str) -> BTreeSet<&str> {
    let renamed = after(text, "ModelingTransaction").filter_map(|rest| {
        let name = rest.trim_start().strip_prefix("as ")?.trim_start();
        name.split(|c| !is_word(c)).next()
    });
    let aliases = text.match_indices("type ").filter_map(|(at, _)| {
        let (name, meaning) = text[at + "type ".len()..].split_once('=')?;
        let meaning = meaning.split(';').next()?;
        (after(meaning, "ModelingTransaction").next().is_some()).then(|| name.trim())
    });
    std::iter::once("ModelingTransaction")
        .chain(renamed)
        .chain(aliases)
        .collect()
}

/// How often `text` names a kind of transaction, also through an import of the kinds themselves.
fn kinds_named(text: &str) -> usize {
    names(text)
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
fn files(count: impl Fn(&str) -> usize) -> BTreeSet<String> {
    sources()
        .into_iter()
        .filter(|(_, text)| count(text) > 0)
        .map(|(file, _)| file)
        .collect()
}

fn allowed(places: &[(&str, &str)]) -> BTreeSet<String> {
    places.iter().map(|(file, _)| (*file).to_owned()).collect()
}

#[test]
fn no_transaction_of_a_part_is_built_in_the_workspace() {
    assert_eq!(
        files(kinds_named),
        allowed(&READS),
        "a change of a part is built by a tool of `modeling_module::tool`. A place that only reads \
         a transaction is added to `READS`"
    );
}

#[test]
fn no_change_is_written_around_the_tools() {
    assert_eq!(
        files(|text| { WAYS.into_iter().map(|way| after(text, way).count()).sum() }),
        allowed(&DIRECT_WRITES),
        "the `Writes` of a tool are committed whole. Another way is added to `DIRECT_WRITES`"
    );
}

#[test]
fn a_transaction_built_under_any_name_counts() {
    for text in [
        "x(ModelingTransaction::Suppress { step_id })",
        "ModelingTransaction::\n    Rename(rename)",
        "use a::ModelingTransaction as T; T::Rename(rename)",
        "use a::{ModelingTransaction as T, B}; T::Rename(rename)",
        "type Tx = ModelingTransaction; Tx::Rename(rename)",
        "use a::ModelingTransaction::{Rename};",
        "use a::ModelingTransaction::*;",
    ] {
        assert_eq!(kinds_named(text), 1, "{text}");
    }
    for text in [
        "fn a(edits: Vec<ModelingTransaction>)",
        "ModelingTransaction::start_in(length)",
        "MyModelingTransaction::Rename(rename)",
        "change.transaction::<ModelingModule>()",
    ] {
        assert_eq!(kinds_named(text), 0, "{text}");
    }
}
