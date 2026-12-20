//! The card of an open project on the Projects page follows the changes made on its project page.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The shell on the home page, listing a new project with two Part documents.
fn project_with_two_documents() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell.msg("nav:0");
    assert!(shell.shows_text("2 documents"));
    shell
}

#[test]
fn the_card_counts_a_document_deleted_on_the_project_page() {
    let mut shell = project_with_two_documents();
    shell.msg("openproject:0");
    shell.msg("deldoc:1");
    shell.msg("confirmdel");
    shell.msg("nav:0");
    assert!(
        shell.shows_text("1 document"),
        "the card kept the deleted document"
    );
}

#[test]
fn the_card_counts_a_document_restored_by_undo() {
    let mut shell = project_with_two_documents();
    shell.msg("openproject:0");
    shell.msg("deldoc:1");
    shell.msg("confirmdel");
    shell.msg("nav:0");
    shell.msg("openproject:0");
    shell.msg("undo");
    shell.msg("nav:0");
    assert!(
        shell.shows_text("2 documents"),
        "the card missed the restored document"
    );
}
