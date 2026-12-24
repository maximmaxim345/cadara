//! Where the values of a sketch show on screen, read from the pills the page draws: the live
//! length of a line being drawn and the ruler of a selected curve keep clear of other values
//! and of the curves they measure.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::{Point, Rectangle};
use modeling_module::operation::sketch::Point2D;

/// Window pixels per millimeter the sketches are shown at.
const PX_PER_MM: f64 = 4.0;

/// A Part with an open sketch on the XY plane, shown at [`PX_PER_MM`] around `center`.
fn sketch(center: Point2D) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(center, PX_PER_MM);
    part
}

fn bounds_of(part: &mut WorkspaceHarness, text: &str) -> Rectangle {
    part.ui_text(text)
        .unwrap_or_else(|| panic!("no `{text}` on the page"))
}

fn overlap(a: Rectangle, b: Rectangle) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// Pixels from `center` to the nearest point of `rect`.
fn nearest(rect: Rectangle, center: Point) -> f32 {
    let x = center.x.clamp(rect.x, rect.x + rect.width);
    let y = center.y.clamp(rect.y, rect.y + rect.height);
    Point::new(x, y).distance(center)
}

#[test]
fn the_live_length_of_a_line_keeps_off_a_dimension_value() {
    let mut part = sketch(Point2D::new(15.0, 0.0));
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 0.0);
    part.msg("escape");
    part.msg("escape");
    part.click_sketch(15.0, 0.0);
    let ruler = bounds_of(&mut part, "30 mm  +");
    part.ui_click(ruler.center());
    part.ui_type("30");
    part.ui_key("Enter");
    part.msg("escape");
    let value = bounds_of(&mut part, "30 mm");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    for (x, y, text) in [(24.0, 7.0, "25 mm"), (36.0, 15.0, "39 mm")] {
        part.move_to(part.sketch_on_screen(x, y));
        let live = bounds_of(&mut part, text);
        assert!(
            !overlap(live, value),
            "the live `{text}` at {live:?} covers the value at {value:?}"
        );
    }
}

#[test]
fn the_ruler_of_a_selected_circle_or_arc_sits_outside_its_rim() {
    let mut part = sketch(Point2D::new(0.0, 0.0));
    part.msg("tool:circle");
    part.click_sketch(-20.0, 0.0);
    part.click_sketch(-10.0, 0.0);
    part.msg("escape");
    part.msg("tool:arc-center");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(30.0, 0.0);
    part.click_sketch(20.0, 10.0);
    part.msg("escape");
    part.msg("escape");
    for (rim, center, text) in [
        ((-10.0, 0.0), (-20.0, 0.0), "⌀ 20 mm  +"),
        ((27.071, 7.071), (20.0, 0.0), "R 10 mm  +"),
    ] {
        part.msg("escape");
        part.click_sketch(rim.0, rim.1);
        let pill = bounds_of(&mut part, text);
        let at = part.sketch_on_screen(center.0, center.1);
        let radius = at.distance(part.sketch_on_screen(center.0 + 10.0, center.1));
        let gap = nearest(pill, at) - radius;
        assert!(
            gap > 0.0,
            "`{text}` at {pill:?} reaches {} px inside its rim",
            -gap
        );
    }
}

#[test]
fn the_view_lifts_values_onto_the_suggestion_bar_only_while_the_bar_shows() {
    let mut part = sketch(Point2D::new(0.0, 0.0));
    part.msg("tool:rect");
    part.click_sketch(-20.0, -10.0);
    part.click_sketch(20.0, 15.0);
    part.key("Escape");
    assert!(part.view_state().inbox.value_floor.is_some());

    part.msg("sfillet:chamfer");

    assert_eq!(
        part.view_state().inbox.value_floor,
        None,
        "the chamfer's dialog hides the bar"
    );
}
