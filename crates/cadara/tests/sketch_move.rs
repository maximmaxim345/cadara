//! The Move tool of a sketch, driven without a window through the debug driver's messages and
//! clicks and drags at sketch coordinates.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Sketch, SketchConstraint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

/// The drafted sketch step and how many undo steps its draft has.
fn drafted(part: &WorkspaceHarness) -> (Step, usize) {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.clone().expect("a draft is open");
    (draft.item, draft.history.len())
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
    match drafted(part).0.operation {
        ModelingOperation::Sketch(sketch) => sketch,
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// The points of the sketch in hundredths of a millimeter, sorted.
fn points(part: &WorkspaceHarness) -> Vec<(i64, i64)> {
    let mut points: Vec<(i64, i64)> = sketch(part)
        .points
        .iter()
        .map(|(_, p)| {
            (
                (p.pos.x * 100.0).round() as i64,
                (p.pos.y * 100.0).round() as i64,
            )
        })
        .collect();
    points.sort_unstable();
    points
}

fn corners(low: (i64, i64), high: (i64, i64)) -> Vec<(i64, i64)> {
    [
        (low.0, low.1),
        (low.0, high.1),
        (high.0, low.1),
        (high.0, high.1),
    ]
    .map(|(x, y)| (x * 100, y * 100))
    .to_vec()
}

/// The `debug dump move:` line.
fn dialog(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump move:"))
        .expect("dump logs the move dialog")
        .replace("\\\"", "\"")
}

/// A sketch with a 30 x 20 mm rectangle from (10, 10), all of it selected.
fn selected_rectangle() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(40.0, 30.0);
    part.msg("tool:select");
    for (x, y) in [(25.0, 10.0), (40.0, 20.0), (25.0, 30.0), (10.0, 20.0)] {
        part.click_sketch(x, y);
        part.wait(600);
    }
    part
}

/// A 30 mm line from (10, 10) along X whose dimension follows parameter `width`, picked in the open dialog.
fn moving_expression_line() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:width=30");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(40.0, 10.0);
    part.msg("constraint:dimension");
    part.click_sketch(25.0, 10.0);
    part.click_sketch(25.0, 20.0);
    part.msg("dimval:width");
    part.msg("dimcommit");
    part.msg("tool:select");
    part.msg("smove");
    part.msg("smcurve:0");
    part
}

/// Drags from `from` in the window by `by` pixels.
fn drag(part: &mut WorkspaceHarness, from: iced::Point, by: iced::Vector) {
    part.move_to(from);
    part.press();
    for step in 1..=5u8 {
        part.wait(30);
        part.move_to(from + by * (f32::from(step) / 5.0));
    }
    part.wait(30);
    part.release();
}

#[test]
fn a_fixed_circle_refuses_the_move_and_the_dialog_names_it() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(25.0, 0.0);
    part.msg("escape");
    part.msg("constraint:fix");
    part.click_sketch(20.0, 0.0);
    part.msg("escape");
    part.msg("smove");
    part.msg("smcurve:0");
    part.msg("smvalue:x=10");
    let line = dialog(&part);
    assert!(
        line.contains(r#"blocker=Some("Point 1 is fixed and holds the selection.")"#),
        "{line}"
    );
    let before = points(&part);
    part.msg("accept");
    assert_eq!(points(&part), before);
}

#[test]
fn typed_distances_move_the_selection_in_one_undo_step() {
    let mut part = selected_rectangle();
    let (before, steps) = drafted(&part);
    part.msg("smove");
    part.msg("smvalue:x=5");
    part.msg("smvalue:y=-15");
    assert_eq!(points(&part), corners((15, -5), (45, 15)), "previewed");
    part.msg("smaccept");

    assert_eq!(points(&part), corners((15, -5), (45, 15)));
    assert_eq!(drafted(&part).1, steps + 1);
    part.msg("undo");
    assert_eq!(drafted(&part).0, before);
}

#[test]
fn changing_units_keeps_the_typed_move_distances_and_angle() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smvalue:x=5");
    part.msg("smvalue:y=15");
    part.msg("smvalue:angle=30");
    part.msg("units:in");
    part.msg("units:rad");
    let fields = part.ui_field_texts();
    for expected in ["5 mm", "15 mm", "30 deg"] {
        assert!(fields.iter().any(|field| field == expected), "{fields:?}");
    }
}

