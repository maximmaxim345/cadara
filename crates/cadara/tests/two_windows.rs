//! Two windows of the app saving one project both keep their edits.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The body of the project log in the folder `project`, as JSON text.
fn stored_body(project: &std::path::Path) -> String {
    let stored = std::fs::read(storage::layout::log_path(project)).expect("the project is saved");
    String::from_utf8(project::format::decode(&stored).expect("a project log")).expect("JSON")
}

fn rename_document(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

#[test]
fn a_window_whose_save_finds_another_windows_log_joins_it_and_writes_both_edits() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("save");
    let project = first.projects_dir().join("New project");

    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");

    rename_document(&mut first, "Bracket_first");
    first.msg("save");
    assert!(stored_body(&project).contains("Bracket first"));

    rename_document(&mut second, "Bracket_second");
    second.msg("save");
    let body = stored_body(&project);
    assert!(
        body.contains("Bracket first"),
        "the first window's edit stays"
    );
    assert!(
        body.contains("Bracket second"),
        "the second window's edit is written"
    );
}

#[test]
fn a_project_let_go_after_its_save_found_another_windows_log_keeps_both_edits() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("save");
    let project = first.projects_dir().join("New project");

    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");

    rename_document(&mut first, "Bracket_first");
    first.msg("save");

    rename_document(&mut second, "Bracket_second");
    second.msg("closetab:1");
    second.msg("nav:0");
    let body = stored_body(&project);
    assert!(
        body.contains("Bracket first"),
        "the first window's edit stays"
    );
    assert!(
        body.contains("Bracket second"),
        "the second window's edit is written"
    );
}

#[test]
fn an_older_window_meeting_an_upgraded_log_keeps_its_edits_as_a_copy() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("save");
    let root = first.projects_dir().to_path_buf();
    let project = root.join("New project");

    std::env::set_var("CADARA_DEBUG_NEWER_VERSIONS", "1");
    let mut newer = first.another_window();
    std::env::remove_var("CADARA_DEBUG_NEWER_VERSIONS");
    let mut older = first.another_window();
    for window in [&mut newer, &mut older] {
        window.resize(1280.0, 800.0);
        window.msg("openproject:0");
        window.msg("opendoc:0");
    }

    rename_document(&mut newer, "Bracket_newer");
    newer.msg("save");
    let upgraded = std::fs::read(storage::layout::log_path(&project)).expect("saved");
    assert!(
        project.join("backups").is_dir(),
        "the upgrade kept the old log"
    );

    rename_document(&mut older, "Bracket_older");
    older.msg("save");
    assert_eq!(
        std::fs::read(storage::layout::log_path(&project)).expect("saved"),
        upgraded,
        "the older window leaves the upgraded log"
    );
    let copies: Vec<std::path::PathBuf> = std::fs::read_dir(&root)
        .expect("the projects folder lists")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("New project ("))
        })
        .collect();
    assert_eq!(copies.len(), 1, "one copy beside it: {copies:?}");
    assert!(stored_body(&copies[0]).contains("Bracket older"));
}

/// The window on the page of a new project it has saved.
fn on_a_saved_project() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("save");
    shell
}

/// Another window on the page of the project as `shell` saved it last.
fn beside(shell: &ShellHarness) -> ShellHarness {
    let mut other = shell.another_window();
    other.resize(1440.0, 900.0);
    other.msg("openproject:0");
    other
}

fn describe(shell: &mut ShellHarness, text: &str) {
    shell.msg("editdescription");
    shell.msg(&format!("draft:{text}"));
    shell.msg("submitdraft");
}

fn tag(shell: &mut ShellHarness, tag: &str) {
    shell.msg("newtag");
    shell.msg(&format!("draft:{tag}"));
    shell.msg("submitdraft");
    shell.key("Escape");
}

#[test]
fn a_description_field_left_unchanged_keeps_what_another_window_wrote_meanwhile() {
    let mut first = on_a_saved_project();
    describe(&mut first, "Engine");
    first.msg("save");
    let mut second = beside(&first);
    describe(&mut second, "Pump");
    second.msg("save");

    first.msg("newfolder:Drawings");
    first.msg("editdescription");
    first.msg("save");
    first.msg("submitdraft");
    assert!(first.shows_text("Pump"), "the old text went over it");
    describe(&mut first, "Engine");
    assert!(first.shows_text("Engine"), "a text typed anew counts");
}

#[test]
fn a_collection_field_left_unchanged_keeps_what_another_window_wrote_meanwhile() {
    let mut first = on_a_saved_project();
    let mut second = beside(&first);
    first.msg("nav:1");
    second.msg("nav:1");
    first.msg("editdescription");
    describe(&mut second, "Things for the house");
    // Moving a project lists the projects folder anew and leaves the page and its field.
    first.msg("movetocollection:0:Personal");
    first.msg("submitdraft");
    assert!(first.shows_text("Things for the house"));
}

#[test]
fn the_first_description_of_one_window_and_the_first_tags_of_both_are_all_kept() {
    let mut first = on_a_saved_project();
    let mut second = beside(&first);
    describe(&mut first, "Engine");
    tag(&mut first, "PLA");
    tag(&mut second, "Gift");
    first.msg("save");
    second.msg("save");
    for text in ["Engine", "PLA", "Gift"] {
        assert!(second.shows_text(text), "{text} is lost");
    }
    let third = beside(&first);
    for text in ["Engine", "PLA", "Gift"] {
        assert!(third.shows_text(text), "{text} is not in the file");
    }
}

#[test]
fn undo_of_the_first_description_keeps_the_tag_another_window_added() {
    let mut first = on_a_saved_project();
    describe(&mut first, "Engine");
    first.msg("save");
    let mut second = beside(&first);
    tag(&mut second, "PLA");
    second.msg("save");
    first.msg("undo");
    first.msg("save");
    assert!(!first.shows_text("Engine"));
    assert!(first.shows_text("PLA"), "Undo took the other window's tag");
}
