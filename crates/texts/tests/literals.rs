//! No text for the user is written in code (`docs/specs/texts.md`).
//!
//! It reads the tokens of every source file and stops at each string that looks like words. Logs,
//! messages of a panic, code of the debug driver and `texts::untranslated("...")` are left out.
//! `texts/not-moved.txt` lists the files whose texts are still in code, and only gets shorter.

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Crates that show nothing to a user of the app: tools, build steps and bindings.
const NO_TEXTS: [&str; 11] = [
    "computegraph",
    "computegraph_macros",
    "opencascade-sys",
    "replay-check",
    "shots",
    "signaling",
    "text-catalog",
    "texts",
    "texts_macros",
    "wasm-libc",
    "web-check",
];

/// Macros whose words go to a log or a developer.
const FOR_DEVELOPERS: [&str; 26] = [
    "assert",
    "assert_eq",
    "assert_ne",
    "compile_error",
    "concat",
    "dbg",
    "debug",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "env",
    "eprintln",
    "error",
    "include_bytes",
    "include_str",
    "info",
    "log",
    "option_env",
    "panic",
    "print",
    "println",
    "todo",
    "trace",
    "unimplemented",
    "unreachable",
    "warn",
];

/// Functions whose words go to a log or a developer, and the marker for words no user sees or
/// that are the same in every language.
const NOT_SHOWN: [&str; 4] = ["expect", "expect_err", "debug_struct", "untranslated"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Found {
    line: usize,
    text: String,
}

/// What a file holds: its texts, and the modules only the debug driver has.
#[derive(Default)]
struct Read {
    found: Vec<Found>,
    debug_modules: Vec<String>,
}

fn read(source: &str) -> Read {
    let tokens: TokenStream = source
        .parse()
        .expect("a source of the app has valid tokens");
    let mut read = Read::default();
    walk(tokens, &mut read);
    read
}

fn walk(tokens: TokenStream, read: &mut Read) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let next = tokens.get(at + 1);
        match (token, next) {
            (TokenTree::Punct(hash), Some(TokenTree::Group(attribute)))
                if hash.as_char() == '#' && attribute.delimiter() == Delimiter::Bracket =>
            {
                at += 2;
                if is_for_debug_driver(attribute) {
                    at = skip_item(&tokens, at, read);
                } else {
                    walk_attribute(attribute, read);
                }
                continue;
            }
            (TokenTree::Punct(hash), Some(TokenTree::Punct(bang)))
                if hash.as_char() == '#' && bang.as_char() == '!' =>
            {
                at += 3;
                continue;
            }
            (TokenTree::Ident(name), Some(TokenTree::Punct(bang)))
                if bang.as_char() == '!' && FOR_DEVELOPERS.contains(&&*name.to_string()) =>
            {
                at += 3;
                continue;
            }
            (TokenTree::Ident(name), Some(TokenTree::Group(_)))
                if NOT_SHOWN.contains(&&*name.to_string()) =>
            {
                at += 2;
                continue;
            }
            (TokenTree::Group(group), _) => walk(group.stream(), read),
            (TokenTree::Literal(literal), _) => {
                let written = literal.to_string();
                let text = written.trim_start_matches(['r', '#']).trim_end_matches('#');
                let text = text
                    .strip_prefix('"')
                    .and_then(|text| text.strip_suffix('"'));
                if let Some(text) = text.filter(|text| looks_like_words(text)) {
                    read.found.push(Found {
                        line: literal.span().start().line,
                        text: text.to_owned(),
                    });
                }
            }
            _ => {}
        }
        at += 1;
    }
}

fn is_for_debug_driver(attribute: &Group) -> bool {
    let said = attribute.stream().to_string().replace(' ', "");
    said == "cfg(debug_driver)"
}

/// Where the item that starts at `at` ends.
fn skip_item(tokens: &[TokenTree], mut at: usize, read: &mut Read) -> usize {
    if let [TokenTree::Ident(kind), TokenTree::Ident(name)] = &tokens[at..tokens.len().min(at + 2)]
    {
        if kind == "mod" {
            read.debug_modules.push(name.to_string());
        }
    }
    while let Some(token) = tokens.get(at) {
        at += 1;
        match token {
            TokenTree::Punct(end) if matches!(end.as_char(), ';' | ',') => break,
            TokenTree::Group(body) if body.delimiter() == Delimiter::Brace => break,
            _ => {}
        }
    }
    at
}

/// Of the attributes only `#[error("...")]` of `thiserror` is shown.
fn walk_attribute(attribute: &Group, read: &mut Read) {
    let mut tokens = attribute.stream().into_iter();
    if let (Some(TokenTree::Ident(name)), Some(TokenTree::Group(said))) =
        (tokens.next(), tokens.next())
    {
        if name == "error" {
            walk(said.stream(), read);
        }
    }
}

