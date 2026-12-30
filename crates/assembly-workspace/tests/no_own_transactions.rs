//! The workspace writes to an assembly through the tools of `assembly-module` alone
//! (`docs/architecture.md` section 3.4). This reads its sources and stops at each change of an
//! assembly or of a part named there.

use std::collections::BTreeMap;
use std::path::Path;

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

/// How often a file may name a change, and why it does. The names are only read there.
const ALLOWED: [(&str, usize, &str); 1] = [(
    "document.rs",
    53,
    "names what Undo and Redo do from the log",
)];

/// Recording a change directly, which `ItemTool`'s `record` and `HostWrites` do for the workspace.
const RECORD: &str = ".apply_persistent(";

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

/// The names `code` gives a type of changes: its own and those of `use ... as ...`.
fn names(code: &str) -> Vec<String> {
    let mut names: Vec<String> = CHANGES.iter().map(|&name| name.to_owned()).collect();
    for change in CHANGES {
        let alias = format!("{change} as ");
        for (at, _) in code.match_indices(&alias) {
            let rest = code[at + alias.len()..].chars();
            names.push(rest.take_while(|c| c.is_alphanumeric()).collect());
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

#[test]
fn no_change_is_built_outside_a_tool() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = std::fs::read_dir(&sources).expect("the crate has sources");
    let mut found = BTreeMap::new();
    for file in files {
        let path = file.expect("a source can be listed").path();
        assert!(
            path.is_file(),
            "{path:?} is a folder, which this test does not read"
        );
        let name = path.file_name().expect("a file has a name");
        let source = std::fs::read_to_string(&path).expect("a source can be read");
        let code = code(&source);
        let count = changes_in(&code) + code.matches(RECORD).count();
        if count > 0 {
            found.insert(name.to_string_lossy().into_owned(), count);
        }
    }
    let allowed: BTreeMap<String, usize> = ALLOWED
        .iter()
        .map(|(file, count, _)| ((*file).to_owned(), *count))
        .collect();
    assert_eq!(
        found, allowed,
        "A change of an assembly is built in the workspace (left) beside those allowed (right). \
         Move the edit into a tool of `assembly-module` (docs/architecture.md section 3.4), or, \
         where the workspace only reads a change, set the count in ALLOWED."
    );
}

#[test]
fn a_change_is_found_however_it_is_written() {
    let one = "let tx = AssemblyTransaction::RemoveJoint(id);";
    assert_eq!(changes_in(&code(one)), 1);
    let renamed = "use AssemblyTransaction as T;\nlet tx = T::RemoveJoint(id);";
    assert_eq!(changes_in(&code(renamed)), 1);
    assert_eq!(changes_in(&code("use a::JointChange::*;")), 1);
    assert_eq!(
        changes_in(&code("// AssemblyTransaction::RemoveJoint(id)")),
        0
    );
    assert_eq!(changes_in(&code("AssemblyTransaction::start_in(mm)")), 0);
}
