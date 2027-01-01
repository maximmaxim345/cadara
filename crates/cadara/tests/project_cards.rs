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
    // Edits are told apart by the second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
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

/// The projects folder of [`project_with_two_documents`], with a stored picture of the documents
/// `pictured` names, `Untitled 1` being the older one.
fn stored_pictures(shell: &mut ShellHarness, pictured: &[&str]) {
    let view = {
        shell.msg("openproject:0");
        shell.msg("opendoc:0");
        shell.project_view().expect("a document is open")
    };
    shell.quit();
    for document in view.documents().filter(|d| pictured.contains(&&*d.name())) {
        let file = storage::layout::thumbnail_path(
            shell.projects_dir(),
            std::path::Path::new("New project"),
            document.primary(),
            project::BranchId::main(),
        );
        std::fs::create_dir_all(file.parent().expect("the file lies in a folder"))
            .expect("the folder is writable");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([90, 100, 140, 255]))
            .save(&file)
            .expect("the picture is writable");
    }
    shell.restart();
}

#[test]
fn the_card_shows_the_most_recently_edited_document_that_has_a_picture() {
    for (pictured, shown) in [
        (&["Untitled 1"][..], Some("Untitled 1")),
        (&["Untitled 2"], Some("Untitled 2")),
        (&["Untitled 1", "Untitled 2"], Some("Untitled 2")),
        (&[], None),
    ] {
        let mut shell = project_with_two_documents();
        stored_pictures(&mut shell, pictured);
        assert_eq!(
            shell.card_picture("New project").as_deref(),
            shown,
            "with pictures of {pictured:?}"
        );
    }
}

#[test]
fn a_new_document_leaves_the_picture_on_the_card() {
    let mut shell = project_with_two_documents();
    stored_pictures(&mut shell, &["Untitled 2"]);
    shell.msg("openproject:0");
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell.msg("nav:0");
    assert!(shell.shows_text("3 documents"));
    assert_eq!(
        shell.card_picture("New project").as_deref(),
        Some("Untitled 2")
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

#[test]
fn the_card_has_its_pencil_as_soon_as_the_tab_with_an_open_dialog_closed() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    shell.msg("tab:0");
    shell.msg("nav:0");
    let mark = |shell: &ShellHarness| {
        let left = |text: &str| shell.text_bounds(text).expect("the card shows").x;
        left("New project") - left("1 document")
    };
    let without = mark(&shell);
    shell.msg("tab:1");
    shell.workspace_msg("add:sketch");
    shell.msg("closetab:1");
    shell.msg("nav:0");
    assert!(
        mark(&shell) > without + 10.0,
        "the pencil moves the name of the card to the right"
    );
}

#[test]
fn a_document_brought_back_by_undo_is_among_the_recent_ones_again() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    shell.msg("tab:0");
    let listed = |shell: &mut ShellHarness| {
        shell.msg("recent");
        let listed = shell.shows_text("Recent documents");
        shell.msg("recent");
        listed
    };
    assert!(listed(&mut shell));
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    assert!(!listed(&mut shell), "a deleted document is no recent one");
    shell.msg("undo");
    assert!(listed(&mut shell), "the document is back where it was");
}

#[test]
fn a_new_collection_on_a_phone_says_how_to_make_it_without_keys() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.click_text("+ New collection");
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let texts = shell.texts();
    assert!(!texts.iter().any(|t| t.contains("Esc")), "{texts:?}");
    assert!(
        shell.shows_text("Tap outside the field to create it."),
        "{texts:?}"
    );
}

#[test]
fn a_folder_delete_question_stays_on_its_project() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/no-example");
    let mut shell = ShellHarness::with_projects(&folder);
    shell.resize(1440.0, 900.0);
    for name in ["Arm", "Leg"] {
        shell.msg("newproject:Personal");
        shell.msg("newdoc:Parts");
        shell.msg(&format!("docname:{name}"));
        shell.msg("doccommit");
        shell.msg("tab:0");
        shell.msg("nav:0");
    }
    shell.msg("openproject:0");
    shell.msg("delfolder:Parts");
    let question = shell.delete_question();
    assert_eq!(
        question.as_deref(),
        Some("Delete Parts and the document inside it?")
    );
    shell.window_key("ArrowLeft", Some("alt"));
    assert_eq!(shell.delete_question(), question);

    // Even a direct page change cannot carry the deletion to the other Parts folder.
    shell.msg("nav:0");
    shell.msg("openproject:1");
    assert_eq!(shell.delete_question(), None);
    shell.key("Enter");
    assert_eq!(shell.folders(), [("/Parts".to_owned(), false)]);
    assert_eq!(shell.document_names().len(), 1);

    // Nor does it wait behind a document tab.
    shell.msg("opendoc:0");
    shell.msg("tab:0");
    shell.msg("delfolder:Parts");
    assert!(shell.delete_question().is_some());
    shell.msg("tab:1");
    shell.msg("tab:0");
    assert_eq!(shell.delete_question(), None);
    shell.key("Enter");
    assert_eq!(shell.folders(), [("/Parts".to_owned(), false)]);
}
