//! The Export dialog on the page: it takes the suggestion bar's place, the view moves beside it,
//! and Undo reaches past it. The project is the one of `edit_in_place.rs`: a plate of
//! 80 x 50 x 8 mm and an Assembly placing it twice.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::touch::{Event as Touch, Finger};
use iced::{Point, Rectangle, Size, Vector};
use modeling_module::ModelingModule;
use std::sync::{Mutex, MutexGuard, PoisonError};

const LANDSCAPE: Size = Size::new(844.0, 390.0);
const PORTRAIT: Size = Size::new(390.0, 844.0);
const TABLET: Size = Size::new(820.0, 1180.0);
const PART: usize = 0;
const ASSEMBLY: usize = 1;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing document `doc`, built and framed as Fit does.
fn shell(window: Size, doc: usize) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(window.width, window.height);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{doc}"));
    settle(&mut shell);
    shell.key("f");
    settle(&mut shell);
    shell
}

/// Lets the page measure its panels and the view follow them.
fn settle(shell: &mut ShellHarness) {
    for _ in 0..3 {
        shell.comes_to_rest();
        shell.settle();
    }
}

/// Whether the suggestion bar is on screen. On a phone its line goes on with what to do next.
fn shows_the_bar(shell: &ShellHarness) -> bool {
    shell
        .texts()
        .iter()
        .any(|text| text.starts_with("Nothing selected"))
}

/// The part of the window the plate of the Part, which the Assembly holds grounded, is drawn in.
fn plate(shell: &ShellHarness, window: Size) -> Rectangle {
    let view = shell.project_view().expect("a tab is on screen");
    let part = view
        .data_ids()
        .find_map(|data| view.open_data_by_id::<ModelingModule>(data))
        .expect("the project holds a part");
    let (low, high) = part
        .persistent
        .build()
        .shape
        .bounding_box()
        .expect("the plate has a size");
    let camera = shell.camera().expect("the view has a camera");
    let corners = (0..8_usize).map(|i| {
        let at = [0, 1, 2].map(|axis| {
            if (i >> axis) & 1 == 0 {
                low[axis]
            } else {
                high[axis]
            }
        });
        camera
            .world_to_screen(at, Rectangle::new(Point::ORIGIN, window))
            .expect("the plate lies in front of the camera")
    });
    corners
        .map(|at| Rectangle::new(at, Size::ZERO))
        .reduce(|a, b| a.union(&b))
        .expect("a box has corners")
}

#[test]
fn export_takes_the_place_of_the_suggestion_bar() {
    let _serial = serial();
    for window in [LANDSCAPE, PORTRAIT, TABLET] {
        for doc in [PART, ASSEMBLY] {
            let mut shell = shell(window, doc);
            assert!(shows_the_bar(&shell), "{window:?} {doc}");
            shell.workspace_msg("export");
            settle(&mut shell);
            assert!(shell.shows_text("Format"));
            assert!(!shows_the_bar(&shell), "{window:?} {doc}");
            shell.click_text("Cancel");
            settle(&mut shell);
            assert!(shows_the_bar(&shell), "{window:?} {doc}");
        }
    }
}

#[test]
fn the_model_moves_beside_export() {
    let _serial = serial();
    for window in [LANDSCAPE, PORTRAIT] {
        for doc in [PART, ASSEMBLY] {
            let mut shell = shell(window, doc);
            shell.workspace_msg("export");
            settle(&mut shell);
            let title = shell.text_bounds("Export").expect("the dialog shows");
            let cancel = shell.text_bounds("Cancel").expect("the dialog shows");
            let plate = plate(&shell, window);
            if window == LANDSCAPE {
                // The side sheet is 320 px wide.
                assert!(cancel.x < 160.0 && plate.x > 320.0, "{doc}: {plate:?}");
            } else {
                assert!(
                    plate.y + plate.height < title.y,
                    "{doc}: {plate:?} {title:?}"
                );
            }
            assert!(plate.x + plate.width < window.width, "{doc}: {plate:?}");
        }
    }
}

/// Taps the view, which takes presses beside Export.
fn tap_with_two_fingers(shell: &mut ShellHarness, at: Point) {
    let fingers = [(Finger(1), at), (Finger(2), at + Vector::new(80.0, 0.0))];
    let down = fingers.map(|(id, position)| Touch::FingerPressed { id, position });
    let up = fingers.map(|(id, position)| Touch::FingerLifted { id, position });
    for event in down.into_iter().chain(up) {
        shell.view_event(&iced::Event::Touch(event), at);
    }
    shell.settle();
}

#[test]
fn two_fingers_beside_export_undo_like_the_button() {
    let _serial = serial();
    for doc in [PART, ASSEMBLY] {
        let mut shell = shell(LANDSCAPE, doc);
        shell.workspace_msg("addparam:wall=2.5");
        shell.workspace_msg("addparam:rib=1.5");
        shell.workspace_msg("export");
        settle(&mut shell);
        for left in ["Undid", "Undid", "Nothing to undo"] {
            tap_with_two_fingers(&mut shell, Point::new(560.0, 200.0));
            let notice = shell.notice().expect("a notice says what it did");
            assert!(notice.starts_with(left), "{doc}: {notice}");
            assert!(shell.shows_text("Format"), "Export stays open");
        }
    }
}
