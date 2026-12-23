//! The card of an open project follows the changes made on its project page, and the keys that page reads.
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

/// The page of a project whose first of two documents is selected.
fn page_with_a_selected_document() -> ShellHarness {
    let mut shell = project_with_two_documents();
    shell.msg("openproject:0");
    let texts = shell.texts();
    let edited = texts.iter().find(|text| text.starts_with("edited "));
    shell.click_text(edited.expect("the row tells its last edit"));
    shell
}

#[test]
fn enter_in_the_delete_question_deletes_and_opens_no_document() {
    let mut shell = page_with_a_selected_document();
    shell.msg("deldoc:0");
    let question = shell.delete_question();
    assert_eq!(question.as_deref(), Some("Delete Untitled 1?"));

    shell.key("Enter");
    assert_eq!(
        shell.delete_question(),
        None,
        "Enter left the question open"
    );
    assert!(
        shell.shows_text("1 document"),
        "Enter left the project's page or deleted no document"
    );
}

#[test]
fn delete_leaves_the_document_behind_the_question_of_its_project_alone() {
    let mut shell = page_with_a_selected_document();
    shell.msg("delproject:0");
    shell.key("Delete");
    assert_eq!(
        shell.delete_question(),
        None,
        "Delete asked about the document behind the question"
    );
}
