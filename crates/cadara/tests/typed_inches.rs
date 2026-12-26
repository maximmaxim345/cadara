//! A field of a Part shows its value rounded, so a value box left, Esc, refused text and a unit
//! switch keep the size itself and not what the shown text reads as (`docs/specs/ux-core.md` 2.4.1).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::number::Number;
use modeling_module::operation::sketch::{Sketch, SketchConstraint};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// Units with a length their fields round.
const ROUNDED: [(&str, f64); 2] = [("mm", 10.123_45), ("in", 10.0)];

fn drafted(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref();
    draft.expect("a dialog is open").item.operation.clone()
}

fn depth(part: &WorkspaceHarness) -> f64 {
    Number::Depth.get(&drafted(part)).expect("an Extrude")
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
    match drafted(part) {
        ModelingOperation::Sketch(sketch) => sketch,
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// The sketch of a 20 x 10 mm rectangle, open in a Part in inches.
fn rectangle() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 10.0);
    part.msg("done");
    part.msg("units:in");
    part
}

/// The rectangle extruded by `size`, its dialog open in `unit`.
fn extruded(size: f64, unit: &str) -> WorkspaceHarness {
    let mut part = rectangle();
    part.msg("units:mm");
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:depth={size}"));
    part.msg("accept");
    part.msg(&format!("units:{unit}"));
    part.msg("edit:1");
    part
}

#[track_caller]
fn assert_size(now: f64, size: f64, when: &str) {
    assert!((now - size).abs() < 1e-9, "{now} from {size} {when}");
}

/// Types into the field `id` in the ways that end at the value it had, `held`.
#[track_caller]
fn field_keeps(part: &mut WorkspaceHarness, id: &str, held: impl Fn(&WorkspaceHarness) -> f64) {
    let size = held(part);
    let texts = part.ui_field_texts();
    let field = part.ui_field(id).expect("the dialog shows the field");
    let index = part.ui_fields().iter().position(|f| *f == field);
    let shown = texts[index.unwrap()].clone();

    part.ui_click(field.center());
    part.ui_type("0.2");
    assert!((held(part) - size).abs() > 1e-3);
    part.ui_key("Escape");
    assert_size(held(part), size, "after Esc");

    part.ui_click(field.center());
    part.ui_type(&shown);
    assert_size(held(part), size, "with the shown text typed again");
    part.ui_key("Enter");
    assert_size(held(part), size, "after Enter");
}

#[test]
fn a_value_box_opened_and_left_keeps_the_depth() {
    for (unit, size) in ROUNDED {
        for (typed, key) in [("", "Escape"), ("", "Enter"), ("7", "Escape")] {
            let mut part = extruded(size, unit);
            part.ui_msg("valuebox");
            part.ui_type(typed);
            part.ui_key(key);
            let when = format!("in {unit} after {typed:?} and {key}");
            assert_size(depth(&part), size, &when);
            part.msg("accept");
            part.msg("edit:1");
            assert_size(depth(&part), size, &when);
        }
    }
}

#[test]
fn a_dialog_field_left_keeps_the_depth() {
    for (unit, size) in ROUNDED {
        let mut part = extruded(size, unit);
        field_keeps(&mut part, "step-number-Depth", depth);
    }
}

#[test]
fn refused_text_and_esc_after_it_keep_the_depth() {
    for (unit, size) in ROUNDED {
        let mut part = extruded(size, unit);
        part.ui_msg("valuebox");
        part.ui_type("1 +");
        assert_size(depth(&part), size, "while the text is refused");
        part.ui_key("Escape");
        assert_size(depth(&part), size, "after Esc");
        part.msg("accept");
        part.msg("edit:1");
        assert_size(depth(&part), size, "after Accept");
    }
}

#[test]
fn esc_after_another_change_since_typing_started_keeps_the_depth() {
    for (unit, size) in ROUNDED {
        let mut part = extruded(size, unit);
        part.ui_msg("valuebox");
        part.ui_type("7");
        part.msg("emode:newbody");
        part.ui_key("Escape");
        assert_size(depth(&part), size, unit);
    }
}

