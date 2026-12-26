//! Opening a step beside a view the user zoomed shows the step and its handle.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::{Point, Rectangle, Size};

/// A phone held upright.
const PHONE: Size = Size::new(390.0, 844.0);
/// The middle of the plate's upper face, where the arrow of its Depth starts.
const ARROW: [f64; 3] = [0.0, 0.0, 8.0];

/// The plate of the pair on a phone, zoomed in about `at` until its upper face reaches past the
/// free area.
fn close_up(at: Point) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(PHONE.width, PHONE.height);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("fit");
    shell.settle();
    let framed = shell.camera().expect("a tab is on screen").view_height();
    while shell.camera().expect("a tab is on screen").view_height() > framed / 3.0 {
        shell.wheel_view(at, 1.0);
    }
    shell.settle();
    shell
}

fn arrow(shell: &ShellHarness) -> Point {
    let camera = shell.camera().expect("a tab is on screen");
    camera
        .world_to_screen(ARROW, Rectangle::with_size(PHONE))
        .expect("the plate lies in front of the camera")
}

/// Opens the plate's Extrude and lays its dialog out, which gives the upper edge of the sheet.
fn open_extrude(shell: &mut ShellHarness) -> f32 {
    shell.workspace_msg("edit:1");
    assert!(shell.comes_to_rest(), "the dialog opens");
    shell.settle();
    shell.text_bounds("Extrude 1").expect("the dialog shows").y
}

#[test]
fn a_step_opened_after_a_zoom_shows_its_arrow_above_the_sheet() {
    let mut shell = close_up(Point::new(195.0, 150.0));
    let before = shell.camera().expect("a tab is on screen");
    let hidden = arrow(&shell);

    let sheet = open_extrude(&mut shell);

    assert!(
        hidden.y > sheet,
        "{hidden:?} lies behind the sheet at {sheet}"
    );
    let shown = arrow(&shell);
    assert!(
        shown.y < sheet && shown.y > 0.0 && shown.x > 0.0 && shown.x < PHONE.width,
        "{shown:?} beside the sheet at {sheet}"
    );
    let after = shell.camera().expect("a tab is on screen");
    assert!((after.view_height() / before.view_height() - 1.0).abs() < 1e-3);
    assert!((after.yaw - before.yaw).abs() < 1e-4 && (after.pitch - before.pitch).abs() < 1e-4);
}

#[test]
fn a_step_whose_arrow_shows_leaves_a_zoomed_view_alone() {
    let mut shell = close_up(Point::new(195.0, 430.0));
    let before = shell.camera().expect("a tab is on screen");

    let sheet = open_extrude(&mut shell);

    let shown = arrow(&shell);
    assert!(shown.y < sheet, "{shown:?} above the sheet at {sheet}");
    let after = shell.camera().expect("a tab is on screen");
    assert_eq!((after.pos, after.target), (before.pos, before.target));
}
