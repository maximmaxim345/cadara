//! A page that goes away before its writes land leaves its edits to the next window, with a store
//! that keeps everything in memory standing in for the browser's.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::LazyLock;
use storage::fs::{MemoryStore, Store};

static STORE: LazyLock<MemoryStore> = LazyLock::new(|| {
    let store = MemoryStore::default();
    let installed = storage::fs::install(Box::new(store.clone()));
    assert!(installed.is_ok(), "no store is in use yet");
    store
});

/// A window with a part of the project `New project` on screen, all of it stored.
fn window() -> ShellHarness {
    LazyLock::force(&STORE);
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    shell
}

fn open_part(shell: &mut ShellHarness) {
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
}

fn rename_document(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

/// The names of the documents of the project on screen.
fn documents(shell: &ShellHarness) -> Vec<String> {
    let view = shell.project_view().expect("a project is open");
    let names = view.documents().map(|d| d.name().into_owned());
    names.collect()
}

/// How many logs are set aside for the project.
fn aside(shell: &ShellHarness) -> usize {
    let project = shell.projects_dir().join("New project");
    STORE.aside(&storage::layout::log_path(&project)).len()
}

#[test]
fn the_edit_of_a_page_that_went_away_is_there_when_the_project_opens_again() {
    let mut shell = window();
    STORE.stop_landing(true);
    rename_document(&mut shell, "Bracket");
    shell.page_hidden();
    assert_eq!(aside(&shell), 1);
    shell.restart();
    STORE.stop_landing(false);

    open_part(&mut shell);
    assert_eq!(documents(&shell), ["Bracket"]);
    assert_eq!(shell.file_banner(), None, "nothing else changed it");
    // Landed, so what was set aside goes.
    shell.msg("save");
    shell.msg("save");
    assert_eq!(aside(&shell), 0);
    shell.restart();
    open_part(&mut shell);
    assert_eq!(documents(&shell), ["Bracket"]);
}

#[test]
fn a_window_that_stays_takes_in_the_edit_of_a_page_that_went_away_when_it_shows() {
    let mut staying = window();
    let mut leaving = staying.another_window();
    open_part(&mut leaving);
    STORE.stop_landing(true);
    rename_document(&mut leaving, "Bracket");
    leaving.page_hidden();
    drop(leaving);
    STORE.stop_landing(false);
    assert_ne!(documents(&staying), ["Bracket"]);

    staying.page_hidden();
    assert_eq!(documents(&staying), ["Bracket"]);
    assert_eq!(
        staying.file_banner(),
        Some(
            "This project was also saved from another window. Its changes and yours are both kept."
        )
    );
    staying.page_hidden();
    assert_eq!(aside(&staying), 0);
}
