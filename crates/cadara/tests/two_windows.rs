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

/// The expressions of the step dialog open in the shell's tab.
fn drafted_expressions(shell: &ShellHarness) -> Vec<String> {
    let data = shell.tab_data().expect("a document tab is shown");
    let view = shell.project_view().expect("a project is open");
    let part = view
        .open_data_by_id::<modeling_module::ModelingModule>(data)
        .expect("the tab shows a Part");
    let draft = part.session_data.draft.as_ref().expect("a dialog is open");
    draft
        .item
        .expressions
        .iter()
        .map(|(_, expression)| expression.text.clone())
        .collect()
}

#[test]
fn a_kept_dialog_reads_a_parameter_renamed_in_another_window_by_its_new_name() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.driver_msg("addparam:depth=12");
    first.msg("save");

    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");

    first.driver_msg("add:extrude");
    first.driver_msg("value:depth");
    assert_eq!(drafted_expressions(&first), ["depth"]);
    first.quit();

    second.driver_msg("editparam:depth");
    second.driver_msg("paramname:height");
    second.driver_msg("paramcommit");
    second.msg("save");

    first.restart();
    first.resize(1280.0, 800.0);
    first.msg("openproject:0");
    first.msg("opendoc:0");
    assert_eq!(drafted_expressions(&first), ["height"]);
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
fn a_log_with_an_entry_whose_history_is_missing_stays_and_the_edits_go_to_a_copy() {
    let mut window = ShellHarness::new();
    window.resize(1280.0, 800.0);
    window.msg("newproject:Personal");
    window.msg("newdoc");
    window.msg("save");
    let root = window.projects_dir().to_path_buf();
    let log = storage::layout::log_path(&root.join("New project"));

    let mut body: serde_json::Value =
        serde_json::from_str(&stored_body(&root.join("New project"))).expect("JSON");
    let entries = body["log"].as_array_mut().expect("a log");
    let mut stranger = entries.last().expect("an entry").clone();
    let clock = stranger["lamport"].as_u64().expect("a clock");
    stranger["lamport"] = (clock + 2).into();
    stranger["seen"] = serde_json::json!([[clock + 1, "5e550000-0000-4000-8000-000000000001"]]);
    entries.push(stranger);
    let other = project::format::encode(&serde_json::to_vec(&body).expect("JSON"));
    std::fs::write(&log, &other).expect("the project folder is writable");

    rename_document(&mut window, "Bracket_here");
    window.msg("save");
    assert!(
        std::fs::read(&log).expect("saved") == other,
        "the log holding what the window can not take in stays"
    );
    assert!(window
        .file_banner()
        .is_some_and(|banner| banner.contains("can't join")));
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
    assert!(stored_body(&copies[0]).contains("Bracket here"));
}

/// The one copy beside the project `New project` in `root`.
fn copy_in(root: &std::path::Path) -> std::path::PathBuf {
    let copies: Vec<std::path::PathBuf> = std::fs::read_dir(root)
        .expect("the projects folder lists")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("New project ("))
        })
        .collect();
    assert_eq!(copies.len(), 1, "one copy beside it: {copies:?}");
    copies.into_iter().next().expect("counted above")
}

fn stored(folder: &std::path::Path, reg: &project::ModuleRegistry) -> project::Project {
    let log = std::fs::read(storage::layout::log_path(folder)).expect("the project is saved");
    storage::files::deserialize_project(&log, reg).expect("a project log")
}

/// Saves a log no window can join over that of the project in `folder`.
fn save_a_log_no_one_can_join(folder: &std::path::Path) {
    let mut body: serde_json::Value = serde_json::from_str(&stored_body(folder)).expect("JSON");
    body["uuid"] = serde_json::json!("5e550000-0000-4000-8000-000000000002");
    let other = project::format::encode(&serde_json::to_vec(&body).expect("JSON"));
    std::fs::write(storage::layout::log_path(folder), other).expect("the folder is writable");
}

