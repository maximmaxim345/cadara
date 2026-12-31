//! The workspace writes a part through the tools of `modeling_module::tool` alone. Its sources name
//! a kind of transaction or of sketch change only where they read one, which this checks (`docs/architecture.md` section
//! 3.3, The step tool).

mod common;

use common::{after, allowed, files, kinds_named};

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

/// The files that name changes of a sketch and why none of them builds one a sketch keeps.
const SKETCH_READS: [(&str, &str); 4] = [
    (
        "constraint_tool.rs",
        "names the constraints that a repeated constraint tool keeps",
    ),
    (
        "sketch_polygons.rs",
        "finds the polygon the tool drew, whose side count the next one takes",
    ),
    (
        "sketch_texts.rs",
        "finds the text the tool placed, to open its dialog",
    ),
    (
        "suggestions.rs",
        "tries a constraint on a copy of the sketch to see whether it takes freedom",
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

#[test]
fn no_transaction_of_a_part_is_built_in_the_workspace() {
    assert_eq!(
        files(|text| kinds_named(text, "ModelingTransaction")),
        allowed(&READS),
        "a change of a part is built by a tool of `modeling_module::tool`. A place that only reads \
         a transaction is added to `READS`"
    );
}

#[test]
fn no_change_of_a_sketch_is_built_in_the_workspace() {
    assert_eq!(
        files(|text| kinds_named(text, "SketchChange")),
        allowed(&SKETCH_READS),
        "a change of a sketch is built by a tool of `modeling_module::tool` or drawn in the view. \
         A place that only reads one or tries it on a copy is added to `SKETCH_READS`"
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
        assert_eq!(kinds_named(text, "ModelingTransaction"), 1, "{text}");
    }
    for text in [
        "fn a(edits: Vec<ModelingTransaction>)",
        "ModelingTransaction::start_in(length)",
        "MyModelingTransaction::Rename(rename)",
        "change.transaction::<ModelingModule>()",
    ] {
        assert_eq!(kinds_named(text, "ModelingTransaction"), 0, "{text}");
    }
}
