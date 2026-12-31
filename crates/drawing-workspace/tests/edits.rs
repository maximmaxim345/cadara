//! The workspace builds no change of a drawing itself. Each one comes from a call of
//! `drawing_module::tool`, which the commands of assistants call too, so both write the same.

use std::path::{Path, PathBuf};

/// The types a change is built from. The workspace names none of them, under no alias either,
/// since an alias, an import or a call of a trait names one first.
const BUILDS: [&str; 8] = [
    "DrawingTransaction",
    "SheetChange",
    "ViewChange",
    "DimensionChange",
    "NoteChange",
    "PartsTableChange",
    "DataSection",
    "new_transaction",
];

/// Where the name of a change is allowed, for the names of undo steps: two imports and one call.
const READS: [&str; 3] = [
    "use drawing_module::{Drawing, DrawingModule, DrawingTransaction, Scale, TitleField};",
    "let named = DrawingTransaction::naming(changes)?;",
    "use module::DataSection;",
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

/// The lines of `source` that name a change, but for comments and, in the file that `reads` the
/// names of undo steps, the lines of [`READS`].
fn named(source: &str, reads: bool) -> Vec<(usize, &str)> {
    (1..)
        .zip(source.lines().map(str::trim))
        .filter(|(_, line)| !line.starts_with("//"))
        .filter(|(_, line)| BUILDS.iter().any(|name| line.contains(name)))
        .filter(|(_, line)| !(reads && READS.contains(line)))
        .collect()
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
        let reads = *file == root.join("boundary.rs");
        for (line, code) in named(&source, reads) {
            built.push(format!("{}:{line}: {code}", file.display()));
        }
    }
    assert!(
        built.is_empty(),
        "{} lines name a change outside of `drawing_module::tool`:\n{}",
        built.len(),
        built.join("\n")
    );
}

#[test]
fn a_change_is_found_however_it_is_named() {
    for code in [
        "commit(DrawingTransaction::RemoveNote(id))",
        "let change = ViewChange::SetPlace(at);",
        "use drawing_module::DrawingTransaction::{AddNote, RemoveNote};",
        "use drawing_module::DrawingTransaction::*;",
        "use drawing_module::DrawingTransaction as Tx;",
        "type Tx = DrawingTransaction;",
        "commit(DrawingTransaction::\n    RemoveNote(id))",
        "commit(<Drawing as DataSection>::Args::RemoveSheet(id))",
        "open(\"https://example.org\"); commit(DrawingTransaction::RemoveNote(id))",
    ] {
        assert_eq!(named(code, true).len(), 1, "{code}");
    }
    for code in READS {
        assert!(named(code, true).is_empty(), "{code}");
        assert_eq!(named(code, false).len(), 1, "{code}");
    }
    assert!(named("// A `ViewChange` comes from the tool.", false).is_empty());
}
