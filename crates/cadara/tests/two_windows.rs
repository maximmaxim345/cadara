//! Two windows of the app saving one project both keep their edits and their open drafts.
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
fn an_autosave_that_finds_another_windows_log_writes_both_edits_with_no_further_event() {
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
    first.pass_time();
    rename_document(&mut second, "Bracket_second");
    second.pass_time();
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

/// Two windows with the project `New project` open, each showing the part `parts` names for it.
fn two_windows(parts: [&str; 2]) -> [ShellHarness; 2] {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("newdoc");
    first.msg("save");
    first.quit();
    first.restart();
    let second = first.another_window();
    let mut windows = [first, second];
    for (window, part) in windows.iter_mut().zip(parts) {
        open_part(window, part);
    }
    windows
}

fn open_part(window: &mut ShellHarness, part: &str) {
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg(&format!("opendoc:{part}"));
}

fn start_sketch(window: &mut ShellHarness, plane: &str) {
    window.driver_msg("add:sketch");
    window.driver_msg(&format!("plane:{plane}"));
    window.msg("save");
}

/// The drafts in the recovery file of the project of `window`.
fn kept(window: &ShellHarness) -> usize {
    let project = window.projects_dir().join("New project");
    storage::recovery::read(&project, &modules::registry())
        .expect("the kept drafts read")
        .len()
}

/// The sketches in the part `window` shows.
fn sketches(window: &ShellHarness) -> usize {
    let view = window.project_view().expect("a project is open");
    let part = window.tab_data().expect("a part is on screen");
    view.open_data_by_id::<modeling_module::ModelingModule>(part)
        .expect("a part")
        .persistent
        .steps()
        .len()
}

#[test]
fn sketches_open_in_two_windows_both_reopen_after_the_windows_went() {
    let [mut first, mut second] = two_windows(["0", "1"]);
    start_sketch(&mut first, "xy");
    start_sketch(&mut second, "xz");
    assert_eq!(kept(&first), 2);
    // One quits and one crashes, which writes nothing more.
    first.quit();
    second.restart();

    let mut again = first.another_window();
    for part in ["0", "1"] {
        open_part(&mut again, part);
        again.driver_msg("finish");
        assert_eq!(sketches(&again), 1, "the sketch of part {part} was open");
        again.msg("tab:0");
    }
    again.msg("save");
    assert_eq!(kept(&again), 0);
}

#[test]
fn finishing_a_sketch_keeps_the_one_open_in_another_window() {
    let [mut first, mut second] = two_windows(["0", "1"]);
    start_sketch(&mut first, "xy");
    start_sketch(&mut second, "xz");
    first.driver_msg("finish");
    first.msg("save");
    assert_eq!(kept(&first), 1);

    second.restart();
    open_part(&mut second, "1");
    second.driver_msg("finish");
    assert_eq!(sketches(&second), 1);
}

#[test]
fn sketches_two_windows_had_open_in_one_part_reopen_one_after_the_other() {
    let [mut first, mut second] = two_windows(["0", "0"]);
    start_sketch(&mut first, "xy");
    start_sketch(&mut second, "xz");
    second.quit();
    first.quit();

    let mut again = first.another_window();
    for finished in 1..=2 {
        open_part(&mut again, "0");
        again.driver_msg("finish");
        assert_eq!(sketches(&again), finished);
        again.quit();
        assert_eq!(kept(&again), 2 - finished);
        again.restart();
    }
}
