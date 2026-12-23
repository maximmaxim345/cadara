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
        let file = storage::layout::thumbnail_path(shell.projects_dir(), document.primary());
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
