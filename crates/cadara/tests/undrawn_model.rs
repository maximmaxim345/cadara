//! What the shell says of a built model whose mesh is still made (`docs/specs/pending-nodes.md`).
//!
//! The part is the plate of 80 x 50 x 8 mm with two holes in `tests/data/edit-in-place`.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::time::Duration;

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

/// What the notice of a model still drawn says after its name, `None` while it does not show.
fn notice(shell: &ShellHarness) -> Option<String> {
    let texts = shell.texts();
    texts
        .iter()
        .find_map(|text| text.strip_prefix("Drawing the new model"))
        .map(str::to_owned)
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

#[test]
fn a_notice_says_that_the_new_model_is_still_drawn() {
    let mut shell = filleted(2);
    shell.hold_meshes();
    shell.driver_msg("value:3");
    shell.settle_undrawn();
    std::thread::sleep(Duration::from_millis(300));
    assert!(notice(&shell).is_some(), "{:#?}", shell.texts());
    assert!(!shell.shows_text("Stop"), "nothing stops a mesh");

    std::thread::sleep(Duration::from_millis(1700));
    let counted = notice(&shell).expect("the mesh is still held back");
    assert!(
        counted.starts_with(", ") && counted.ends_with(" s"),
        "{counted}"
    );

    shell.land_meshes();
    assert_eq!(notice(&shell), None, "the new model is drawn");
}

#[test]
fn the_pointer_on_the_notice_of_a_model_still_drawn_asks_for_no_frames() {
    let mut shell = filleted(2);
    shell.hold_meshes();
    shell.driver_msg("value:3");
    shell.settle_undrawn();
    std::thread::sleep(Duration::from_millis(300));
    let text = shell
        .texts()
        .into_iter()
        .find(|text| text.starts_with("Drawing the new model"))
        .expect("the notice shows");
    let at = shell.text_bounds(&text).expect("it shows").center();
    let point = |shell: &mut ShellHarness, position| {
        shell.page_event(&iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position,
        }));
        shell.redraw()
    };
    assert!(point(&mut shell, at) > 0, "the pointer came onto it");
    shell.redraw();
    for _ in 0..5 {
        assert_eq!(shell.redraw(), 0);
    }

    // A notice that goes with the work under the pointer keeps no later one.
    shell.land_meshes();
    point(&mut shell, iced::Point::new(900.0, 420.0));
    shell.show_notice("Nothing to undo");
    shell.pass_notice_time();
    assert_eq!(shell.notice(), None);
}
