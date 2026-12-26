//! A window the user resizes keeps a scene the app framed clear of the panels.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// Right edge of the left column.
const COLUMN: f32 = 316.0;

/// The Part or the Assembly at `document` of the pair, framed in a window 1600 wide.
fn framed(document: usize) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1600.0, 1000.0);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{document}"));
    shell.settle();
    shell.workspace_msg("fit");
    shell.settle();
    shell
}

#[test]
fn a_narrower_window_brings_the_scene_out_from_under_the_column() {
    for document in [0, 1] {
        let mut shell = framed(document);
        let before = shell.scene_on_screen().expect("the scene is drawn");
        assert!(before.x >= COLUMN, "{before:?}");

        shell.resize(960.0, 1000.0);
        shell.settle();

        let after = shell.scene_on_screen().expect("the scene is drawn");
        assert!(after.x >= COLUMN - 1.0, "{after:?}");
        assert!(after.x + after.width <= 961.0, "{after:?}");
    }
}

#[test]
fn a_window_back_at_its_size_shows_the_view_it_had() {
    let mut shell = framed(0);
    let before = shell.scene_on_screen().expect("the scene is drawn");
    for (width, height) in [(1100.0, 1000.0), (960.0, 700.0), (1600.0, 1000.0)] {
        shell.resize(width, height);
        shell.settle();
    }
    let after = shell.scene_on_screen().expect("the scene is drawn");
    assert!(
        (after.x - before.x).abs() < 1.0 && (after.width - before.width).abs() < 1.0,
        "{after:?} instead of {before:?}"
    );
}

#[test]
fn a_wider_window_keeps_the_view() {
    let mut shell = framed(0);
    let before = shell.camera().expect("a tab is on screen");
    shell.resize(1800.0, 1000.0);
    shell.settle();
    let after = shell.camera().expect("a tab is on screen");
    assert_eq!((after.pos, after.target), (before.pos, before.target));
}

/// A phone held upright with a rectangle drawn in a sketch from the point `from` to `to`.
fn phone_sketch(from: [f32; 2], to: [f32; 2]) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for msg in ["add:sketch", "plane:xy"] {
        shell.workspace_msg(msg);
    }
    assert!(shell.comes_to_rest(), "the sketch opens");
    shell.settle();
    shell.workspace_msg("tool:rect");
    shell.click_view(from.into());
    shell.click_view(to.into());
    shell.workspace_msg("tool:select");
    shell.settle();
    shell
}

#[test]
fn a_sketch_on_a_turned_phone_shows_as_large_as_opened_there() {
    let mut shell = phone_sketch([110.0, 300.0], [280.0, 500.0]);
    let upright = shell.scene_on_screen().expect("the sketch is drawn");
    assert!((upright.width - 170.0).abs() < 3.0, "{upright:?}");

    shell.turn(844.0, 390.0);

    let turned = shell.scene_on_screen().expect("the sketch is drawn");
    shell.workspace_msg("lookat");
    shell.settle();
    let opened = shell.scene_on_screen().expect("the sketch is drawn");
    assert!(
        (turned.width - opened.width).abs() < 2.0 && (turned.y - opened.y).abs() < 2.0,
        "{turned:?} instead of {opened:?}"
    );
    assert!(turned.width > 80.0, "{turned:?}");
}

#[test]
fn a_phone_turned_back_shows_the_sketch_as_before() {
    let mut shell = phone_sketch([110.0, 300.0], [280.0, 500.0]);
    let before = shell.scene_on_screen().expect("the sketch is drawn");

    shell.turn(844.0, 390.0);
    shell.turn(390.0, 844.0);

    let after = shell.scene_on_screen().expect("the sketch is drawn");
    assert!(
        (after.x - before.x).abs() < 1.0
            && (after.y - before.y).abs() < 1.0
            && (after.width - before.width).abs() < 1.0,
        "{after:?} instead of {before:?}"
    );
}

#[test]
fn a_small_sketch_keeps_its_size_on_a_turned_phone() {
    let mut shell = phone_sketch([170.0, 370.0], [210.0, 410.0]);
    let before = shell.scene_on_screen().expect("the sketch is drawn");

    shell.turn(844.0, 390.0);

    let after = shell.scene_on_screen().expect("the sketch is drawn");
    assert!(
        (after.width - before.width).abs() < 1.0,
        "{after:?} instead of {before:?}"
    );
}
