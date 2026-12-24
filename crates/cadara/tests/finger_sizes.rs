//! A finger drawing a circle or polygon sees its sizes above it, where its hand hides nothing.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::touch::{Event, Finger};
use iced::{Point, Rectangle, Vector};
use modeling_module::operation::sketch::Point2D;

/// Draws with `tool` by a finger from the sketch origin by `drag`, and gives where the finger
/// stays.
fn draw_with_a_finger(part: &mut WorkspaceHarness, tool: &str, drag: Vector) -> Point {
    part.msg(&format!("tool:{tool}"));
    let id = Finger(1);
    let start = part.sketch_on_screen(0.0, 0.0);
    part.touch(Event::FingerPressed {
        id,
        position: start,
    });
    let mut at = start;
    for step in 1..=6u8 {
        part.wait(16);
        at = start + drag * (f32::from(step) / 6.0);
        part.touch(Event::FingerMoved { id, position: at });
    }
    at
}

/// A Part with an open sketch on the XY plane, shown around `center`.
fn sketch(center: Point2D) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(center, 4.0);
    part
}

/// The value pill reading a text that starts with `start`.
fn value(part: &mut WorkspaceHarness, start: &str) -> Rectangle {
    part.ui_texts()
        .into_iter()
        .find(|(text, _)| text.starts_with(start))
        .unwrap_or_else(|| panic!("no value starting with `{start}` shows"))
        .1
}

#[test]
fn a_finger_drawing_a_circle_sees_its_diameter_above_it() {
    let mut part = sketch(Point2D::new(0.0, 0.0));

    let finger = draw_with_a_finger(&mut part, "circle", Vector::new(72.0, 48.0));

    let diameter = value(&mut part, "\u{2300}");
    assert!(
        diameter.y + diameter.height < finger.y,
        "the diameter at {diameter:?} lies above the finger at {finger:?}"
    );
}

#[test]
fn a_finger_drawing_a_polygon_sees_its_diameter_and_sides_above_it() {
    let mut part = sketch(Point2D::new(0.0, 0.0));

    let finger = draw_with_a_finger(&mut part, "polygon", Vector::new(72.0, 48.0));

    for start in ["\u{2300}", "Sides"] {
        let pill = value(&mut part, start);
        assert!(
            pill.y + pill.height < finger.y,
            "`{start}` at {pill:?} lies above the finger at {finger:?}"
        );
    }
}

#[test]
fn at_the_top_of_the_view_the_diameter_sits_on_the_side_away_from_the_finger() {
    for right in [1.0, -1.0] {
        let mut part = sketch(Point2D::new(0.0, -75.0));
        let center = part.sketch_on_screen(0.0, 0.0);

        draw_with_a_finger(&mut part, "circle", Vector::new(72.0 * right, 48.0));

        let diameter = value(&mut part, "\u{2300}").center();
        assert!(
            (diameter.x - center.x) * right < 0.0,
            "a finger drawing by {right} sees the diameter at {diameter:?}, the center is at {center:?}"
        );
    }
}
