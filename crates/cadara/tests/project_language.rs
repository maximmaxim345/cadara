//! The project library changes language while project names on disk stay as written.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

texts::area!(words, "projects");

#[test]
fn the_open_page_and_the_next_import_follow_the_language() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("language:test");
    assert!(shell.shows_text(words::projects_recent()));
    assert!(shell.shows_text(words::projects_new_project()));
    assert!(shell.shows_text(words::projects_import()));
    shell.msg("recent");
    assert!(shell.shows_text(words::projects_no_recent_documents()));
    shell.msg("recent");

    shell.msg("newproject:Personal");
    assert!(shell.projects_dir().join("New project").is_dir());
    assert!(shell.shows_text(words::projects_empty()));
    assert!(shell.shows_text(&words::projects_documents(0_u32)));
    assert!(shell.shows_text(words::projects_save_copy()));
    shell.msg("editdescription");
    assert!(shell.shows_text(words::projects_description_hint()));
    shell.msg("submitdraft");
    shell.msg("newtag");
    assert!(shell.shows_text(words::projects_tag_hint()));
    shell.msg("leavedraft");

    let gone = shell.projects_dir().join("Gone.cadara");
    shell.import_archive(&gone);
    workspace_kit::background::finish();
    shell.settle();
    let failure = words::projects_import_failed("The file could not be read.");
    assert_eq!(shell.file_banner(), Some(failure.as_str()));

    shell.msg("language:en");
    assert!(shell.shows_text("Save a copy"));
    assert!(shell.shows_text("New project"));
}
