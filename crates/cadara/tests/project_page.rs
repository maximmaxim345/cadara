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
