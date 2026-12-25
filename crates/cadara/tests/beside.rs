//! What a project keeps beside its log comes back when the app opens it again
//! (`docs/specs/saved-format.md` section 14.16).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use project::{Access, ChangeBuilder, Project, UserId};
use std::path::{Path, PathBuf};
use storage::files::{deserialize_project, write_project};
use storage::layout::{log_path, viewer_path, waiting_path};

/// A window on a project with one document, saved, and the folder of the project.
fn window() -> (ShellHarness, PathBuf) {
    let mut window = ShellHarness::new();
    window.resize(1280.0, 800.0);
    window.msg("newproject:Personal");
    window.msg("newdoc");
    window.msg("save");
    window.quit();
    let folder = window.projects_dir().join("New project");
    (window, folder)
}

fn stored(folder: &Path, reg: &project::ModuleRegistry) -> Project {
    deserialize_project(&std::fs::read(log_path(folder)).unwrap(), reg).unwrap()
}

fn rename(project: &mut Project, reg: &project::ModuleRegistry, name: &str) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.documents().next().unwrap().rename(&mut cb, name);
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn a_viewer_who_reopens_a_project_is_still_a_viewer_with_the_camera_they_left() {
    let (mut window, folder) = window();
    let reg = modules::registry();
    let mut project = stored(&folder, &reg);
    project.set_access(Access::View);
    storage::beside::write(&folder, &project, &reg).unwrap();
    let log = std::fs::read(log_path(&folder)).unwrap();

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    assert_eq!(window.file_banner(), None, "looking at it needs no word");
    window.msg("opendoc:0");
    window.driver_msg("view:top");
    window.settle();
    let camera = window.camera().unwrap();
    window.quit();

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg("opendoc:0");
    window.settle();
    let again = window.camera().unwrap();
    assert!((again.yaw - camera.yaw).abs() < 1e-4 && (again.pitch - camera.pitch).abs() < 1e-4);
    window.driver_msg("addparam:width=10");
    assert_eq!(
        window.notice().as_deref(),
        Some("You have view only access to this project.")
    );
    window.quit();
    assert!(
        std::fs::read(log_path(&folder)).unwrap() == log,
        "nothing of the viewer is in the log"
    );
}

/// The parents reach the saved log without the entry that waits, so opening joins it.
#[test]
fn an_entry_that_waited_joins_the_log_when_the_project_opens_and_is_saved() {
    let (mut window, folder) = window();
    let reg = modules::registry();
    let mut host = stored(&folder, &reg);
    let mut guest = host.fork_replica(UserId::new());
    rename(&mut guest, &reg, "First");
    rename(&mut guest, &reg, "Second");
    let sent = guest.missing_in(&host);
    let (child, parents) = sent.split_last().unwrap();
    let mut log = stored(&folder, &reg);
    log.receive(parents, &reg);
    write_project(&log_path(&folder), &log, &reg).unwrap();
    host.receive(std::slice::from_ref(child), &reg);
    storage::beside::write(&folder, &host, &reg).unwrap();
    assert!(waiting_path(&folder).exists());

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg("opendoc:0");
    window.settle();
    let view = window.project_view().unwrap();
    assert_eq!(view.documents().next().unwrap().name(), "Second");
    window.msg("save");
    let saved = stored(&folder, &reg);
    assert!(saved.log().iter().any(|entry| entry.key() == child.key()));
    assert!(!waiting_path(&folder).exists(), "nothing waits");
    assert!(!viewer_path(&folder).exists());
}

/// A file of another build or a torn one must not keep a project from opening.
#[test]
fn a_project_opens_with_damaged_files_beside_its_log() {
    let (mut window, folder) = window();
    std::fs::write(waiting_path(&folder), b"nonsense").unwrap();
    std::fs::write(viewer_path(&folder), b"").unwrap();
    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg("opendoc:0");
    window.driver_msg("addparam:width=10");
    assert_eq!(window.file_banner(), None);
}

/// Leaves a step dialog open in the document of the project and quits.
fn quit_with_a_draft(window: &mut ShellHarness) {
    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg("opendoc:0");
    window.driver_msg("add:extrude");
    window.quit();
}

fn drafts(folder: &Path, reg: &project::ModuleRegistry) -> Vec<storage::recovery::KeptDraft> {
    storage::recovery::read(folder, reg).unwrap()
}

/// Reopening a draft starts a session, which is no reason to write the log.
#[test]
fn opening_a_project_with_a_kept_draft_leaves_its_log() {
    let (mut window, folder) = window();
    let reg = modules::registry();
    quit_with_a_draft(&mut window);
    assert_eq!(drafts(&folder, &reg).len(), 1);
    let log = std::fs::read(log_path(&folder)).unwrap();

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    window.msg("save");
    window.quit();
    assert!(
        std::fs::read(log_path(&folder)).unwrap() == log,
        "opening writes nothing"
    );
    assert_eq!(drafts(&folder, &reg).len(), 1, "the draft stays");
}

#[test]
fn a_draft_of_a_branch_that_is_gone_is_reported_once_and_leaves_the_file() {
    let (mut window, folder) = window();
    let reg = modules::registry();
    quit_with_a_draft(&mut window);
    let mut kept = drafts(&folder, &reg);
    let mut gone = kept[0].clone();
    gone.branch = project::BranchId::new();
    kept.push(gone);
    let open: Vec<_> = kept.iter().map(Into::into).collect();
    storage::recovery::write(&folder, &open, &reg).unwrap();

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    assert!(window
        .file_banner()
        .is_some_and(|banner| banner.contains("could not reopen")));
    window.msg("save");
    window.quit();
    assert_eq!(drafts(&folder, &reg), kept[..1], "only the draft on Main");

    window.restart();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    assert_eq!(window.file_banner(), None, "reported once");
}
