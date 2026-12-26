//! What a translator reads: every text has a note, and every text is one the app shows.

use std::path::{Path, PathBuf};
use text_catalog::{read_area, Area};

/// What a text can be, the first words of its note.
const KINDS: [&str; 16] = [
    "Button",
    "Error",
    "Heading",
    "Hint",
    "Label",
    "Link",
    "Menu entry",
    "Name",
    "Notice",
    "Placeholder",
    "Question",
    "Search words",
    "Sentence",
    "State",
    "Tab",
    "Tip",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every area of the catalog with its name.
fn areas() -> Vec<(String, Area)> {
    let folder = root().join("texts");
    let files = std::fs::read_dir(folder.join("en")).expect("the catalog has English");
    let mut areas: Vec<(String, Area)> = files
        .map(|file| {
            let path = file.expect("the folder can be read").path();
            let name = path.file_stem().and_then(|name| name.to_str());
            let name = name.expect("an area has a plain name").to_owned();
            let area = read_area(&folder, &name).expect("the file was just listed");
            (name, area)
        })
        .collect();
    areas.sort_by(|a, b| a.0.cmp(&b.0));
    areas
}

#[test]
fn every_text_has_a_note_for_translators() {
    let mut lacking = Vec::new();
    for (area, read) in areas() {
        lacking.extend(read.flaws.iter().map(ToString::to_string));
        for text in &read.texts {
            let at = format!("texts/en/{area}.ftl:{}: {}", text.line, text.id);
            if !KINDS.iter().any(|kind| text.note.starts_with(kind)) {
                lacking.push(format!("{at}: the note starts with one of {KINDS:?}"));
            }
            if text.note.split_whitespace().count() < 5 {
                lacking.push(format!("{at}: the note says where the text shows"));
            }
            let gaps = text.gaps.iter();
            let gaps = gaps.filter(|gap| !gap.explained.contains("for example"));
            lacking.extend(gaps.map(|gap| {
                format!(
                    "{at}: the line of ${} ends with \"for example\" and one",
                    gap.name
                )
            }));
        }
    }
    assert!(lacking.is_empty(), "\n{}", lacking.join("\n"));
}

/// Each text that says click has the words for a finger beside it.
#[test]
fn a_text_that_says_click_has_words_for_a_finger() {
    let mut lacking = Vec::new();
    for (area, read) in areas() {
        for text in &read.texts {
            let said = format!("{:?}", text.english.words).to_lowercase();
            let mouse = ["click", "press enter"]
                .iter()
                .any(|word| said.contains(word));
            if mouse && text.english.touch.is_none() {
                lacking.push(format!("texts/en/{area}.ftl:{}: {}", text.line, text.id));
            }
        }
    }
    assert!(lacking.is_empty(), "\n{}", lacking.join("\n"));
}

#[test]
fn every_text_is_used() {
    let mut code = String::new();
    read_sources(&root().join("crates"), &mut code);
    let areas = areas();
    let mut catalog = String::new();
    for (area, _) in &areas {
        let file = root().join("texts/en").join(format!("{area}.ftl"));
        catalog.push_str(&std::fs::read_to_string(file).expect("the file was just read"));
    }
    let mut unused = Vec::new();
    for (area, read) in &areas {
        for text in &read.texts {
            let function = format!("::{}", text.id.replace(['-', '.'], "_"));
            let named = format!("{{ {} }}", text.id);
            if !holds(&code, &function) && !catalog.contains(&named) {
                unused.push(format!("texts/en/{area}.ftl:{}: {}", text.line, text.id));
            }
        }
    }
    assert!(
        unused.is_empty(),
        "nothing shows these, delete them:\n{}",
        unused.join("\n")
    );
}

/// Whether `code` holds `name`, not only as the start of a longer one.
fn holds(code: &str, name: &str) -> bool {
    code.match_indices(name).any(|(at, _)| {
        let after = code[at + name.len()..].chars().next();
        after.is_none_or(|next| !next.is_alphanumeric() && next != '_')
    })
}

/// Adds the sources of all crates but their tests to `code`.
fn read_sources(folder: &Path, code: &mut String) {
    for entry in std::fs::read_dir(folder).expect("the crates can be read") {
        let path = entry.expect("the crates can be read").path();
        if path.is_dir() {
            if !path.ends_with("tests") {
                read_sources(&path, code);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            code.push_str(&std::fs::read_to_string(&path).expect("a source is text"));
        }
    }
}

/// Lists what each language lacks, which stops nothing:
/// `cargo nextest run -p texts --test notes translations --no-capture`.
#[test]
fn translations_that_lack_something_are_listed() {
    for (area, read) in areas() {
        for lack in &read.untranslated {
            println!("{area}: {lack}");
        }
    }
}
