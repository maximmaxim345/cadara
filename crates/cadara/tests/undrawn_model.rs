//! What the shell says of a built model whose mesh is still made (`docs/specs/pending-nodes.md`).
//!
//! The part is the plate of 80 x 50 x 8 mm with two holes in `tests/data/edit-in-place`.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const WINDOW: iced::Size = iced::Size::new(1440.0, 900.0);

/// The plate with a new Fillet of `radius` mm open on the middle of its edge along x at the top.
fn filleted(radius: u32) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(WINDOW.width, WINDOW.height);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.driver_msg("add:fillet");
    shell.settle();
    let edge = shell
        .camera()
        .expect("the view has a camera")
        .world_to_screen(
            [0.0, -25.0, 8.0],
            iced::Rectangle::new(iced::Point::ORIGIN, WINDOW),
        )
        .expect("the edge lies in front of the camera");
    shell.click_view(edge);
    shell.driver_msg(&format!("value:{radius}"));
    shell.settle();
    shell
}

/// The errors the open dialog and the Design tree show.
fn errors(shell: &ShellHarness) -> Vec<String> {
    let mut lines = shell.dump();
    lines.retain(|line| line.contains(" error: "));
    lines
}

#[test]
fn the_errors_of_the_steps_follow_the_newest_model_before_it_is_drawn() {
    let mut shell = filleted(60);
    assert_eq!(errors(&shell).len(), 2, "{:#?}", shell.dump());

    shell.hold_meshes();
    shell.driver_msg("value:2");
    shell.settle_undrawn();
    assert_eq!(errors(&shell), Vec::<String>::new(), "the fix is built");

    shell.driver_msg("value:60");
    shell.settle_undrawn();
    assert_eq!(errors(&shell).len(), 2, "a new error waits for no mesh");

    shell.land_meshes();
    assert_eq!(errors(&shell).len(), 2);
}
