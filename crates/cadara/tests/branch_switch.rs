//! A switch of branch keeps the camera of every tab that stays open (`docs/specs/branches.md`
//! section 3), while a tab that opens fresh on a branch shows the camera saved there.
//!
//! The shell sets the projects folder process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::persistent_user_data::SavedView;
use std::sync::{Mutex, MutexGuard, PoisonError};

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell with a new Part on screen, its view drawn.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.catch_up();
    shell
}

/// The camera on screen turned by `yaw` and moved out by `distance` from where it is.
fn turned(shell: &ShellHarness, yaw: f32, distance: f32) -> SavedView {
    let now = shell.saved_view().expect("the tab on screen drew a frame");
    SavedView {
        yaw: now.yaw + yaw,
        distance: now.distance + distance,
        target: [now.target[0] + 5.0, now.target[1], now.target[2]],
        ..now
    }
}

/// Lets the tabs made by a switch draw and show what they restore.
fn settle(shell: &mut ShellHarness) {
    for _ in 0..3 {
        shell.catch_up();
    }
}

fn assert_shows(shell: &ShellHarness, view: &SavedView, what: &str) {
    let camera = shell.saved_view().expect("the tab on screen drew a frame");
    assert!(
        camera.same_as(view),
        "{what}: shows {camera:?}, not {view:?}"
    );
}

#[test]
fn a_tab_keeps_its_camera_across_a_switch_of_branch() {
    let _serial = serial();
    let mut shell = part();
    let on_main = turned(&shell, 0.4, 30.0);
    shell.show_camera(&on_main);

    shell.msg("branch:new:Tall");
    settle(&mut shell);
    assert_shows(&shell, &on_main, "the new branch");

    let on_tall = turned(&shell, -0.9, 60.0);
    shell.show_camera(&on_tall);
    shell.msg("branch:switch:Main");
    settle(&mut shell);
    assert_shows(&shell, &on_tall, "Main, whose saved camera is older");

    shell.msg("branch:switch:Tall");
    settle(&mut shell);
    assert_shows(&shell, &on_tall, "Tall again");
}

#[test]
fn a_tab_that_opens_again_on_its_branch_shows_the_camera_saved_there() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    shell.msg("newdoc");
    settle(&mut shell);
    let on_tall = turned(&shell, 1.1, 45.0);
    shell.show_camera(&on_tall);

    shell.msg("branch:switch:Main");
    settle(&mut shell);
    let on_main = turned(&shell, -0.3, 10.0);
    shell.show_camera(&on_main);

    shell.msg("branch:switch:Tall");
    settle(&mut shell);
    shell.msg("tab:2");
    settle(&mut shell);
    assert_shows(
        &shell,
        &on_tall,
        "the document made on Tall, which closed on Main",
    );
}

/// For each draft in the recovery file of the project on screen, whether it is on Main.
fn kept_on_main(shell: &ShellHarness) -> Vec<bool> {
    let drafts = storage::recovery::read(shell.project_folder(), &modules::registry()).unwrap();
    let mut on_main: Vec<bool> = drafts
        .iter()
        .map(|kept| kept.branch == project::BranchId::main())
        .collect();
    on_main.sort_unstable();
    on_main
}

#[test]
fn moving_a_project_keeps_the_drafts_and_closed_tabs_of_its_other_branches() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("add:sketch");
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    shell.msg("newdoc");
    settle(&mut shell);
    shell.msg("branch:switch:Main");
    settle(&mut shell);
    assert_eq!(shell.tabs(), 1, "the document made on Tall closed on Main");

    std::fs::create_dir_all(storage::layout::projects_root().join("Work")).unwrap();
    shell.move_project("Work");
    shell.msg("branch:switch:Tall");
    settle(&mut shell);
    assert_eq!(shell.tabs(), 2, "the tab closed by the switch comes back");
    shell.msg("tab:1");
    shell.workspace_msg("add:sketch");
    shell.msg("save");
    assert!(shell.project_folder().parent().unwrap().ends_with("Work"));
    assert_eq!(kept_on_main(&shell), [false, true]);
}

#[test]
fn a_switch_that_cannot_write_the_drafts_stays_on_its_branch() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("branch:new:Tall");
    shell.msg("branch:switch:Main");
    settle(&mut shell);
    shell.msg("save");
    let blocked = storage::layout::recovery_path(shell.project_folder());
    std::fs::create_dir(&blocked).unwrap();
    shell.workspace_msg("add:sketch");

    for refused in ["branch:switch:Tall", "branch:new:Wide"] {
        shell.msg(refused);
        settle(&mut shell);
        assert_eq!(shell.open_branch(), "Main", "{refused}");
        assert_eq!(shell.branches(), ["Main", "Tall"], "{refused}");
        assert!(shell.has_draft(), "{refused} leaves the dialog open");
        let error = shell.file_error().expect("the shell says why");
        assert!(error.starts_with("The project stays on"), "{error}");
    }

    std::fs::remove_dir(&blocked).unwrap();
    shell.msg("branch:switch:Tall");
    settle(&mut shell);
    assert_eq!(shell.open_branch(), "Tall");
    assert_eq!(shell.file_error(), None, "the write that worked ends it");
    assert!(!shell.has_draft());
    assert_eq!(kept_on_main(&shell), [true]);
    shell.msg("branch:switch:Main");
    settle(&mut shell);
    assert!(shell.has_draft());
}

