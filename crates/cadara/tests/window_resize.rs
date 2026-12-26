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
