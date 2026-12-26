//! The value pills of a shape being drawn keep clear of the sketch's dimension values, and the
//! tip of what the next click adds keeps clear of those pills.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::{Point, Rectangle, Size, Vector};

fn sketch_on_xy() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// The rectangles of a `Rectangle { x: .., y: .., width: .., height: .. }` list in `text`.
fn rectangles(text: &str) -> Vec<Rectangle> {
    text.split("Rectangle {")
        .skip(1)
        .map(|rest| {
            let field = |name: &str| -> f32 {
                let start = rest.find(&format!("{name}: ")).expect("a field") + name.len() + 2;
                rest[start..]
                    .split([',', ' ', '}'])
                    .next()
                    .and_then(|n| n.parse().ok())
                    .expect("a number")
            };
            Rectangle::new(
                Point::new(field("x"), field("y")),
                Size::new(field("width"), field("height")),
            )
        })
        .collect()
}

/// The tip and the live value pills the dump gives.
fn live_pills(part: &WorkspaceHarness) -> (Option<Rectangle>, Vec<Rectangle>) {
    let line = part
        .dump()
        .into_iter()
        .find_map(|l| l.strip_prefix("debug dump live pills: ").map(str::to_owned))
        .expect("the dump gives the live pills");
    let (tip, pills) = line.split_once(" pills=").expect("both parts");
    (rectangles(tip).first().copied(), rectangles(pills))
}

#[test]
fn the_next_click_tip_steps_off_the_live_length() {
    let mut part = sketch_on_xy();
    part.msg("tool:line");
    let start = part.sketch_on_screen(0.0, 0.0);
    part.ui_click(start);
    for step in 1..=4 {
        part.move_to(start - Vector::new(22.0 * step as f32, 0.0));
    }

    let (tip, pills) = live_pills(&part);
    let tip = tip.expect("the tip shows Horizontal");
    assert!(!pills.is_empty(), "the line shows its length");
    for pill in pills {
        assert!(
            !pill.intersects(&tip),
            "the tip {tip:?} lies under the length {pill:?}"
        );
    }
}

#[test]
fn the_joined_size_of_a_small_rectangle_leaves_a_dimension_value_clear() {
    let mut part = sketch_on_xy();
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 0.0);
    part.msg("done");
    part.msg("constraint:dimension");
    part.click_sketch(15.0, 0.0);
    part.click_sketch(15.0, -8.0);
    part.msg("dimval:30");
    part.msg("dimcommit");
    part.msg("escape");
    let value = part
        .ui_text("30 mm")
        .expect("the dimension shows its value");

    // A first corner up and left of the value, where the joined pill sits down and right of it.
    part.msg("tool:rect");
    let first = value.center() - Vector::new(40.0, 20.0);
    part.ui_click(first);
    part.move_to(first - Vector::new(14.0, 18.0));

    let (_, pills) = live_pills(&part);
    assert_eq!(pills.len(), 1, "the sizes show joined in one pill");
    assert!(
        !pills[0].intersects(&value),
        "the joined pill {:?} hides the value {value:?}",
        pills[0]
    );
}

#[test]
fn the_next_click_tip_stays_inside_a_phone() {
    let mut part = sketch_on_xy();
    part.resize(390.0, 844.0, true);
    part.msg("tool:line");
    let start = Point::new(180.0, 480.0);
    part.ui_click(start);
    for x in [240.0, 300.0, 360.0, 378.0, 386.0] {
        part.move_to(Point::new(x, start.y));
        let tip = live_pills(&part).0.expect("the tip shows Horizontal");
        assert!(tip.is_within(&part.window()), "{tip:?} at {x}");
    }
}
