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

#[test]
fn every_join_tells_of_itself_also_after_the_notice_of_an_earlier_one_was_closed() {
    let notice =
        "This project was also saved from another window. Its changes and yours are both kept.";
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("save");

    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");

    rename_document(&mut first, "Bracket_A");
    first.msg("save");
    rename_document(&mut second, "Bracket_B");
    second.msg("save");
    assert_eq!(
        second.file_banner(),
        Some(notice),
        "the first join tells of itself"
    );
    second.close_banner();
    assert_eq!(second.file_banner(), None);

    rename_document(&mut first, "Bracket_C");
    first.msg("save");
    rename_document(&mut second, "Bracket_D");
    second.msg("save");
    assert!(
        stored_body(&second.projects_dir().join("New project")).contains("Bracket C"),
        "the second window joined the first one's later edit"
    );
    assert_eq!(
        second.file_banner(),
        Some(notice),
        "the later join tells of itself too"
    );
}

#[test]
fn a_tab_closed_since_another_window_deleted_its_document_says_which_one() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    rename_document(&mut first, "Bracket");
    first.msg("tab:0");
    first.msg("newdoc");
    rename_document(&mut first, "Plate");
    first.msg("save");

    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    let bracket = second.tab_data();
    second.msg("tab:0");
    second.msg("opendoc:1");

    first.msg("tab:0");
    first.msg("deldoc:0");
    first.msg("confirmdel");
    first.msg("save");
    rename_document(&mut second, "Plate_2");
    second.msg("save");

    second.msg("tab:1");
    assert_ne!(second.tab_data(), bracket, "the tab closed");
    assert_eq!(
        second.file_banner(),
        Some("Bracket was deleted in another window.")
    );
}
