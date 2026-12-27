//! A project holding data of a module this build doesn't know says how to open it, and nothing
//! the window does with it touches its files.
#![cfg(debug_driver)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cadara_lib::harness::ShellHarness;
use modeling_module::ModelingModule;
use module::Module;

const WAY_OUT: &str = "This project was saved by a newer Hinagata. Update Hinagata to open it.";

/// Makes the saved log of `project` hold its part under a module no build knows.
fn put_in_an_unknown_module(project: &Path) {
    let log = storage::layout::log_path(project);
    let stored = std::fs::read(&log).expect("the project is saved");
    let body = project::format::decode(&stored).expect("a project log");
    let body = String::from_utf8(body).expect("the body is JSON").replace(
        &ModelingModule::uuid().to_string(),
        &uuid::Uuid::from_u128(224).to_string(),
    );
    std::fs::write(&log, project::format::encode(body.as_bytes())).expect("the log is writable");
}

/// Every file in `folder` with its bytes.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).expect("the folder lists") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let bytes = std::fs::read(&path).expect("the file reads");
            found.insert(path, bytes);
        }
    }
    found
}

/// The shell with one saved Part in `New project`.
fn saved_part() -> (ShellHarness, PathBuf) {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    (shell, project)
}

#[test]
fn a_project_with_an_unknown_module_says_how_to_open_it_and_stays_as_it_is() {
    let (shell, project) = saved_part();
    put_in_an_unknown_module(&project);
    let before = files(&project);

    let mut window = shell.another_window();
    window.resize(1280.0, 800.0);
    assert!(window.shows_text(&format!("Can't open this project. {WAY_OUT}")));
    window.msg("openproject:0");
    assert_eq!(
        window.file_banner(),
        Some(format!("Couldn't open the project. {WAY_OUT}").as_str())
    );
    window.msg("newdoc");
    window.msg("save");
    window.close_window();
    assert_eq!(files(&project), before);
}

#[test]
fn an_open_project_another_window_saved_with_an_unknown_module_is_kept_as_a_copy() {
    let (mut window, project) = saved_part();
    put_in_an_unknown_module(&project);
    let before = files(&project);

    window.msg("docrename");
    window.msg("docname:Bracket");
    window.msg("doccommit");
    window.msg("save");
    let banner = window.file_banner().expect("the window says so").to_owned();
    assert!(banner.ends_with(WAY_OUT), "{banner}");
    assert_eq!(files(&project), before);
}

#[test]
fn the_banner_of_the_projects_page_leaves_the_bottom_buttons_of_a_phone_free() {
    let (shell, project) = saved_part();
    put_in_an_unknown_module(&project);
    let mut window = shell.another_window();
    window.resize(390.0, 844.0);
    window.msg("openproject:0");
    let banner = window
        .text_bounds(&format!("Couldn't open the project. {WAY_OUT}"))
        .expect("the banner shows");
    let buttons =
        844.0 - workspace_kit::view_frame::FLOAT_MARGIN - icara::floating::FLOATING_HEIGHT;
    assert!(
        banner.y + banner.height < buttons,
        "{banner:?} reaches the buttons at {buttons}"
    );
}
