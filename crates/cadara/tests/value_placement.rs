//! Where the values of a sketch show on screen, read from the pills the page draws: the live
//! length of a line being drawn and the ruler of a selected curve keep clear of other values
//! and of the curves they measure.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Rectangle;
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
