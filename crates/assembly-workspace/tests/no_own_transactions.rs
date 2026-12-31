//! The workspace writes to an assembly through the tools of `assembly-module` alone
//! (`docs/architecture.md` section 3.4). This reads its sources and stops at each change of an
//! assembly or of a part named there.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The changes the log keeps.
const CHANGES: [&str; 7] = [
    "AssemblyTransaction",
    "InstanceChange",
    "JointChange",
    "InstancePatternChange",
    "MotionLinkChange",
    "ExplosionChange",
    "ModelingTransaction",
];

/// The file that names what Undo and Redo do from the log. It only reads the changes there.
const READS: &str = "undo_names.rs";

/// Recording a change directly, which `ItemTool`'s `record` and `HostWrites` do for the workspace.
const RECORD: [&str; 2] = [".apply_persistent(", "::apply_persistent("];

/// `source` without its comments.
fn code(source: &str) -> String {
    let lines = source.lines().map(|line| {
        let comment = line.find("//").filter(|at| !line[..*at].ends_with(':'));
        comment.map_or(line, |at| &line[..at])
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Whether `code` goes on with `word` at `at`, not within a longer name.
fn is_word(code: &str, at: usize, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    !code[..at].ends_with(part) && !code[at + word.len()..].starts_with(part)
}

/// The names `code` gives a type of changes: its own and those of `use ... as ...` and
/// `type ... = ...`.
fn names(code: &str) -> Vec<String> {
    let mut names: Vec<String> = CHANGES.iter().map(|&name| name.to_owned()).collect();
    for change in CHANGES {
        let alias = format!("{change} as ");
        for (at, _) in code.match_indices(&alias) {
            let rest = code[at + alias.len()..].chars();
            names.push(rest.take_while(|c| c.is_alphanumeric()).collect());
        }
        for (at, _) in code.match_indices(&format!("{change};")) {
            // A path can lead up to the type.
            let line = code[..at].rsplit(['\n', ';']).next().unwrap_or_default();
            let named = line
                .split_once("type ")
                .and_then(|(_, rest)| rest.split_once(" ="));
            names.extend(named.map(|(name, _)| name.to_owned()));
        }
    }
    names
}

/// How often `code` names a variant of a change or takes them all in.
fn changes_in(code: &str) -> usize {
    let named = |name: &String| {
        let mentions = code.match_indices(name.as_str());
        let mentions = mentions.filter(|(at, _)| is_word(code, *at, name));
        let after = mentions.filter_map(|(at, _)| code[at + name.len()..].strip_prefix("::"));
        after
            .filter(|rest| rest.starts_with(|c: char| c.is_uppercase() || c == '*' || c == '{'))
            .count()
    };
    names(code).iter().map(named).sum()
}

/// The files in `folder` and in the folders within it.
fn files(folder: &Path) -> Vec<PathBuf> {
    let listed = std::fs::read_dir(folder).expect("a folder of sources can be listed");
    let paths = listed.map(|file| file.expect("a source can be listed").path());
    let within = paths.flat_map(|path| {
        if path.is_dir() {
            files(&path)
        } else {
            vec![path]
        }
    });
    within.collect()
}

#[test]
fn no_change_is_built_outside_a_tool() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeSet::new();
    for path in files(&sources) {
        let name = path.file_name().expect("a file has a name");
        let source = std::fs::read_to_string(&path).expect("a source can be read");
        let code = code(&source);
        let records = RECORD.iter().any(|call| code.contains(call));
        assert!(
            name != READS || !records,
            "{READS} only reads changes and records none"
        );
        if changes_in(&code) > 0 || records {
            found.insert(name.to_string_lossy().into_owned());
        }
    }
    assert_eq!(
        found,
        BTreeSet::from([READS.to_owned()]),
        "A change of an assembly is built in the workspace (left) outside the file that reads \
         them (right). Move the edit into a tool of `assembly-module` \
         (docs/architecture.md section 3.4)."
    );
}

#[test]
fn a_change_is_found_however_it_is_written() {
    let one = "let tx = AssemblyTransaction::RemoveJoint(id);";
    assert_eq!(changes_in(&code(one)), 1);
    let renamed = "use AssemblyTransaction as T;\nlet tx = T::RemoveJoint(id);";
    assert_eq!(changes_in(&code(renamed)), 1);
    let aliased = "pub type Tx = assembly::AssemblyTransaction;\nlet tx = Tx::RemoveJoint(id);";
    assert_eq!(changes_in(&code(aliased)), 1);
    assert_eq!(changes_in(&code("use a::JointChange::*;")), 1);
    assert_eq!(
        changes_in(&code("// AssemblyTransaction::RemoveJoint(id)")),
        0
    );
    assert_eq!(changes_in(&code("AssemblyTransaction::start_in(mm)")), 0);
}
