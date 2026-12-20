//! What the tips of Undo and Redo and the notice of an undo name in a Part and an Assembly.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

fn names(part: &WorkspaceHarness) -> (Option<String>, Option<String>) {
    part.history_names()
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn the_tips_of_a_parameter_change_name_the_value_it_set() {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:a=20");
    assert_eq!(names(&part), (some("setting a to 20 mm"), None));

    part.msg("editparamvalue:a");
    part.msg("paramexpr:32");
    part.msg("paramcommit");
    assert_eq!(names(&part), (some("setting a to 32 mm"), None));

    assert_eq!(
        part.undo_notice(false),
        some("Undid setting a to 32 mm"),
        "the notice names the change too"
    );
    assert_eq!(
        names(&part),
        (some("setting a to 20 mm"), some("setting a to 32 mm"))
    );
}

#[test]
fn the_tips_of_an_assembly_parameter_change_name_the_value_it_set() {
    let mut assembly = WorkspaceHarness::assembly();
    assembly.msg("addparam:gap=5");
    assembly.msg("editparamvalue:gap");
    assembly.msg("paramexpr:8");
    assembly.msg("paramcommit");
    assert_eq!(names(&assembly), (some("setting gap to 8 mm"), None));
    assert_eq!(
        assembly.undo_notice(false),
        some("Undid setting gap to 8 mm")
    );
    assert_eq!(
        names(&assembly),
        (some("setting gap to 5 mm"), some("setting gap to 8 mm"))
    );
}
