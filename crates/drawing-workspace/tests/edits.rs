//! The workspace builds no change of a drawing itself. Each one comes from a call of
//! `drawing_module::tool`, which the commands of assistants call too, so both write the same.

use std::path::{Path, PathBuf};

/// What names a change where one is built. Reading one, as the names of undo steps do, needs none.
const BUILDS: [&str; 7] = [
    "DrawingTransaction::[A-Z]",
    "DrawingTransaction as",
    "SheetChange",
    "ViewChange",
    "DimensionChange",
    "NoteChange",
    "new_transaction",
];

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the sources are there") {
        let path = entry.expect("the folder can be read").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            found.push(path);
        }
    }
}

/// How often `code` builds a change by `name`.
fn count(code: &str, name: &str) -> usize {
    let (name, variant) = (name.strip_suffix("[A-Z]")).map_or((name, false), |name| (name, true));
    code.match_indices(name)
        .filter(|(at, _)| {
            let next = code[at + name.len()..].chars().next();
            !variant || next.is_some_and(char::is_uppercase)
        })
        .count()
}

#[test]
fn every_change_of_a_drawing_comes_from_the_tool() {
    let mut files = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&root, &mut files);
    assert!(files.len() > 20, "the sources moved: {files:?}");
    let mut built = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file).expect("a source is text");
        for (line, code) in (1..).zip(source.lines()) {
            let code = code.split("//").next().unwrap_or_default();
            for name in BUILDS {
                for _ in 0..count(code, name) {
                    built.push(format!("{}:{line}: {}", file.display(), code.trim()));
                }
            }
        }
    }
    assert!(
        built.is_empty(),
        "{} changes built outside of `drawing_module::tool`:\n{}",
        built.len(),
        built.join("\n")
    );
}

#[test]
fn a_built_change_is_counted_and_a_read_one_is_not() {
    let counted = |code| -> usize { BUILDS.iter().map(|name| count(code, name)).sum() };
    assert_eq!(counted("commit(DrawingTransaction::RemoveNote(id))"), 1);
    assert_eq!(counted("let change = ViewChange::SetPlace(at);"), 1);
    assert_eq!(counted("let named = DrawingTransaction::naming(all)?;"), 0);
}