#[test]
fn a_copy_kept_of_a_log_that_can_not_be_joined_has_the_drafts_of_every_branch() {
    let mut window = ShellHarness::new();
    window.resize(1280.0, 800.0);
    window.msg("newproject:Personal");
    window.msg("newdoc");
    window.driver_msg("add:extrude");
    window.msg("save");
    window.quit();
    let root = window.projects_dir().to_path_buf();
    let folder = root.join("New project");
    let reg = modules::registry();
    let tall = project::BranchId::new();
    let mut project = stored(&folder, &reg);
    project.create_branch(tall, "Tall", &reg).expect("a branch");
    storage::files::write_project(&storage::layout::log_path(&folder), &project, &reg)
        .expect("the folder is writable");
    let mut kept = storage::recovery::read(&folder, &reg).expect("the drafts read");
    assert_eq!(kept.len(), 1);
    kept.push(storage::recovery::KeptDraft {
        branch: tall,
        ..kept[0].clone()
    });
    let open: Vec<_> = kept.iter().map(Into::into).collect();
    storage::recovery::write(&folder, &open, &reg).expect("the folder is writable");

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg("opendoc:0");
    assert_eq!(window.file_banner(), None, "both drafts reopen");
    save_a_log_no_one_can_join(&folder);
    rename_document(&mut window, "Bracket_here");
    window.msg("save");
    window.quit();
    let copied = storage::recovery::read(&copy_in(&root), &reg).expect("the drafts read");
    let branches = |kept: &[storage::recovery::KeptDraft]| {
        let mut branches: Vec<_> = kept.iter().map(|k| (k.branch, k.data)).collect();
        branches.sort_unstable();
        branches
    };
    assert_eq!(branches(&copied), branches(&kept));
}

fn rename_in(project: &mut project::Project, reg: &project::ModuleRegistry, name: &str) {
    let view = project.create_view(reg).expect("the project replays");
    let mut cb = project::ChangeBuilder::from(&view);
    let document = view.documents().next().expect("a document");
    document.rename(&mut cb, name);
    project.apply_changes(cb, reg).expect("the rename applies");
}

/// A viewer's window writes the log only when entries that waited join it.
#[test]
fn a_viewers_copy_of_a_log_it_can_not_join_is_still_a_viewers_and_still_waits() {
    let mut window = ShellHarness::new();
    window.resize(1280.0, 800.0);
    window.msg("newproject:Personal");
    window.msg("newdoc");
    window.msg("save");
    window.quit();
    let root = window.projects_dir().to_path_buf();
    let folder = root.join("New project");
    let reg = modules::registry();
    let mut viewer = stored(&folder, &reg);
    let mut host = viewer.fork_replica(project::UserId::new());
    for name in ["First", "Second", "Third", "Fourth"] {
        rename_in(&mut host, &reg, name);
    }
    let sent = host.missing_in(&viewer);
    let [.., second, third, fourth] = &sent[..] else {
        panic!("the host wrote entries");
    };
    let mut log = viewer.fork_replica(viewer.user());
    log.receive(&sent[..sent.len() - 3], &reg);
    storage::files::write_project(&storage::layout::log_path(&folder), &log, &reg)
        .expect("the folder is writable");
    // `second` joins on open, `fourth` goes on waiting for `third`.
    viewer.receive(&[second.clone(), fourth.clone()], &reg);
    viewer.set_access(project::Access::View);
    storage::beside::write(&folder, &viewer, &reg).expect("the folder is writable");

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    save_a_log_no_one_can_join(&folder);
    window.msg("save");
    window.quit();

    let copy = copy_in(&root);
    let mut again = stored(&copy, &reg);
    assert!(again.log().iter().any(|e| e.key() == second.key()));
    storage::beside::read(&copy, &mut again, &reg);
    assert_eq!(again.access(), project::Access::View);
    let waiting: Vec<_> = again.waiting().map(project::LogEntry::key).collect();
    assert_eq!(waiting, [fourth.key()], "it waits for {:?}", third.key());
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
