//! The starter designs on the Projects page and in its search, driven in the shell.
#![cfg(debug_driver)]

use cadara_lib::example::PROJECT;
use cadara_lib::harness::ShellHarness;
use cadara_lib::starters::STARTERS;
use project::ProjectSource;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Starting a shell points `CADARA_PROJECTS_DIR` at its folder, so one runs at a time.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell on the home page of a fresh library, in a window tall enough for every section.
fn home(width: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, 2400.0);
    shell
}

/// The projects of Personal but the example, which lie in the projects folder itself.
fn projects(shell: &ShellHarness) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(shell.projects_dir())
        .expect("the projects folder exists")
        .map(|e| e.unwrap().path())
        .filter(|path| storage::layout::log_path(path).exists() && !path.ends_with(PROJECT))
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    names.sort_unstable();
    names
}

fn uuid(folder: PathBuf) -> uuid::Uuid {
    let log = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    storage::files::deserialize_project(&log, &modules::registry())
        .unwrap()
        .uuid()
}

#[test]
fn every_design_follows_the_collections_and_is_no_project_until_used() {
    let _serial = serial();
    let shell = home(1280.0);

    let below = |a: &str, b: &str| {
        let (a, b) = (shell.text_bounds(a).unwrap(), shell.text_bounds(b).unwrap());
        assert!(b.y > a.y, "{b:?} is not below {a:?}");
    };
    below("Collections", "Starter designs");
    for starter in STARTERS {
        below("Starter designs", starter.name);
    }
    assert_eq!(projects(&shell), [""; 0]);
}

#[test]
fn a_click_on_a_tile_opens_a_copy_with_its_parameters() {
    let _serial = serial();
    for starter in STARTERS {
        let mut shell = home(1280.0);
        shell.click_text(starter.name);
        shell.settle();

        assert_eq!(shell.tab_kind(), Some("Part"));
        assert_eq!(projects(&shell), [starter.name]);
        let size = match starter.name {
            "Wall bracket" => "4.5 mm",
            "Knob for a D shaft" => "shaft*3/4",
            "Print-in-place hinge" => "0.3 mm",
            _ => "0.2 mm",
        };
        assert!(shell.shows_text(size), "{:?}", shell.texts());
    }
}

#[test]
fn each_use_makes_a_project_of_its_own() {
    let _serial = serial();
    let mut shell = home(1280.0);
    shell.msg("usestarter:0");
    shell.msg("home");
    shell.msg("nav:0");
    shell.click_text("Print-in-place hinge");
    shell.msg("home");
    shell.msg("nav:0");
    shell.msg("usestarter:0");

    assert_eq!(
        projects(&shell),
        ["Print-in-place hinge", "Wall bracket", "Wall bracket (2)"]
    );
    let personal = shell.projects_dir();
    assert_ne!(
        uuid(personal.join("Wall bracket")),
        uuid(personal.join("Wall bracket (2)"))
    );
}

#[test]
fn a_folded_parameters_panel_unfolds_for_a_design() {
    let _serial = serial();
    let mut shell = home(1280.0);
    shell.msg("usestarter:0");
    let add = shell.text_bounds("+ Parameter").unwrap();
    // The arrow that folds the panel is right of `+ Parameter`.
    shell.click_at(iced::Point::new(add.x + add.width + 24.0, add.center_y()));
    assert!(!shell.shows_text("4.5 mm"), "{:?}", shell.texts());

    shell.msg("home");
    shell.msg("nav:0");
    shell.msg("usestarter:0");

    assert!(shell.shows_text("4.5 mm"));
}

#[test]
fn a_phone_opens_the_drawer_with_the_parameters() {
    let _serial = serial();
    let mut shell = home(390.0);
    let at = shell.text_bounds("Knob for a D shaft").unwrap().center();
    shell.touch(&[at]);
    shell.resize(390.0, 844.0);
    shell.settle();

    assert!(shell.panels_shown());
    assert!(shell.shows_text("shaft*3/4"), "{:?}", shell.texts());
}

#[test]
fn a_finger_that_scrolls_the_page_from_a_tile_uses_nothing() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    let tile = shell.text_bounds("Wall bracket").unwrap().center();
    // Scrolled so the tile is in the window, where a finger can start on it.
    shell.resize(390.0, tile.y + 200.0);
    for end in [12.0, 30.0, 300.0] {
        for back in [false, true] {
            let mut path: Vec<_> = (0..=6)
                .map(|step| iced::Point::new(tile.x, (step as f32 / 6.0).mul_add(-end, tile.y)))
                .collect();
            if back {
                path.push(tile);
            }
            shell.touch(&path);
            assert_eq!(projects(&shell), [""; 0], "{end} px, back {back}");
        }
    }

    shell.touch(&[tile]);
    assert_eq!(projects(&shell), ["Wall bracket"]);
}

#[test]
fn the_search_finds_a_design_by_its_name_and_other_words() {
    let _serial = serial();
    for (text, name) in [
        ("KNOB", "Knob for a D shaft"),
        ("dial", "Knob for a D shaft"),
        ("case", "Box with loose lid"),
        ("angle", "Wall bracket"),
    ] {
        let mut shell = home(1280.0);
        let before = shell.texts();
        shell.msg(&format!("search:{text}"));
        let count = |texts: &[String]| texts.iter().filter(|t| *t == name).count();
        assert_eq!(count(&shell.texts()), count(&before) + 1, "{text}");

        shell.msg("searchenter");
        assert_eq!(projects(&shell), [name]);
        assert_eq!(shell.tab_kind(), Some("Part"));
    }
}

#[test]
fn a_search_within_a_project_finds_no_design() {
    let _serial = serial();
    let mut shell = home(1280.0);
    shell.msg("newproject:Personal");
    shell.msg("search:hinge");
    assert!(!shell.shows_text("Print-in-place hinge"));
    shell.msg("nav:0");
    shell.msg("search:hinge");
    assert!(shell.shows_text("Print-in-place hinge"));
}
