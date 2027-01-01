//! A project one window renames, moves or deletes while another has it open keeps the edits of
//! both, with a store that keeps everything in memory standing in for the browser's.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::path::PathBuf;
use std::sync::LazyLock;
use storage::fs::{MemoryStore, Store};

static STORE: LazyLock<MemoryStore> = LazyLock::new(|| {
    let store = MemoryStore::default();
    let installed = storage::fs::install(Box::new(store.clone()));
    assert!(installed.is_ok(), "no store is in use yet");
    store
});

/// A window on the Projects page and one with a part of the same project on screen, all stored.
fn two_windows(collection: &str) -> (ShellHarness, ShellHarness) {
    LazyLock::force(&STORE);
    let mut editing = ShellHarness::new();
    editing.resize(1280.0, 800.0);
    editing.msg(&format!("newproject:{collection}"));
    editing.msg("newdoc");
    editing.msg("save");
    let mut listing = editing.another_window();
    listing.resize(1280.0, 800.0);
    (listing, editing)
}

fn rename_document(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

fn rename_project(shell: &mut ShellHarness, name: &str) {
    shell.msg("renameproject:0");
    shell.msg(&format!("draft:{name}"));
    shell.msg("submitdraft");
}

fn delete_project(shell: &mut ShellHarness) {
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
}

/// The names of the documents of the project on screen.
fn documents(shell: &ShellHarness) -> Vec<String> {
    let view = shell.project_view().expect("a project is open");
    let names = view.documents().map(|d| d.name().into_owned());
    names.collect()
}

/// The stored project folders with the names of their documents, by path in the projects folder,
/// without the example project.
fn stored(shell: &ShellHarness) -> Vec<(PathBuf, Vec<String>)> {
    let root = shell.projects_dir();
    let files = STORE.files();
    let logs = files.inside(root).into_keys();
    let example = storage::layout::log_path(&root.join("Examples"));
    logs.filter(|path| path.ends_with(storage::layout::PROJECT_LOG) && *path != example)
        .map(|log| {
            let project = log.parent().expect("a log is in a folder");
            assert!(files.exists(project), "the folder is listed");
            let bytes = files.read(&log).expect("just listed");
            let registry = modules::registry();
            let opened = storage::files::deserialize_project(&bytes, &registry);
            let view = opened.expect("a project log").create_view(&registry);
            let view = view.expect("it replays");
            let names = view.documents().map(|d| d.name().into_owned()).collect();
            let project = project.strip_prefix(root).expect("in the projects folder");
            (project.to_path_buf(), names)
        })
        .collect()
}

fn one(path: &str, document: &str) -> Vec<(PathBuf, Vec<String>)> {
    vec![(path.into(), vec![document.to_string()])]
}

#[test]
fn edits_to_a_project_another_window_renamed_go_to_its_new_place() {
    let (mut listing, mut editing) = two_windows("Personal");
    rename_project(&mut listing, "Lamp");
    rename_document(&mut editing, "Bracket");
    editing.msg("save");
    editing.msg("save");
    assert_eq!(stored(&editing), one("Lamp", "Bracket"));
    assert_eq!(
        editing.file_banner(),
        Some(
            "Another window renamed “New project” to “Lamp”. Its changes and yours are both kept."
        )
    );
    rename_document(&mut editing, "Arm");
    editing.msg("save");
    assert_eq!(stored(&editing), one("Lamp", "Arm"));
}

#[test]
fn edits_to_a_project_in_a_collection_another_window_renamed_go_along() {
    let (mut listing, mut editing) = two_windows("Shop");
    listing.msg("renamecollection:Shop");
    listing.msg("draft:Garage");
    listing.msg("submitdraft");
    rename_document(&mut editing, "Bracket");
    editing.msg("save");
    editing.msg("save");
    assert_eq!(stored(&editing), one("Garage/New project", "Bracket"));
    assert_eq!(
        editing.file_banner(),
        Some("Another window moved “New project” to the collection Garage. Its changes and yours are both kept.")
    );
}

#[test]
fn a_project_another_window_deleted_is_kept_with_the_changes_of_this_one() {
    let (mut listing, mut editing) = two_windows("Personal");
    delete_project(&mut listing);
    assert_eq!(stored(&editing), []);
    rename_document(&mut editing, "Bracket");
    editing.msg("save");
    editing.msg("save");
    assert_eq!(stored(&editing), one("New project", "Bracket"));
    assert_eq!(
        editing.file_banner(),
        Some("Another window deleted “New project”. It had changes of yours, so it is kept.")
    );
    assert_eq!(documents(&editing), ["Bracket"]);
}

#[test]
fn a_project_another_window_deleted_closes_when_only_its_view_changed_here() {
    let (mut listing, mut editing) = two_windows("Personal");
    delete_project(&mut listing);
    for message in ["section", "section:xy", "section:ok"] {
        editing.workspace_msg(message);
    }
    editing.msg("save");
    editing.msg("save");
    assert_eq!(stored(&editing), []);
    assert_eq!(
        editing.file_banner(),
        Some("Another window deleted “New project”.")
    );
    assert!(editing.project_view().is_none(), "its tabs closed");
}

/// Has `shell` create a project and give it `name`.
fn another_project(shell: &mut ShellHarness, name: &str) {
    shell.msg("newproject:Personal");
    shell.msg("home");
    rename_project(shell, name);
}

#[test]
fn a_deleted_project_does_not_come_back_since_another_one_got_its_name() {
    let (mut listing, mut editing) = two_windows("Personal");
    rename_project(&mut listing, "Desk");
    delete_project(&mut listing);
    another_project(&mut listing, "Desk");
    for message in ["section", "section:xy", "section:ok"] {
        editing.workspace_msg(message);
    }
    editing.msg("save");
    editing.msg("save");
    assert_eq!(stored(&editing), [("Desk".into(), vec![])]);
    assert_eq!(
        editing.file_banner(),
        Some("Another window deleted “New project”.")
    );
    assert!(editing.project_view().is_none(), "its tabs closed");
}

#[test]
fn edits_follow_a_project_past_another_one_that_got_a_name_it_had() {
    let (mut listing, mut editing) = two_windows("Personal");
    rename_project(&mut listing, "Desk");
    rename_project(&mut listing, "Shelf");
    another_project(&mut listing, "Desk");
    rename_document(&mut editing, "Bracket");
    editing.msg("save");
    editing.msg("save");
    let mut expected = one("Shelf", "Bracket");
    expected.insert(0, ("Desk".into(), vec![]));
    assert_eq!(stored(&editing), expected);
    assert_eq!(
        editing.file_banner(),
        Some(
            "Another window renamed “New project” to “Shelf”. Its changes and yours are both kept."
        )
    );
}

#[test]
fn a_deleted_project_with_changes_comes_back_beside_the_one_that_got_its_name() {
    let (mut listing, mut editing) = two_windows("Personal");
    delete_project(&mut listing);
    listing.msg("newproject:Personal");
    rename_document(&mut editing, "Bracket");
    editing.msg("save");
    editing.msg("save");
    let mut expected = one("New project (2)", "Bracket");
    expected.insert(0, ("New project".into(), vec![]));
    assert_eq!(stored(&editing), expected);
    assert_eq!(
        editing.file_banner(),
        Some("Another window deleted “New project”. It had changes of yours, so it is kept as “New project (2)”.")
    );
}

#[test]
fn a_project_deleted_while_a_page_went_away_with_an_edit_comes_back() {
    let (mut listing, mut editing) = two_windows("Personal");
    STORE.stop_landing(true);
    rename_document(&mut editing, "Bracket");
    editing.page_hidden();
    drop(editing);
    STORE.stop_landing(false);
    // Another device's window would not know of it either.
    let project = listing.projects_dir().join("New project");
    let log = storage::layout::log_path(&project);
    let name = STORE.aside(&log).pop().expect("set aside");
    let bytes = STORE.read_aside(&log, &name).expect("set aside");
    delete_project(&mut listing);
    STORE.set_aside(&log, &name, &bytes).expect("kept");
    listing.page_hidden();
    listing.pass_time();
    assert_eq!(stored(&listing), one("New project", "Bracket"));
    assert_eq!(
        listing.file_banner(),
        Some("“New project” was deleted while another window still had changes to it, so it is back.")
    );
}

#[test]
fn the_edit_of_a_page_that_went_away_is_found_after_its_project_was_renamed() {
    let (mut listing, mut editing) = two_windows("Personal");
    rename_project(&mut listing, "Lamp");
    STORE.stop_landing(true);
    rename_document(&mut editing, "Bracket");
    editing.page_hidden();
    drop(editing);
    STORE.stop_landing(false);
    listing.page_hidden();
    listing.pass_time();
    listing.msg("openproject:0");
    listing.msg("opendoc:0");
    listing.msg("save");
    assert_eq!(documents(&listing), ["Bracket"]);
    assert_eq!(stored(&listing), one("Lamp", "Bracket"));
}

#[test]
fn the_first_export_from_a_card_includes_a_closed_tabs_edits() {
    exports_edits_of_a_closed_tab(false);
}

#[test]
fn an_export_from_a_card_with_an_open_tab_includes_a_closed_tabs_edits() {
    exports_edits_of_a_closed_tab(true);
}

fn exports_edits_of_a_closed_tab(open: bool) {
    let (mut listing, mut editing) = two_windows("Personal");
    rename_document(&mut editing, "Arm");
    editing.msg("save");
    if open {
        listing.msg("openproject:0");
        listing.msg("opendoc:0");
        listing.msg("home");
    }
    STORE.stop_landing(true);
    editing.msg("newdoc");
    rename_document(&mut editing, "Bracket");
    editing.page_hidden();
    drop(editing);
    STORE.stop_landing(false);
    assert_eq!(stored(&listing), one("New project", "Arm"));

    // Dropping the other harness also removes the temporary download folder.
    std::fs::create_dir_all(listing.projects_dir()).unwrap();
    let target = listing.projects_dir().join("first.cadara");
    listing.msg(&format!("exportproject:0:{}", target.display()));
    let bytes = std::fs::read(target).unwrap();
    let archive = storage::files::unarchive_project(&bytes).unwrap();
    let registry = modules::registry();
    let project = storage::files::deserialize_project(&archive.project_file, &registry).unwrap();
    let view = project.create_view(&registry).unwrap();
    let mut names: Vec<_> = view.documents().map(|d| d.name().into_owned()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Arm", "Bracket"]);
}
