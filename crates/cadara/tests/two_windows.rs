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
fn a_kept_dialog_keeps_the_old_value_when_another_window_reuses_the_name() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.driver_msg("addparam:width=10 mm");
    first.msg("save");
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");

    first.driver_msg("add:extrude");
    first.driver_msg("value:width * 2");
    assert_eq!(drafted_expressions(&first), ["width * 2"]);
    first.quit();
    second.driver_msg("delparam:width");
    second.driver_msg("addparam:width=40 mm");
    second.msg("save");

    first.restart();
    first.resize(1280.0, 800.0);
    first.msg("openproject:0");
    first.msg("opendoc:0");
    let view = first.project_view().unwrap();
    let part = view
        .open_data_by_id::<modeling_module::ModelingModule>(first.tab_data().unwrap())
        .unwrap();
    assert_eq!(part.persistent.parameters()[0].expression.text, "40 mm");
    let step = &part.session_data.draft.as_ref().unwrap().item;
    assert!(step.expressions.is_empty());
    assert_eq!(
        modeling_module::number::Number::Depth.get(&step.operation),
        Some(20.0)
    );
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
    window.settle();
    save_a_log_no_one_can_join(&folder);
    window.msg("save");
    window.quit();

    let copy = copy_in(&root);
    let mut again = stored(&copy, &reg);
    assert!(again.log().iter().any(|e| e.key() == second.key()));
    storage::beside::read(&root, &copy, &mut again, &reg);
    assert_eq!(again.access(), project::Access::View);
    let waiting: Vec<_> = again.waiting().map(project::LogEntry::key).collect();
    assert_eq!(waiting, [fourth.key()], "it waits for {:?}", third.key());
}

/// Two windows showing one Part, whose project has the branches Main and Tall and opens on Tall.
fn two_on_tall() -> (ShellHarness, ShellHarness) {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("branch:new:Tall");
    first.catch_up();
    first.msg("save");

    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    assert_eq!(second.open_branch(), "Tall");
    (first, second)
}

fn edit_and_save(shell: &mut ShellHarness, name: &str) {
    rename_document(shell, name);
    shell.msg("save");
}

/// Gives the window something to save that is no edit of its branch, and leaves its tab.
fn turn_camera(shell: &mut ShellHarness) {
    let mut view = shell.saved_view().expect("the tab drew a frame");
    view.yaw += 0.4;
    shell.show_camera(&view);
    shell.msg("home");
}

/// Lets the window save while it can't write its folder, until it took in what another stored
/// there. Returns the banner it shows then.
#[cfg(unix)]
fn save_without_writing(shell: &mut ShellHarness) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;

    let folder = shell.project_folder().to_path_buf();
    let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode));
    mode(0o555).unwrap();
    turn_camera(shell);
    let start = std::time::Instant::now();
    while shell.file_banner().is_none() && start.elapsed().as_secs() < 10 {
        std::thread::sleep(storage::files::Autosave::QUIET);
        shell.catch_up();
    }
    let told = shell.file_banner().map(str::to_owned);
    mode(0o755).unwrap();
    told
}

/// Deletes Tall in the window `shell` and saves.
fn delete_tall(shell: &mut ShellHarness) {
    if shell.open_branch() == "Tall" {
        shell.msg("branch:switch:Main");
        shell.catch_up();
    }
    shell.msg("branch:delete:Tall");
    shell.msg("save");
    assert_eq!(shell.branches(), ["Main"]);
}

/// Checks that Tall is back in both windows with the draft `second` made on it, also after a
/// restart.
fn assert_tall_keeps_its_draft(first: &mut ShellHarness, second: &mut ShellHarness) {
    assert_eq!(second.branches(), ["Main", "Tall"]);
    second.msg("save");
    let kept = storage::recovery::read(second.project_folder(), &modules::registry()).unwrap();
    assert_eq!(kept.len(), 1, "the recovery file holds the draft");

    edit_and_save(first, "Plate");
    assert_eq!(first.branches(), ["Main", "Tall"], "the branch comes back");

    second.restart();
    second.msg("openproject:0");
    second.msg("opendoc:0");
    second.msg("branch:switch:Tall");
    second.catch_up();
    assert_eq!(second.open_branch(), "Tall");
    assert!(second.has_draft(), "Tall opens with its draft");
}

