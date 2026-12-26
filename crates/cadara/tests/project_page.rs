//! What the project page takes from a click and a finger beside its rows.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::Point;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Touch density is process wide, so each test holds this while it runs.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The page of a project of `documents` parts in a window of `width` by `height`.
fn project_page(width: f32, height: f32, documents: usize) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Personal");
    for _ in 0..documents {
        shell.msg("newdoc");
        shell.msg("home");
    }
    shell.msg("openproject:0");
    shell
}

/// The names of the documents made one after the other by `messages` in a project called `name`.
fn made(name: &str, messages: &[&str]) -> Vec<String> {
    let mut shell = project_page(1440.0, 900.0, 0);
    shell.msg("renameproject:0");
    shell.msg(&format!("draft:{name}"));
    shell.msg("submitdraft");
    for message in messages {
        shell.msg("tab:0");
        shell.msg(message);
    }
    let mut names = shell.document_names();
    names.sort();
    names
}

#[test]
fn the_first_part_is_named_like_its_project() {
    let _serial = serial();
    for (project, messages, names) in [
        ("Hook", ["newdoc", "newdoc"], ["Hook", "Untitled 1"]),
        (
            "Hook",
            ["newassembly", "newdoc"],
            ["Untitled 1", "Untitled 2"],
        ),
        (
            "New project",
            ["newdoc", "newdoc"],
            ["Untitled 1", "Untitled 2"],
        ),
        (
            "New project (2)",
            ["newdoc", "newdoc"],
            ["Untitled 1", "Untitled 2"],
        ),
        (
            "New projector",
            ["newdoc", "newdoc"],
            ["New projector", "Untitled 1"],
        ),
    ] {
        assert_eq!(made(project, &messages), names, "{project} {messages:?}");
    }
}

/// An entry only the menu of the page has.
const PAGE_MENU: &str = "New folder here";

#[test]
fn the_empty_page_opens_its_menu_down_to_its_edges() {
    let _serial = serial();
    for (width, height, documents) in [
        (1440.0, 900.0, 1),
        (820.0, 1180.0, 1),
        (390.0, 844.0, 1),
        (844.0, 390.0, 1),
        (1440.0, 900.0, 40),
        (390.0, 844.0, 40),
    ] {
        let mut spots = vec![Point::new(4.0, height / 2.0)];
        if documents == 1 {
            spots.push(Point::new(width / 2.0, height - 80.0));
            // Beside the scrollbar, which takes its own presses.
            spots.push(Point::new(width - 14.0, height - 80.0));
        }
        for at in spots {
            for (how, open) in [
                (
                    "a right click",
                    ShellHarness::right_click_at as fn(&mut _, _),
                ),
                ("a held finger", ShellHarness::hold_at),
            ] {
                let mut shell = project_page(width, height, documents);
                assert!(!shell.shows_text(PAGE_MENU));
                open(&mut shell, at);
                assert!(
                    shell.shows_text(PAGE_MENU),
                    "{how} at {at} of {width} x {height} with {documents} documents"
                );
            }
        }
    }
}

#[test]
fn a_tap_on_the_scope_chip_widens_the_search() {
    let _serial = serial();
    for (width, height) in [
        (1440.0, 900.0),
        (820.0, 1180.0),
        (390.0, 844.0),
        (844.0, 390.0),
    ] {
        let mut shell = project_page(width, height, 1);
        // Phone shows the field only while the search is open.
        if width < 600.0 || height < 500.0 {
            shell.msg("searchbutton");
        }
        shell.msg("search:Untitled");
        let chip = shell
            .text_bounds("in New project")
            .expect("the search is limited to the project");
        shell.tap_at(Point::new(chip.x + chip.width + 12.0, chip.center_y()));
        assert!(
            !shell.shows_text("in New project"),
            "the x of the chip at {width} x {height}"
        );
    }
}