#[test]
fn a_typed_distance_follows_the_value_someone_else_gives_its_parameter() {
    use modeling_module::persistent_data::ModelingTransaction;
    let mut part = selected_rectangle();
    part.msg("addparam:pitch=3 mm");
    part.msg("smove");
    part.msg("smvalue:x=pitch");
    let moved = points(&part);
    let view = std::sync::Arc::clone(part.view());
    let data = part.data();
    let stored = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut pitch = stored.persistent.parameters()[0].clone();
    pitch.expression.text = "9 mm".into();
    let change = ModelingTransaction::SetParameter(pitch);
    part.change_elsewhere::<ModelingModule>(data, [change]);
    let further: Vec<_> = moved.iter().map(|(x, y)| (x + 600, *y)).collect();
    assert_eq!(points(&part), further);
}

#[test]
fn a_dragged_arrow_moves_the_selection_along_it() {
    let mut part = selected_rectangle();
    part.msg("smove");
    let center = part.sketch_on_screen(25.0, 20.0);
    let by = part.sketch_on_screen(37.0, 24.0) - center;
    drag(&mut part, center + iced::Vector::new(40.0, 0.0), by);

    assert!(
        dialog(&part).contains("x: 12.0, y: 0.0"),
        "{}",
        dialog(&part)
    );
    assert_eq!(points(&part), corners((22, 10), (52, 30)));
}

#[test]
fn a_dragged_arc_turns_the_selection_counterclockwise_about_the_picked_center() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smpick:center");
    part.click_sketch(10.0, 10.0);
    part.wait(600);
    let center = part.sketch_on_screen(10.0, 10.0);
    // The arc runs at 40 px between the arrows, up is negative on screen.
    let at = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        center + iced::Vector::new(40.0 * cos, -40.0 * sin)
    };
    let by = at(135.0) - at(45.0);
    drag(&mut part, at(45.0), by);

    assert!(dialog(&part).contains("angle: 90.0"), "{}", dialog(&part));
    assert_eq!(points(&part), corners((-10, 10), (10, 40)));
}

#[test]
fn the_dialog_names_what_a_turn_removes_before_accept() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smvalue:angle=30");
    let shown = dialog(&part);
    assert!(
        shown.contains("Accept removes")
            && shown.contains("Horizontal")
            && shown.contains("Vertical"),
        "{shown}"
    );
    part.msg("smaccept");
    assert!(sketch(&part).constraints.iter().all(|(_, c)| !matches!(
        c,
        SketchConstraint::Horizontal { .. } | SketchConstraint::Vertical { .. }
    )));
}

#[test]
fn copy_leaves_the_original_and_keeps_the_expression_of_its_dimension() {
    let mut part = moving_expression_line();
    part.msg("smcopy:1");
    part.msg("smvalue:y=-20");
    part.msg("smaccept");

    assert_eq!(
        points(&part),
        [(1000, -1000), (1000, 1000), (4000, -1000), (4000, 1000)]
    );
    let expressions = drafted(&part).0.expressions;
    assert_eq!(expressions.len(), 2, "{expressions:?}");
    assert_eq!(expressions[0].1, expressions[1].1);
}

#[test]
fn escape_and_cancel_leave_the_sketch_as_it_was() {
    let mut part = selected_rectangle();
    let before = drafted(&part);
    part.msg("smove");
    part.msg("escape");
    assert!(dialog(&part).contains("closed"), "{}", dialog(&part));
    assert_eq!(drafted(&part), before);

    part.msg("smove");
    part.msg("smcurve:0");
    part.msg("smvalue:x=5");
    part.msg("escape");
    part.msg("escape");
    assert!(!dialog(&part).contains("closed"), "Esc keeps the picks");
    part.msg("smcancel");
    assert_eq!(drafted(&part), before);
}

#[test]
fn geometry_does_not_drag_while_the_dialog_is_open() {
    let mut part = selected_rectangle();
    part.msg("smove");
    let from = part.sketch_on_screen(40.0, 30.0);
    drag(&mut part, from, iced::Vector::new(40.0, -40.0));
    assert_eq!(points(&part), corners((10, 10), (40, 30)));
}

#[test]
fn delete_waits_for_the_move_and_a_letter_goes_into_the_number() {
    let mut part = selected_rectangle();
    part.msg("smove");
    let before = drafted(&part);
    part.key("Delete");
    assert_eq!(part.notice().as_deref(), Some("Finish the move first."));
    assert_eq!(drafted(&part), before);

    let mut part = selected_rectangle();
    part.msg("smove");
    let before = drafted(&part);
    part.ui_type("x");
    assert_eq!(part.notice(), None);
    assert_eq!(part.ui_field_texts()[0], "x");
    assert_eq!(drafted(&part), before);
}