#[test]
fn a_box_left_open_during_a_switch_of_units_keeps_the_depth() {
    for escaped in [false, true] {
        let mut part = extruded(10.0, "in");
        part.ui_msg("valuebox");
        if escaped {
            part.ui_key("Escape");
        }
        part.msg("units:mm");
        part.ui_key("Enter");
        part.msg("accept");
        part.msg("edit:1");
        assert_size(depth(&part), 10.0, "after the switch");
    }
}

/// The values of the length dimensions of the open sketch.
fn dimensions(part: &WorkspaceHarness) -> Vec<f64> {
    let sketch = sketch(part);
    let value = |constraint: &SketchConstraint| match constraint {
        SketchConstraint::Distance { value, .. }
        | SketchConstraint::PointLineDistance { value, .. }
        | SketchConstraint::Radius { value, .. } => Some(*value),
        _ => None,
    };
    let constraints = sketch.constraints.iter();
    constraints.filter_map(|(_, c)| value(c)).collect()
}

/// Places a dimension on the right side of the rectangle, its field open.
fn dimension_height(part: &mut WorkspaceHarness) {
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 5.0);
    part.click_sketch(26.0, 5.0);
}

#[test]
fn a_new_dimension_taken_as_measured_keeps_the_sketch_as_drawn() {
    let mut part = rectangle();
    let drawn = sketch(&part).points;
    dimension_height(&mut part);
    part.msg("dimcommit");
    assert_eq!(dimensions(&part), [10.0]);
    for ((_, was), (_, is)) in drawn.iter().zip(&sketch(&part).points) {
        assert!((was.pos.x - is.pos.x).hypot(was.pos.y - is.pos.y) < 1e-9);
    }
}

#[test]
fn a_driven_dimension_that_drives_again_keeps_its_length() {
    let mut part = rectangle();
    dimension_height(&mut part);
    part.msg("dimcommit");
    part.click_sketch(0.0, 5.0);
    part.click_sketch(-6.0, 5.0);
    part.msg("escape");
    let driven = sketch(&part).driven[0];
    part.msg("selcon:5");
    part.msg("delcon");
    assert!(sketch(&part).is_driven(driven));
    let value = part.ui_text("(0.3937 in)").expect("the value shows");
    part.ui_click(value.center());
    part.ui_key("Enter");
    assert!(!sketch(&part).is_driven(driven));
    assert_eq!(dimensions(&part), [10.0]);
}

#[test]
fn a_fillet_field_left_keeps_the_radius() {
    let mut part = rectangle();
    part.msg("units:mm");
    part.msg("sfillet:fillet");
    part.click_sketch(20.0, 10.0);
    part.msg("value:2");
    part.msg("units:in");
    let radius = |part: &WorkspaceHarness| dimensions(part)[0];
    field_keeps(&mut part, "fillet-number-Radius", radius);
}

#[test]
fn an_offset_field_left_keeps_the_distance() {
    let mut part = rectangle();
    part.msg("units:mm");
    part.msg("spattern:offset");
    part.click_sketch(20.0, 5.0);
    part.msg("value:2");
    part.msg("units:in");
    let distance = |part: &WorkspaceHarness| match &sketch(part).patterns[0].1.kind {
        modeling_module::operation::sketch_pattern::PatternKind::Offset { distance, .. } => {
            *distance
        }
        other => panic!("expected an offset, got {other:?}"),
    };
    field_keeps(&mut part, "pattern-number-Distance", distance);
}

#[test]
fn a_minus_typed_first_is_no_error_and_moves_no_button() {
    // Without a click the keys go into the box at the arrow.
    for clicked in [true, false] {
        let mut part = extruded(10.0, "mm");
        let field = part
            .ui_field("step-number-Depth")
            .expect("the dialog shows the depth");
        let accept = part.ui_text("Accept");
        assert!(accept.is_some());
        if clicked {
            part.ui_click(field.center());
        }
        for key in ["-", "3"] {
            part.ui_type(key);
            let hint = |text: &str| text.starts_with("Depth: ");
            assert!(!part.ui_texts().iter().any(|(text, _)| hint(text)), "{key}");
            assert_eq!(part.ui_text("Accept"), accept, "after {key}");
        }
        assert_size(depth(&part), -3.0, "typed");
    }
}
