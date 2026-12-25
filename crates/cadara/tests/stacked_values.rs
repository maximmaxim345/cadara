//! Two dimension values of a sketch dragged onto each other: a press takes the one on top.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::operation::sketch::Point2D;

/// A sketch with the lengths 30 mm and 20 mm, their values lying on each other, and where.
fn stacked() -> (WorkspaceHarness, Point) {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    // Right of the sketch dialog, which takes a finger's press.
    part.frame_sketch(Point2D::new(-30.0, 0.0), 4.0);
    for (y, length) in [(0.0, 30.0), (-30.0, 20.0)] {
        part.msg("tool:line");
        part.click_sketch(0.0, y);
        part.click_sketch(length, y);
        part.msg("escape");
        part.msg("escape");
        part.click_sketch(length / 2.0, y);
        let ruler = part
            .ui_text(&format!("{length} mm  +"))
            .expect("a selected line shows its length");
        part.ui_click(ruler.center());
        part.ui_type(&length.to_string());
        part.ui_key("Enter");
        part.msg("escape");
    }
    let at = part.sketch_on_screen(15.0, 20.0);
    for value in 0..2 {
        part.msg(&format!("dimdrag:{value}:{}:{}", at.x, at.y));
    }
    let [upper, lower] = ["20 mm", "30 mm"].map(|text| {
        part.ui_text(text)
            .unwrap_or_else(|| panic!("no value `{text}`"))
    });
    let both = upper
        .intersection(&lower)
        .expect("the values lie on each other");
    (part, both.center())
}

#[test]
fn a_finger_grabs_the_value_on_top_like_the_mouse() {
    let grabbed = |part: &WorkspaceHarness| part.view_state().tools.dimension_drag.map(|d| d.id);
    let (mut part, at) = stacked();
    part.ui_press(at);
    let mouse = grabbed(&part).expect("the mouse grabs a value");
    part.ui_release();
    part.msg("escape");
    assert_eq!(grabbed(&part), None);
    part.ui_tap(at);
    assert_eq!(grabbed(&part), Some(mouse));
}