#[test]
fn a_click_on_no_geometry_puts_the_center_there() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smvalue:x=3");
    part.msg("smpick:center");
    part.click_sketch(50.0, 50.0);
    assert!(
        dialog(&part).contains("center=Some(Point2D { x: 47.0, y: 50.0 })"),
        "the handles sit on the place clicked: {}",
        dialog(&part)
    );
    part.msg("smvalue:x=0");
    part.msg("smvalue:angle=180");
    assert_eq!(points(&part), corners((54, 70), (84, 90)));
}

#[test]
fn typed_digits_go_to_the_x_distance_and_enter_accepts_after_keeping_them() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.ui_type("12");
    part.ui_key("Enter");
    assert!(dialog(&part).contains("x: 12.0"), "{}", dialog(&part));
    part.ui_key("Enter");
    assert!(dialog(&part).contains("closed"), "{}", dialog(&part));
    assert_eq!(points(&part), corners((22, 10), (52, 30)));
}

#[test]
fn undo_closes_the_dialog_without_the_move() {
    let mut part = selected_rectangle();
    let before = drafted(&part);
    part.msg("smove");
    part.msg("smvalue:x=5");
    part.msg("undo");
    assert!(dialog(&part).contains("closed"), "{}", dialog(&part));
    assert_eq!(drafted(&part), before);
}

#[test]
fn a_dialog_left_open_by_a_closed_tab_goes_on_from_the_unmoved_sketch() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smvalue:x=5");
    part.reopen();
    part.msg("smvalue:y=5");
    part.msg("smaccept");
    assert_eq!(points(&part), corners((15, 15), (45, 35)));
}

#[test]
fn a_click_takes_a_curve_out_and_in_again() {
    let mut part = selected_rectangle();
    part.msg("smove");
    assert!(dialog(&part).contains("picks=4"), "{}", dialog(&part));
    part.click_sketch(25.0, 30.0);
    assert!(dialog(&part).contains("picks=3"), "{}", dialog(&part));
    part.wait(600);
    part.click_sketch(25.0, 30.0);
    assert!(dialog(&part).contains("picks=4"), "{}", dialog(&part));
}

#[test]
fn a_circle_turned_about_its_own_middle_keeps_accept_greyed() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(20.0, 10.0);
    part.msg("tool:select");
    let before = drafted(&part);
    part.msg("smove");
    part.msg("smcurve:0");
    part.msg("smvalue:angle=30");
    for copy in ["smcopy:0", "smcopy:1"] {
        part.msg(copy);
        assert!(
            dialog(&part).contains("leaves the selection where it is"),
            "{copy}: {}",
            dialog(&part)
        );
        part.msg("smaccept");
        assert!(!dialog(&part).contains("closed"), "Accept is blocked");
    }
    part.msg("smcancel");
    assert_eq!(drafted(&part), before);
}

#[test]
fn a_shift_too_far_blocks_accept_with_and_without_copy() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(20.0, 10.0);
    part.msg("tool:select");
    let before = drafted(&part);
    part.msg("smove");
    part.msg("smcurve:0");
    for copy in ["smcopy:0", "smcopy:1"] {
        part.msg(copy);
        // The field itself takes no length over 1 km.
        for (far, reason) in [
            ("1e6", "goes too far away"),
            ("1e13", "Fix the values first."),
            ("1e308", "Fix the values first."),
        ] {
            part.msg(&format!("smvalue:x={far}"));
            assert!(
                dialog(&part).contains(reason),
                "{copy} {far}: {}",
                dialog(&part)
            );
            part.msg("smaccept");
            assert!(!dialog(&part).contains("closed"), "Accept is blocked");
        }
    }
    part.msg("smcancel");
    assert_eq!(drafted(&part), before);
}

/// The lengths of the lines of the sketch in hundredths of a millimeter.
fn lengths(part: &WorkspaceHarness) -> Vec<i64> {
    let sketch = sketch(part);
    let ends = sketch.entities.iter().map(|(_, entity)| entity.points());
    ends.map(|ends| {
        let at = |i: usize| sketch.point_position(ends[i]).expect("a line has two ends");
        (at(0).distance(at(1)) * 100.0).round() as i64
    })
    .collect()
}

