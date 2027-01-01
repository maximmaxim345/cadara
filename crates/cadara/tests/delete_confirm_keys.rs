//! Enter and Esc answer the delete confirm of the Projects tab and reach nothing behind it.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The page of a new project with three Part documents and no tabs, the row of Untitled 3
/// selected.
fn third_document_selected() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    for _ in 0..3 {
        shell.msg("newdoc");
        shell.msg("tab:0");
    }
    for tab in [3, 2, 1] {
        shell.msg(&format!("closetab:{tab}"));
    }
    shell.msg("tab:0");
    shell.msg("seldoc:2");
    assert!(shell.shows_text("3 documents"));
    shell
}

#[test]
fn enter_on_the_delete_confirm_deletes_the_document_instead_of_opening_it() {
    let mut shell = third_document_selected();
    shell.key("Delete");
    assert!(shell.shows_text("Delete Untitled 3?"), "the confirm opens");

    shell.key("Enter");

    assert_eq!(shell.tab_kind(), None, "the Projects tab stays on screen");
    assert!(
        !shell.shows_text("Delete Untitled 3?"),
        "the confirm closes"
    );
    assert!(shell.shows_text("2 documents"), "the document is deleted");
}

#[test]
fn escape_on_the_delete_confirm_keeps_the_document() {
    let mut shell = third_document_selected();
    shell.key("Delete");

    shell.key("Escape");

    assert!(
        !shell.shows_text("Delete Untitled 3?"),
        "the confirm closes"
    );
    assert!(shell.shows_text("3 documents"), "the document stays");
}

#[test]
fn enter_on_the_delete_confirm_of_a_project_deletes_it() {
    let mut shell = third_document_selected();
    shell.msg("delproject:0");
    let folder = shell.projects_dir().join("New project");
    let question =
        "Delete the project New project and the 3 documents inside it? It will be moved to the Trash.";
    assert!(shell.shows_text(question), "the confirm opens");

    shell.key("Enter");

    assert_eq!(shell.tab_kind(), None, "no document opens");
    assert!(!shell.shows_text(question), "the confirm closes");
    assert!(!shell.shows_text("3 documents"), "the project is deleted");
    // Windows moves no folder to the Recycle Bin while a file in it is open.
    assert_eq!(shell.file_banner(), None);
    assert!(!folder.exists());
}
