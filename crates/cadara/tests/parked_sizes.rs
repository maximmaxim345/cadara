//! After a finger's tap placed the first point of a shape, its sizes wait on the suggestion bar,
//! where they take no tap meant for the next corner.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::{Point, Rectangle};

/// How far from the first point the next corner of a short line may land.
const REACH: f32 = 70.0;

/// A Part with an open sketch and `tool` holding a first point tapped at the sketch point `x`, `y`.
fn tapped(tool: &str, x: f64, y: f64) -> (WorkspaceHarness, Point) {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(&format!("tool:{tool}"));
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    part.click_sketch(x, y);
    let first = part.sketch_on_screen(x, y);
    (part, first)
}

fn shown(part: &mut WorkspaceHarness, text: &str) -> Rectangle {
    part.ui_text(text)
        .unwrap_or_else(|| panic!("the size `{text}` shows"))
}

#[test]
fn the_sizes_keep_clear_of_the_next_corner() {
    for (tool, sizes) in [
        ("line", &["Length 0 mm"][..]),
        ("rect", &["Width 0 mm", "Height 0 mm"]),
        ("circle", &["\u{2300} 0 mm"]),
        ("polygon", &["\u{2300} 0 mm", "Sides 6"]),
    ] {
        let (mut part, first) = tapped(tool, 0.0, 0.0);
        for size in sizes {
            let at = shown(&mut part, size);
            assert!(
                at.distance(first) > REACH,
                "`{size}` at {at:?} is clear of {first:?}"
            );
        }
    }
}

#[test]
fn the_sizes_change_ends_when_the_first_point_lies_under_them() {
    let (mut part, _) = tapped("line", 0.0, 0.0);
    let left = shown(&mut part, "Length 0 mm");
    let above_left = Point::new(left.center_x(), left.y - 20.0);
    let origin = part.sketch_on_screen(0.0, 0.0);
    let one = part.sketch_on_screen(1.0, 0.0).x - origin.x;
    let mm = |px: f32| f64::from(px / one);

    let (mut part, first) = tapped(
        "line",
        mm(above_left.x - origin.x),
        mm(origin.y - above_left.y),
    );
    let right = shown(&mut part, "Length 0 mm");
    assert!(right.x > left.x);
    assert!(right.distance(first) > REACH);
}

#[test]
fn a_tap_on_a_waiting_size_types_it() {
    let (mut part, _) = tapped("line", 0.0, 0.0);
    let at = shown(&mut part, "Length 0 mm").center();
    part.ui_tap(at);
    part.ui_type("40");
    part.ui_key("Enter");
    let drawn = |part: &WorkspaceHarness| {
        let dump = part.dump();
        let line = dump
            .into_iter()
            .find(|line| line.starts_with("debug dump draft:"))
            .expect("the sketch is open");
        line.contains("\"Sketch 1\", 1, 0")
    };
    assert!(!drawn(&part), "the line has no direction yet");
    part.click_sketch(20.0, 0.0);
    assert!(drawn(&part), "a tap gives it one");
}

#[test]
fn a_mouse_keeps_the_size_beside_its_first_point() {
    let (mut part, first) = tapped("line", 0.0, 0.0);
    icara::pointer::note_kind(icara::pointer::Kind::Mouse);
    let at = shown(&mut part, "0 mm");
    assert!(at.distance(first) < REACH);
}
