//! A project with no clock left for another entry opens, says so instead of changing, and
//! `Save a copy` makes one that takes changes (`docs/specs/saved-format.md` section 14.11).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const FULL: &str = "The history of this project is full, so it can't take another change. Save a copy of the project to go on working.";

fn body(project: &std::path::Path) -> serde_json::Value {
    let stored = std::fs::read(storage::layout::log_path(project)).expect("the project is saved");
    serde_json::from_slice(&project::format::decode(&stored).expect("a project log")).expect("JSON")
}

fn rename_document(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

/// A window on a project whose last entry has the highest clock there is, and the window that
/// made it, which owns the folder.
fn window_on_a_full_project() -> (ShellHarness, ShellHarness) {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("save");
    let folder = first.projects_dir().join("New project");
    let mut full = body(&folder);
    let last = full["log"].as_array_mut().expect("a log").last_mut();
    last.expect("an entry")["lamport"] = (1u64 << 53).into();
    let stored = project::format::encode(&serde_json::to_vec(&full).expect("JSON"));
    std::fs::write(storage::layout::log_path(&folder), stored).expect("the folder is writable");
    let mut window = first.another_window();
    window.resize(1280.0, 800.0);
    window.msg("openproject:0");
    (window, first)
}

#[test]
fn a_full_project_opens_and_says_why_it_takes_no_change() {
    let (mut window, _maker) = window_on_a_full_project();
    assert_eq!(window.file_banner(), Some(FULL), "on open");
    let folder = window.projects_dir().join("New project");
    let before = std::fs::read(storage::layout::log_path(&folder)).expect("saved");

    window.msg("newdoc");
    assert!(window.file_banner().is_some_and(|b| b.ends_with(FULL)));
    window.msg("opendoc:0");
    rename_document(&mut window, "Bracket");
    assert_eq!(
        window.file_banner(),
        Some(&*format!("Renaming failed. {FULL}"))
    );
    window.driver_msg("addparam:width=10");
    assert_eq!(window.file_banner(), Some(FULL), "a change in the Part");
    window.msg("undo");
    window.msg("save");
    let after = std::fs::read(storage::layout::log_path(&folder)).expect("saved");
    assert!(after == before, "the file stays as it is");
}

#[test]
fn a_saved_copy_of_a_full_project_takes_changes() {
    let (mut window, _maker) = window_on_a_full_project();
    let root = window.projects_dir().to_path_buf();
    let original = std::fs::read(storage::layout::log_path(&root.join("New project")));
    window.msg("opendoc:0");
    window.driver_msg("addparam:width=10");
    assert_eq!(window.file_banner(), Some(FULL));
    window.msg("nav:0");
    window.msg("copyproject:0");
    assert_eq!(window.file_banner(), None, "the copy is not full");
    window.msg("opendoc:0");
    rename_document(&mut window, "Bracket");
    window.msg("save");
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
    let copy = body(&copies[0]);
    assert!(copy.to_string().contains("Bracket"));
    assert_ne!(copy["uuid"], body(&root.join("New project"))["uuid"]);
    let clocks = copy["log"].as_array().expect("a log").iter();
    assert!(clocks.clone().all(|e| e["lamport"].as_u64() < Some(100)));
    assert_eq!(
        original.expect("saved"),
        std::fs::read(storage::layout::log_path(&root.join("New project"))).expect("saved"),
        "the original stays"
    );
}

/// A gray PNG of 2 by 2 pixels.
const PNG: &[u8] =
    b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x02\x00\x00\
    \x00\x02\x08\x02\x00\x00\x00\xfd\xd4\x9a\x73\x00\x00\x00\x0e\x49\x44\x41\x54\x78\x9c\x63\
    \x68\x00\x03\x06\x08\x05\x00\x2a\x0e\x06\x01\x15\x9e\x42\xd7\x00\x00\x00\x00\x49\x45\x4e\
    \x44\xae\x42\x60\x82";

/// The copy `Save a copy` made beside `New project` in `root`.
fn copy_in(root: &std::path::Path) -> std::path::PathBuf {
    std::fs::read_dir(root)
        .expect("the projects folder lists")
        .map(|entry| entry.expect("an entry").path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("New project ("))
        })
        .expect("a copy")
}

/// Autosave stores an attachment with the change that adds it, and the copy may come before.
#[test]
fn a_copy_made_before_the_next_save_has_its_attachments() {
    let mut window = ShellHarness::new();
    window.resize(1280.0, 800.0);
    window.msg("newproject:Personal");
    window.msg("newdoc");
    window.msg("save");
    let root = window.projects_dir().to_path_buf();
    let picture = root.join("New project").join("picture.png");
    std::fs::write(&picture, PNG).expect("the folder is writable");
    window.driver_msg(&format!("image:{}", picture.display()));
    workspace_kit::background::finish();
    window.settle();
    window.driver_msg("accept");
    window.msg("copyproject:0");
    let log = std::fs::read(storage::layout::log_path(&copy_in(&root))).expect("saved");
    let copy = storage::files::deserialize_project(&log, &modules::registry()).expect("loads");
    let ids = copy.attachment_ids();
    assert_eq!(ids.len(), 1, "the picture is in the copy");
    for id in ids {
        assert!(storage::layout::attachment_path(&root, id).exists());
    }
}

/// What a copy settles is only what the banner says of the project copied.
#[test]
#[cfg(unix)]
fn a_copy_leaves_the_banner_of_a_save_that_failed() {
    use std::os::unix::fs::PermissionsExt;
    let mut window = ShellHarness::new();
    window.resize(1280.0, 800.0);
    window.msg("newproject:Personal");
    window.msg("newdoc");
    window.msg("save");
    let root = window.projects_dir().to_path_buf();
    let folder = root.join("New project");
    let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode));
    mode(0o555).expect("the folder is ours");
    rename_document(&mut window, "Bracket");
    window.msg("save");
    let failed = window.file_banner().map(str::to_owned);
    window.msg("copyproject:0");
    let banner = window.file_banner().map(str::to_owned);
    mode(0o755).expect("the folder is ours");
    assert!(failed.is_some_and(|b| b.starts_with("Autosave failed")));
    assert!(banner.is_some_and(|b| b.starts_with("Autosave failed")));
    assert!(copy_in(&root).exists());
}