#[test]
fn a_deleted_branch_stays_for_the_window_that_keeps_a_draft_on_it() {
    let (mut first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    second.msg("branch:switch:Main");
    second.catch_up();
    second.msg("save");
    edit_and_save(&mut first, "Bracket");
    delete_tall(&mut first);

    turn_camera(&mut second);
    second.msg("save");
    let told = second
        .file_banner()
        .map(str::to_owned)
        .expect("the window says so");
    second.msg("tab:1");
    assert_eq!(second.open_branch(), "Main");
    let stays = "Tall was deleted there, and stays since this window keeps a draft on it.";
    assert!(told.contains(stays), "{told}");
    assert_tall_keeps_its_draft(&mut first, &mut second);
}

#[test]
fn a_switch_takes_in_the_deletion_of_the_branch_it_leaves_before_its_draft_closes() {
    let (mut first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    delete_tall(&mut first);

    turn_camera(&mut second);
    second.msg("tab:1");
    second.msg("branch:switch:Main");
    second.catch_up();
    assert_eq!(second.open_branch(), "Main");
    assert!(!second.has_draft());
    let told = second.file_banner().expect("the window says so");
    let stays = "Tall was deleted there, and stays since this window has an open draft on it.";
    assert!(told.contains(stays), "{told}");
    assert_tall_keeps_its_draft(&mut first, &mut second);
}

#[test]
fn a_switch_to_a_branch_another_window_deleted_stays_and_says_so() {
    let (mut first, mut second) = two_on_tall();
    second.msg("branch:switch:Main");
    second.catch_up();
    second.msg("save");
    edit_and_save(&mut first, "Bracket");
    delete_tall(&mut first);

    edit_and_save(&mut second, "Plate");
    second.msg("branch:switch:Tall");
    assert_eq!(second.branches(), ["Main"]);
    assert_eq!(second.open_branch(), "Main");
    assert!(second.file_error().is_some());
}

#[cfg(unix)]
#[test]
fn a_window_that_can_not_save_says_it_still_shows_the_deleted_branch() {
    let (mut first, mut second) = two_on_tall();
    delete_tall(&mut first);
    let told = save_without_writing(&mut second).expect("the window says so");
    assert!(told.contains("This window still shows it"), "{told}");
    second.msg("tab:1");
    assert_eq!(second.branches(), ["Main"]);

    second.msg("branch:switch:Main");
    second.catch_up();
    assert_eq!(second.open_branch(), "Main");
}

#[test]
fn a_window_stays_on_its_branch_when_another_switches() {
    let (mut first, mut second) = two_on_tall();
    first.msg("branch:switch:Main");
    first.catch_up();
    edit_and_save(&mut first, "On_Main");

    edit_and_save(&mut second, "On_Tall");
    assert_eq!(second.open_branch(), "Tall");
    assert!(second.shows_text("On Tall"));
    assert!(!second.shows_text("On Main"));

    second.msg("branch:switch:Main");
    second.catch_up();
    assert!(second.shows_text("On Main"), "both edits joined");
}

#[test]
fn a_window_shows_the_name_another_gave_its_branch() {
    let (mut first, mut second) = two_on_tall();
    first.msg("branch:rename:Tall=High");
    first.msg("save");

    edit_and_save(&mut second, "Bracket");
    assert_eq!(second.branches(), ["Main", "High"]);
    assert_eq!(second.open_branch(), "High");
}

#[test]
fn a_window_leaves_a_branch_another_deleted() {
    let (mut first, mut second) = two_on_tall();
    first.msg("branch:switch:Main");
    first.catch_up();
    first.msg("branch:delete:Tall");
    first.msg("save");

    turn_camera(&mut second);
    second.msg("save");
    let told = second
        .file_banner()
        .map(str::to_owned)
        .expect("the window says so");
    second.msg("tab:1");
    assert_eq!(second.branches(), ["Main"]);
    assert_eq!(second.open_branch(), "Main");
    assert!(
        told.contains("Tall was deleted there, so the project shows Main now."),
        "{told}"
    );
}

#[test]
fn a_deleted_branch_stays_for_the_window_with_an_edit_or_an_open_draft_on_it() {
    let (mut first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    first.msg("branch:switch:Main");
    first.catch_up();
    first.msg("branch:delete:Tall");
    first.msg("save");
    assert_eq!(first.branches(), ["Main"]);
    assert!(!first.shows_text("Main"), "one branch needs no name");

    edit_and_save(&mut second, "Bracket");
    assert_eq!(second.branches(), ["Main", "Tall"]);
    assert_eq!(second.open_branch(), "Tall");
    assert!(second.has_draft());

    edit_and_save(&mut first, "Plate");
    assert_eq!(first.branches(), ["Main", "Tall"], "the branch comes back");
    assert!(first.shows_text("Main"), "the title box names it again");
    assert_eq!(first.open_branch(), "Main");
}

/// Lets the window `shell` go in one of the ways a user has.
type LetGo = fn(&mut ShellHarness);

const LEAVE_THE_PROJECT: LetGo = |shell| {
    shell.msg("closetab:1");
    shell.msg("nav:0");
};

const CLOSE_THE_WINDOW: LetGo = |shell| {
    shell.close_window();
};

/// The branches of the drafts in the recovery file of the project `shell` shows.
fn drafts_on_disk(folder: &std::path::Path) -> Vec<project::BranchId> {
    let kept = storage::recovery::read(folder, &modules::registry()).expect("the drafts read");
    kept.into_iter().map(|draft| draft.branch).collect()
}

#[test]
fn a_window_letting_a_project_go_with_nothing_but_a_draft_keeps_its_branch() {
    for (open, let_go) in [
        (true, LEAVE_THE_PROJECT),
        (true, CLOSE_THE_WINDOW),
        (false, LEAVE_THE_PROJECT),
        (false, CLOSE_THE_WINDOW),
    ] {
        let (mut first, mut second) = two_on_tall();
        let folder = second.project_folder().to_path_buf();
        second.workspace_msg("add:sketch");
        if !open {
            second.msg("branch:switch:Main");
            second.catch_up();
        }
        second.msg("save");
        edit_and_save(&mut first, "Bracket");
        // Taken in now, so letting go has nothing to write for it.
        edit_and_save(&mut second, "Plate");
        first.msg("branch:switch:Main");
        first.catch_up();
        edit_and_save(&mut first, "Bracket_again");
        delete_tall(&mut first);

        let_go(&mut second);
        assert_eq!(drafts_on_disk(&folder).len(), 1);
        second.restart();
        second.msg("openproject:0");
        second.msg("opendoc:0");
        assert_eq!(second.file_error(), None, "no draft is dropped");
        assert_eq!(second.branches(), ["Main", "Tall"]);
        second.msg("branch:switch:Tall");
        second.catch_up();
        assert_eq!(second.open_branch(), "Tall");
        assert!(second.has_draft(), "Tall opens with its draft");
    }
}

#[test]
fn a_window_that_only_read_a_draft_leaves_it_in_the_recovery_file() {
    let (mut first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    second.msg("save");
    let folder = second.project_folder().to_path_buf();
    let on_tall = drafts_on_disk(&folder);
    assert_eq!(on_tall.len(), 1);

    first.restart();
    first.resize(1280.0, 800.0);
    first.msg("openproject:0");
    first.msg("opendoc:0");
    assert!(first.has_draft(), "it reads the other window's draft");
    delete_tall(&mut first);
    assert_eq!(drafts_on_disk(&folder), on_tall);

    // As after a crash of the window with the draft, which writes nothing more.
    first.restart();
    first.msg("openproject:0");
    let told = first
        .file_error()
        .expect("the draft is reported")
        .to_owned();
    assert!(told.contains("its branch was deleted"), "{told}");
    first.msg("opendoc:0");
    edit_and_save(&mut first, "Plate");
    assert_eq!(drafts_on_disk(&folder), [], "it is reported once");
}

#[test]
fn deleting_a_branch_takes_the_draft_this_window_made_out_of_the_recovery_file() {
    let (mut first, _second) = two_on_tall();
    first.workspace_msg("add:sketch");
    first.msg("save");
    let folder = first.project_folder().to_path_buf();
    assert_eq!(drafts_on_disk(&folder).len(), 1);
    delete_tall(&mut first);
    assert_eq!(drafts_on_disk(&folder), []);
}

#[test]
fn a_draft_read_from_the_recovery_file_leaves_it_when_this_window_ends_it() {
    let (_first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    second.msg("save");
    let folder = second.project_folder().to_path_buf();
    second.restart();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    assert!(second.has_draft());
    second.workspace_msg("cancel");
    assert!(!second.has_draft());
    second.msg("save");
    assert_eq!(drafts_on_disk(&folder), []);
}

#[test]
fn a_branch_started_from_one_another_window_deleted_holds_what_that_one_held() {
    let (mut first, mut second) = two_on_tall();
    edit_and_save(&mut first, "On_Tall");
    edit_and_save(&mut second, "On_Tall_too");
    first.msg("save");
    turn_camera(&mut first);
    first.msg("save");
    first.msg("tab:1");
    delete_tall(&mut first);

    turn_camera(&mut second);
    second.msg("tab:1");
    second.msg("branch:new:Wide");
    second.catch_up();
    assert_eq!(second.branches(), ["Main", "Wide"]);
    assert_eq!(second.open_branch(), "Wide");
    assert!(second.shows_text("On Tall too"), "Wide starts from Tall");
    let told = second.file_banner().expect("the window says so");
    let shows = "Tall was deleted there, so the project shows Wide now.";
    assert!(told.contains(shows), "{told}");

    second.msg("save");
    edit_and_save(&mut first, "Plate");
    assert_eq!(first.branches(), ["Main", "Wide"]);
}

#[test]
fn a_name_another_window_took_leaves_the_deleted_branch_for_its_parent() {
    let (mut first, mut second) = two_on_tall();
    first.msg("branch:switch:Main");
    first.catch_up();
    first.msg("branch:new:Wide");
    first.catch_up();
    first.msg("branch:delete:Tall");
    first.msg("save");

    turn_camera(&mut second);
    second.msg("tab:1");
    second.msg("branch:new:Wide");
    second.catch_up();
    assert_eq!(second.branches(), ["Main", "Wide"]);
    assert_eq!(second.open_branch(), "Main");
    assert!(second.file_error().is_some(), "the name is taken");
}

#[cfg(unix)]
#[test]
fn a_draft_made_on_a_deleted_branch_brings_it_back_when_the_window_leaves_it() {
    let (mut first, mut second) = two_on_tall();
    delete_tall(&mut first);
    save_without_writing(&mut second).expect("the window says so");
    second.msg("tab:1");
    assert_eq!(second.branches(), ["Main"], "saving failed, so Tall stays");

    second.workspace_msg("add:sketch");
    second.msg("branch:switch:Main");
    second.catch_up();
    assert_eq!(second.open_branch(), "Main");
    let told = second.file_banner().expect("the window says so");
    let stays =
        "Tall was deleted in another window, and stays since this window has an open draft on it.";
    assert!(told.contains(stays), "{told}");
    assert_tall_keeps_its_draft(&mut first, &mut second);
}

#[test]
fn a_deleted_branch_comes_back_with_the_way_to_delete_it_until_its_draft_ends() {
    let (mut first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    second.msg("branch:switch:Main");
    second.catch_up();
    second.msg("save");
    edit_and_save(&mut first, "Bracket");
    let back = "Tall is back, since another window has a draft on it. Delete it there.";
    for (theirs, ours) in [("Plate", "Leg"), ("Plate_2", "Leg_2")] {
        delete_tall(&mut first);
        edit_and_save(&mut second, theirs);
        assert_eq!(second.branches(), ["Main", "Tall"]);
        edit_and_save(&mut first, ours);
        assert_eq!(first.branches(), ["Main", "Tall"]);
        let told = first.file_banner().expect("the window says so");
        assert!(told.contains(back), "{told}");
        first.dismiss_file_banner();
        edit_and_save(&mut second, &format!("{theirs}_again"));
    }

    second.msg("branch:delete:Tall");
    second.msg("save");
    edit_and_save(&mut first, "Last");
    assert_eq!(first.branches(), ["Main"], "deleted where the draft was");
}

#[test]
fn a_branch_back_for_an_edit_names_no_draft() {
    let (mut first, mut second) = two_on_tall();
    delete_tall(&mut first);
    edit_and_save(&mut second, "Bracket");
    edit_and_save(&mut first, "Plate");
    let told = first.file_banner().expect("the window says so");
    let back = "Tall is back, since another window changed it.";
    assert!(told.contains(back), "{told}");
}

#[test]
fn a_branch_back_while_another_has_its_name_gets_the_next_number() {
    let (mut first, mut second) = two_on_tall();
    second.workspace_msg("add:sketch");
    delete_tall(&mut first);
    first.msg("branch:new:Tall");
    first.catch_up();
    first.msg("save");

    turn_camera(&mut second);
    second.msg("save");
    let told = second
        .file_banner()
        .map(str::to_owned)
        .expect("the window says so");
    second.msg("tab:1");
    assert_eq!(second.open_branch(), "Tall 2");
    let stays =
        "Tall was deleted there, and stays as Tall 2 since this window has an open draft on it.";
    assert!(told.contains(stays), "{told}");
    edit_and_save(&mut first, "Plate");
    assert_eq!(first.branches(), ["Main", "Tall 2", "Tall"]);
    assert_eq!(first.open_branch(), "Tall");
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

#[test]
fn export_refuses_a_newer_log_with_another_windows_attachment() {
    let mut writer = ShellHarness::new();
    writer.msg("newproject:Personal");
    writer.msg("newdoc");
    writer.msg("save");
    let mut reader = writer.another_window();
    reader.msg("openproject:0");
    writer.change_project(|_, changes| {
        changes.add_attachment(b"STEP file".to_vec());
    });
    writer.msg("save");

    let target = writer.projects_dir().join("backup.cadara");
    let export = format!("exportproject:0:{}", target.display());
    reader.msg(&export);
    assert!(!target.exists());
    assert_eq!(
        reader.file_banner(),
        Some("The project changed elsewhere. Reopen it before exporting.")
    );

    writer.msg("tab:0");
    writer.msg(&export);
    let bytes = std::fs::read(target).unwrap();
    let archive = storage::files::unarchive_project(&bytes).unwrap();
    assert_eq!(archive.attachments.len(), 1);
    assert_eq!(&archive.attachments[0].1[..], b"STEP file");
}

#[test]
fn delete_expires_when_an_identical_project_takes_the_name() {
    let mut listing = ShellHarness::new();
    let archive = include_bytes!("data/baselines/holes.cadara");
    listing.add_project("Lamp", archive);
    let mut other = listing.another_window();
    listing.msg(&format!("delproject:{}", listing.project_index("Lamp")));
    other.msg(&format!("renameproject:{}", other.project_index("Lamp")));
    other.msg("draft:Shelf");
    other.msg("submitdraft");
    other.add_project("Lamp", archive);

    listing.msg("confirmdelproject");
    for name in ["Lamp", "Shelf"] {
        assert!(storage::layout::log_path(&listing.projects_dir().join(name)).is_file());
    }
    assert!(listing
        .file_banner()
        .unwrap()
        .contains("choose Delete again"));
}

#[test]
fn delete_expires_when_a_collection_gains_a_project_or_is_replaced() {
    let mut listing = ShellHarness::new();
    listing.msg("newproject:Work");
    let mut other = listing.another_window();
    listing.msg("delcollection:Work");
    other.msg("newproject:Work");
    listing.msg("confirmdelcollection");
    let root = listing.projects_dir().to_owned();
    assert!(root.join("Work/New project (2)").is_dir());

    listing.msg("delcollection:Work");
    other.msg("renamecollection:Work");
    other.msg("draft:Archive");
    other.msg("submitdraft");
    other.msg("newproject:Work");
    other.msg("newproject:Work");
    listing.msg("confirmdelcollection");
    for collection in ["Work", "Archive"] {
        assert!(root.join(collection).join("New project (2)").is_dir());
    }
}

#[test]
fn delete_expires_when_another_window_adds_a_document() {
    let mut writer = ShellHarness::new();
    writer.msg("newproject:Personal");
    let mut listing = writer.another_window();
    listing.msg(&format!(
        "delproject:{}",
        listing.project_index("New project")
    ));
    writer.msg("newdoc");
    writer.msg("save");
    listing.msg("confirmdelproject");
    let path = writer.projects_dir().join("New project");
    assert!(stored_body(&path).contains("Untitled 1"));
    assert!(listing
        .file_banner()
        .unwrap()
        .contains("choose Delete again"));
}

/// Renames the project Lamp to Shelf in `window`, freeing its name.
fn free_lamp(window: &mut ShellHarness) {
    window.msg(&format!("renameproject:{}", window.project_index("Lamp")));
    window.msg("draft:Shelf");
    window.msg("submitdraft");
}

/// Two windows, the first with a tab of the project Lamp, the second of which gave the name to
/// another project.
fn lamp_replaced() -> [ShellHarness; 2] {
    let archive = include_bytes!("data/baselines/holes.cadara");
    let mut open = ShellHarness::new();
    open.add_project("Lamp", archive);
    open.msg(&format!("openproject:{}", open.project_index("Lamp")));
    open.msg("newdoc");
    open.msg("save");
    let mut other = open.another_window();
    free_lamp(&mut other);
    other.msg("newproject:Personal");
    other.msg("newdoc");
    other.msg("save");
    let root = open.projects_dir();
    std::fs::rename(root.join("New project"), root.join("Lamp")).unwrap();
    [open, other]
}

#[test]
fn deleting_again_never_takes_the_project_that_replaced_an_open_one() {
    let [mut open, _other] = lamp_replaced();
    let log = storage::layout::log_path(&open.projects_dir().join("Lamp"));
    for _ in 0..2 {
        open.msg(&format!("delproject:{}", open.project_index("Lamp")));
        open.msg("confirmdelproject");
        assert!(log.is_file());
        assert!(open.file_banner().unwrap().contains("choose Delete again"));
    }
    assert_eq!(open.tab_count(), 1);
}

#[test]
fn export_never_packs_the_project_that_replaced_an_open_one() {
    let [mut open, _other] = lamp_replaced();
    open.msg("home");
    let target = open.projects_dir().join("backup.cadara");
    let lamp = open.project_index("Lamp");
    open.msg(&format!("exportproject:{lamp}:{}", target.display()));
    assert!(!target.exists());
    assert!(open.file_banner().is_some());
}

#[test]
fn a_move_never_takes_the_collection_that_replaced_a_project() {
    let mut listing = ShellHarness::new();
    listing.add_project("Lamp", include_bytes!("data/baselines/holes.cadara"));
    listing.msg("newproject:Work");
    let mut other = listing.another_window();
    let lamp = listing.project_index("Lamp");
    listing.msg(&format!("projectmenu:{lamp}"));
    free_lamp(&mut other);
    other.msg("newproject:Lamp");
    listing.msg(&format!("movetocollection:{lamp}:Work"));
    let root = listing.projects_dir().to_owned();
    assert!(root.join("Lamp/New project").is_dir());
    assert!(!root.join("Work/Lamp").exists());
    assert!(listing.file_banner().unwrap().contains("move it again"));
}
