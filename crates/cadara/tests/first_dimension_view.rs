//! Accepting the prefilled value of a sketch's first dimension keeps the sketch and the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

#[test]
fn an_unchanged_first_dimension_keeps_the_view_with_a_line_past_the_free_area() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-41.0, 42.25);
    part.click_sketch(-3.5, 17.25);
    part.msg("done");
    // Clicks at window pixels, off the millimeter grid like a pointer's, so the new length nudges the line's ends.
    part.msg("tool:line");
    for (x, y) in [(21.5, -20.25), (79.0, -20.25)] {
        let at = part.sketch_on_screen(x, y);
        part.ui_click(iced::Point::new(at.x.round() + 0.3, at.y.round() + 0.2));
    }
    part.msg("done");
    let end = part.sketch_on_screen(79.0, -20.25);
    let bounds = iced::Rectangle::with_size(iced::Size::new(1280.0, 800.0));
    let free = part.view_state().free_rect(bounds);
    assert!(
        !free.contains(end),
        "the line's end at {end:?} lies outside the free area {free:?}"
    );
    part.click_sketch(40.25, -20.25);
    let before = part.view_state().view.camera.clone();

    part.ui_key("Enter");
    assert!(
        part.ui_field("ruler-input").is_some(),
        "the ruler opened its value"
    );
    part.ui_key("Enter");
    part.click_sketch(-60.0, -40.0);

    assert_eq!(
        part.dump()
            .iter()
            .filter(|l| l.contains("Distance"))
            .count(),
        1
    );
    assert_eq!(
        part.view_state().view.camera,
        before,
        "accepting the measured value moved the view"
    );
}
