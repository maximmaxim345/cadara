//! The Assembly workspace driven without a window, through the debug driver's messages.
#![cfg(debug_driver)]

use assembly_module::session::AssemblyDraft;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;

fn draft(assembly: &WorkspaceHarness) -> Option<AssemblyDraft> {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    data.session_data.draft.clone()
}

#[test]
fn undo_after_cancel_reopens_the_draft_with_its_typed_value_and_undo_step() {
    let mut assembly = WorkspaceHarness::assembly();
    // `insertsrc` counts the documents by name, so `Part` follows `Assembly`.
    assembly.msg("insertsrc:1");
    assembly.msg("value:x=10");
    let typed = draft(&assembly).expect("Insert opens a draft");
    let mark = assembly.project().history_mark();
    assembly.msg("cancel");
    assert_eq!(draft(&assembly), None, "Cancel closes the draft");

    assembly.msg("undo");

    assert_eq!(draft(&assembly), Some(typed));
    assert_eq!(
        assembly.project().history_mark(),
        mark,
        "the assembly's own history stays"
    );
}

#[test]
fn closing_the_tab_keeps_an_open_insert_draft_for_the_reopened_tab() {
    let mut assembly = WorkspaceHarness::assembly();
    assembly.msg("insertsrc:1");
    assembly.msg("value:x=10");
    let open = draft(&assembly).expect("Insert opens a draft");

    assembly.reopen();

    assert_eq!(draft(&assembly), Some(open));
    assert!(
        assembly.has_dialog(),
        "the reopened tab shows the draft's dialog"
    );
}