#[test]
fn a_switch_ends_editing_in_place_and_keeps_the_draft_with_the_part() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.catch_up();
    let assembly = shell.tab_data();
    let camera = shell.saved_view().expect("the tab on screen drew a frame");
    shell.workspace_msg("partinplace:1");
    shell.catch_up();
    shell.driver_msg("view:top");
    shell.driver_msg("add:extrude");
    shell.catch_up();
    let part = shell.in_place().map(|_| shell.tab_data());
    assert!(part.is_some() && part != Some(assembly));

    shell.msg("branch:new:Tall");
    settle(&mut shell);
    assert_eq!(shell.open_branch(), "Tall");
    assert_eq!((shell.in_place(), shell.tab_data()), (None, assembly));
    assert_shows(&shell, &camera, "the Assembly on Tall");
    assert!(!shell.has_draft());

    shell.msg("branch:switch:Main");
    settle(&mut shell);
    assert_eq!((shell.in_place(), shell.tab_data()), (None, assembly));
    assert!(shell.has_draft(), "the part keeps its draft on Main");
}

#[test]
fn a_switch_leaves_history_with_the_camera_from_before_it() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("newdoc");
    settle(&mut shell);
    let behind = turned(&shell, 1.3, 25.0);
    shell.show_camera(&behind);
    shell.msg("history");
    settle(&mut shell);
    shell.msg("tab:1");
    settle(&mut shell);
    let before = turned(&shell, 0.4, 30.0);
    shell.show_camera(&before);
    shell.msg("history");
    settle(&mut shell);
    let in_history = turned(&shell, -0.9, 60.0);
    shell.show_camera(&in_history);

    shell.msg("branch:new:Tall");
    settle(&mut shell);
    assert!(shell.history_dump().is_empty(), "the tab left History");
    assert_shows(&shell, &before, "the tab on screen");
    shell.msg("tab:2");
    settle(&mut shell);
    assert!(shell.history_dump().is_empty(), "the other tab left it too");
    assert_shows(&shell, &behind, "the other tab");
}

#[test]
fn a_switch_from_history_saves_the_camera_from_before_it_on_the_branch_left() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    shell.msg("newdoc");
    settle(&mut shell);
    let on_tall = turned(&shell, 1.1, 45.0);
    shell.show_camera(&on_tall);
    shell.msg("history");
    settle(&mut shell);
    let in_history = turned(&shell, -0.9, 60.0);
    shell.show_camera(&in_history);

    shell.msg("branch:switch:Main");
    settle(&mut shell);
    shell.msg("branch:switch:Tall");
    settle(&mut shell);
    shell.msg("tab:2");
    settle(&mut shell);
    assert_shows(&shell, &on_tall, "the document made on Tall");
}

#[test]
fn a_renamed_branch_keeps_its_tabs_and_drafts() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    shell.workspace_msg("add:sketch");
    shell.msg("branch:switch:Main");
    settle(&mut shell);

    shell.msg("branch:rename:Tall=High");
    assert_eq!(shell.branches(), ["Main", "High"]);
    shell.msg("branch:rename:High=main");
    assert_eq!(
        shell.file_error(),
        Some("Enter a name no other branch of this project has.")
    );
    assert_eq!(shell.branches(), ["Main", "High"]);
    shell.dismiss_file_banner();

    shell.msg("branch:switch:High");
    settle(&mut shell);
    assert!(shell.has_draft(), "the draft stays with the branch");
}

#[test]
fn deleting_a_branch_drops_its_drafts_and_frees_its_name() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("add:sketch");
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    shell.workspace_msg("add:sketch");
    shell.msg("branch:delete:Tall");
    assert!(
        shell.file_error().is_some(),
        "the open branch stays, with a reason"
    );
    assert_eq!(shell.branches(), ["Main", "Tall"]);
    shell.dismiss_file_banner();

    shell.msg("branch:switch:Main");
    settle(&mut shell);
    assert_eq!(kept_on_main(&shell), [false, true]);
    shell.msg("branch:delete:Tall");
    shell.msg("save");
    assert_eq!(shell.branches(), ["Main"]);
    assert_eq!(kept_on_main(&shell), [true]);
    assert!(shell.has_draft(), "the draft on Main stays open");

    shell.msg("branch:new:Tall");
    settle(&mut shell);
    assert_eq!(shell.branches(), ["Main", "Tall"]);
    assert!(!shell.has_draft(), "the new branch starts without a draft");
}

#[test]
fn an_inline_part_of_a_closed_project_shows_the_thumbnail_of_its_branch() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newassembly");
    settle(&mut shell);
    shell.workspace_msg("newpart");
    settle(&mut shell);
    let view = shell.project_view().expect("the project is open");
    let mut inline = Vec::new();
    for document in view.documents() {
        let own = document.data().iter().copied();
        inline.extend(own.filter(|data| *data != document.primary()));
    }
    assert_eq!(inline.len(), 1);
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    shell.msg("save");
    let folder = shell.project_folder().to_path_buf();
    let tall = shell.thumbnail_branch(&folder);
    assert_ne!(tall, project::BranchId::main());

    shell.restart();
    shell.msg("home");
    assert_eq!(shell.thumbnail_branch(&folder), tall);
}

#[test]
fn deleting_a_branch_removes_its_thumbnails() {
    let _serial = serial();
    let mut shell = part();
    let data = shell.tab_data().expect("a tab is open");
    shell.msg("branch:new:Tall");
    settle(&mut shell);
    let folder = shell.project_folder().to_path_buf();
    let tall = shell.thumbnail_branch(&folder);
    let root = shell.projects_dir().to_path_buf();
    let of = |branch| storage::layout::thumbnail_path(&root, &folder, data, branch);
    std::fs::create_dir_all(storage::layout::project_thumbnails_dir(&root, &folder)).unwrap();
    for branch in [tall, project::BranchId::main()] {
        std::fs::write(of(branch), b"a picture").unwrap();
    }
    shell.msg("branch:switch:Main");
    settle(&mut shell);
    shell.msg("branch:delete:Tall");
    assert!(!of(tall).exists());
    assert!(of(project::BranchId::main()).exists());
}