/// Types `value` into parameter `width` through the Parameters panel.
fn set_width(part: &mut WorkspaceHarness, value: &str) {
    part.msg("editparamvalue:width");
    part.msg(&format!("paramexpr:{value}"));
    part.msg("paramcommit");
}

#[test]
fn a_parameter_changed_under_the_open_dialog_moves_on_from_its_new_value() {
    let mut part = moving_expression_line();
    let steps = drafted(&part).1;
    part.msg("smcopy:1");
    part.msg("smvalue:y=-width");
    set_width(&mut part, "50");

    assert!(dialog(&part).contains("y: -50.0"), "{}", dialog(&part));
    assert_eq!(lengths(&part), [5000, 5000], "the original and its copy");
    part.msg("smaccept");
    assert_eq!(lengths(&part), [5000, 5000]);
    assert_eq!(drafted(&part).1, steps + 1);
}

#[test]
fn a_dialog_left_open_by_a_closed_tab_follows_a_changed_parameter() {
    let mut part = moving_expression_line();
    part.msg("smcopy:1");
    part.msg("smvalue:y=-20");
    part.reopen();
    set_width(&mut part, "50");
    assert_eq!(lengths(&part), [5000, 5000], "the original and its copy");
    part.msg("smaccept");
    assert_eq!(lengths(&part), [5000, 5000]);
}

#[test]
fn a_typed_scale_scales_the_selection_about_its_middle() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smvalue:scale=2");
    part.msg("smaccept");
    assert_eq!(points(&part), corners((-5, 0), (55, 40)));
}

#[test]
fn a_scale_of_zero_blocks_accept() {
    let mut part = selected_rectangle();
    part.msg("smove");
    part.msg("smvalue:scale=0");
    assert!(
        dialog(&part).contains(r#"blocker=Some("Fix the values first.")"#),
        "{}",
        dialog(&part)
    );
    assert_eq!(points(&part), corners((10, 10), (40, 30)));
}

#[test]
fn a_dimension_with_an_expression_refuses_the_scale_by_name() {
    let mut part = moving_expression_line();
    part.msg("smvalue:scale=2");
    let shown = dialog(&part);
    assert!(
        shown.contains("blocker=Some(\"Distance")
            && shown.contains("follows an expression. Cancel and type"),
        "{shown}"
    );
    part.msg("smaccept");
    assert!(!dialog(&part).contains("closed"), "Accept is blocked");
}

#[test]
fn a_scaled_copy_leaves_the_expression_with_the_original() {
    let mut part = moving_expression_line();
    part.msg("smcopy:1");
    part.msg("smvalue:y=-20");
    part.msg("smvalue:scale=2");
    part.msg("smaccept");
    assert_eq!(
        points(&part),
        [(-500, -1000), (1000, 1000), (4000, 1000), (5500, -1000)]
    );
    assert_eq!(drafted(&part).0.expressions.len(), 1);
}

#[test]
fn a_scaled_copy_follows_a_changed_parameter_too() {
    let mut part = moving_expression_line();
    part.msg("smcopy:1");
    part.msg("smvalue:y=-20");
    part.msg("smvalue:scale=2");
    set_width(&mut part, "50");
    assert_eq!(lengths(&part), [5000, 10000], "the original and its copy");
    part.msg("smaccept");
    assert_eq!(lengths(&part), [5000, 10000]);
}

#[test]
fn a_scale_too_large_or_too_small_blocks_accept_with_and_without_copy() {
    let mut part = selected_rectangle();
    let before = points(&part);
    part.msg("smove");
    for copy in ["smcopy:0", "smcopy:1"] {
        part.msg(copy);
        for (scale, reason) in [("1e308", "beyond 1 km"), ("1e-9", "would collapse Line 1")] {
            part.msg(&format!("smvalue:scale={scale}"));
            assert!(
                dialog(&part).contains(reason),
                "{copy}, {scale}: {}",
                dialog(&part)
            );
            part.msg("smaccept");
            assert!(!dialog(&part).contains("closed"), "Accept is blocked");
            assert_eq!(points(&part), before);
        }
    }
}

#[test]
fn a_scaled_copy_left_open_by_a_closed_tab_follows_a_changed_parameter() {
    let mut part = moving_expression_line();
    part.msg("smcopy:1");
    part.msg("smvalue:y=-20");
    part.msg("smvalue:scale=2");
    part.reopen();
    set_width(&mut part, "50");
    part.msg("smaccept");
    assert_eq!(lengths(&part), [5000, 10000], "the original and its copy");
}