/// Whether a string is likely a text: two words, a word that starts like a sentence or a label,
/// or words beside a gap. A single small word may be a name for code, so it passes.
fn looks_like_words(text: &str) -> bool {
    let mut bare = String::new();
    let mut depth = 0;
    for letter in text.replace("\\n", " ").replace("\\u{", "{").chars() {
        match letter {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            letter if depth == 0 => bare.push(letter),
            _ => {}
        }
    }
    let is_word = |word: &str| {
        let word = word.trim_matches(|letter: char| !letter.is_alphanumeric());
        word.len() > 1
            && word
                .chars()
                .all(|letter| letter.is_alphabetic() || letter == '\'')
    };
    let words = bare.split_whitespace().filter(|word| is_word(word)).count();
    let mut letters = bare.trim_start().chars();
    let label = letters.next().is_some_and(char::is_uppercase)
        && letters.next().is_some_and(char::is_lowercase);
    let beside_gap = bare.len() < text.len() && bare.contains(' ') && words > 0;
    words > 1 || label || beside_gap
}

fn sources(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the crates can be read") {
        let path = entry.expect("the crates can be read").path();
        if path.is_dir() {
            sources(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// The files with texts in them, by their path from the top of the repository.
fn files_with_texts() -> Vec<(String, Vec<Found>)> {
    let root = root();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).expect("the crates can be read") {
        let path = entry.expect("the crates can be read").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !NO_TEXTS.contains(&&*name) && path.join("src").is_dir() {
            sources(&path.join("src"), &mut files);
        }
    }
    files.sort();
    let mut debug_files = Vec::new();
    let mut found = Vec::new();
    for path in files {
        let source = std::fs::read_to_string(&path).expect("a source is text");
        let read = read(&source);
        // The files of `mod name;` lie beside `lib.rs` and `mod.rs`, else in a folder.
        let own = path.file_stem().unwrap_or_default().to_string_lossy();
        let beside = path.parent().expect("a file lies in a folder");
        let folder = match &*own {
            "lib" | "main" | "mod" => beside.to_owned(),
            own => beside.join(own),
        };
        for module in read.debug_modules {
            debug_files.push(folder.join(format!("{module}.rs")));
            debug_files.push(folder.join(module));
        }
        found.push((path, read.found));
    }
    let found = found.into_iter().filter(|(path, texts)| {
        let debug = debug_files.iter().any(|debug| path.starts_with(debug));
        !debug && !texts.is_empty()
    });
    let named = found.map(|(path, texts)| {
        let path = path.strip_prefix(&root).expect("the file lies below it");
        (path.to_string_lossy().replace('\\', "/"), texts)
    });
    named.collect()
}

#[test]
fn no_text_is_written_in_code() {
    let list = std::fs::read_to_string(root().join("texts/not-moved.txt"));
    let list = list.expect("the list lies beside the catalog");
    let lines = list.lines().map(str::trim);
    let not_moved: BTreeSet<&str> = lines
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let files = files_with_texts();

    let mut texts = Vec::new();
    for (path, found) in &files {
        if !not_moved.contains(path.as_str()) {
            texts.extend((found.iter()).map(|f| format!("{path}:{}: {:?}", f.line, f.text)));
        }
    }
    assert!(
        texts.is_empty(),
        "These texts belong into texts/en/<area>.ftl (docs/specs/texts.md). \
         Around one that no user sees put texts::untranslated(..).\n{}",
        texts.join("\n")
    );

    let with_texts: BTreeSet<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    let done: Vec<&str> = not_moved.difference(&with_texts).copied().collect();
    assert!(
        done.is_empty(),
        "These files have no text in code anymore, or are gone. Take them off texts/not-moved.txt:\n{}",
        done.join("\n")
    );
}

#[test]
fn only_words_for_the_user_are_found() {
    let source = r##"//! Some words about the file.
        const TITLE: &str = "App settings";
        const NAME_ID: &str = "settings-name";
        #[error("The file is gone.")]
        #[doc = "Some words for developers."]
        struct Gone;
        fn shown(name: &str) {
            log::warn!("The folder is gone: {name}");
            name.parse().expect("the name was checked above");
            text(format!("{name} uses it"));
            text(texts::untranslated("Fira Sans"));
            row![label("Length unit"), size("{}", 1), "mm"];
            path("{root}/projects");
        }
        #[cfg(debug_driver)]
        fn debug() { say("Not for the user"); }
        #[cfg(debug_driver)]
        mod debug_parts;
        fn last() { say("Cancel"); say(r"Close it"); }
    "##;
    let read = read(source);
    let texts: Vec<&str> = read.found.iter().map(|found| found.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "App settings",
            "The file is gone.",
            "{name} uses it",
            "Length unit",
            "Cancel",
            "Close it"
        ]
    );
    assert_eq!(read.found[1].line, 4);
    assert_eq!(read.debug_modules, ["debug_parts"]);
}
