//! The transactions a copy in another project is made of give the part they were written from
//! (`docs/specs/copy-to-project.md`), whatever its fields hold.

#[path = "common/filled.rs"]
mod filled;

use filled::{filled, variants_of};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Step};
use modeling_module::ModelingModule;
use module::DataSection;
use project::WritesState;
use serde_json::{json, Value};

/// How often a kind is filled, with other options, flags and nested variants each time.
const ROUNDS: u64 = 40;

fn assert_written(data: &PersistentData) {
    let mut made = PersistentData::default();
    for transaction in ModelingModule::writes(data) {
        made.apply(transaction);
    }
    assert_eq!(made, *data);
}

/// The part holding `step`, as a file would hold it.
fn part_of(mut step: Step) -> PersistentData {
    // `settle` clears it before anything is written.
    step.merged = false;
    let mut data = serde_json::to_value(PersistentData::default()).expect("a part is JSON");
    data["steps"] = json!([step]);
    serde_json::from_value(data).expect("a part with one step reads")
}

fn with_expression(data: &PersistentData, number: Number, text: &str) -> Option<PersistentData> {
    let mut data = data.clone();
    data.apply(ModelingTransaction::SetExpression {
        step_id: data.steps()[0].id,
        input: Input::Number(number),
        expression: Some(Expression {
            text: text.into(),
            units: Units::default(),
        }),
        settled: None,
    });
    (!data.steps()[0].expressions.is_empty()).then_some(data)
}

/// Checks the only step of `data` with `text` typed for `number`, also once each value typing it
/// changed was put back, such as the mode of an extrude.
fn typed_is_written(data: &PersistentData, number: Number, text: &str) {
    let Some(typed) = with_expression(data, number, text) else {
        return;
    };
    assert_written(&typed);
    let step = &typed.steps()[0];
    for change in step.operation.changes_to(&data.steps()[0].operation) {
        let mut put_back = typed.clone();
        put_back.apply(ModelingTransaction::Edit {
            step_id: step.id,
            change,
        });
        assert_written(&put_back);
    }
}

fn steps_are_written(kind: &str) {
    let numbers: Vec<Number> = variants_of::<Number>("Number")
        .into_iter()
        .filter_map(|number| filled(0, "Number", number))
        .collect();
    let mut checked = 0;
    for round in 0..ROUNDS {
        let Some(mut step) = filled::<Step>(round, "ModelingOperation", kind) else {
            continue;
        };
        // What is typed has to fit the step, so it is typed below.
        step.expressions.clear();
        let mut data = part_of(step);
        assert_written(&data);
        data.apply(ModelingTransaction::SetParameter(Parameter::new("w", "7")));
        for number in &numbers {
            typed_is_written(&data, *number, "7");
            typed_is_written(&data, *number, "3 + 4");
            // Only what reads a parameter pins the mode of an extrude or drops a hole's screw.
            typed_is_written(&data, *number, "w");
        }
        checked += 1;
    }
    assert!(checked > 0, "no {kind} was filled");
}

/// Sketches whose first `name` is a `variant`.
fn sketches_are_written(name: &str, variant: &str) {
    let mut checked = 0;
    for round in 0..ROUNDS {
        let sketch = filled::<Sketch>(round, name, variant);
        let step = filled::<Step>(round, "ModelingOperation", "Sketch");
        let (Some(sketch), Some(mut step)) = (sketch, step) else {
            continue;
        };
        step.operation = ModelingOperation::Sketch(sketch);
        step.expressions.clear();
        assert_written(&part_of(step));
        checked += 1;
    }
    assert!(checked > 0, "no sketch with a {variant} was filled");
}

/// A test for each variant, and one that none is missing.
macro_rules! each_kind {
    ($module:ident, $holder:ty, $name:literal, $check:expr, $($test:ident $variant:literal)*) => {
        mod $module {
            use super::*;

            $(#[test]
            fn $test() {
                $check($variant);
            })*

            #[test]
            fn each_has_a_test() {
                assert_eq!(variants_of::<$holder>($name), [$($variant),*]);
            }
        }
    };
}

each_kind! {
    steps, ModelingOperation, "ModelingOperation", steps_are_written,
    sketch "Sketch"
    extrude "Extrude"
    fillet "Fillet"
    chamfer "Chamfer"
    datum "Datum"
    hole "Hole"
    shell "Shell"
    revolve "Revolve"
    sweep "Sweep"
    loft "Loft"
    pattern "Pattern"
    move_body "Move"
    reference_image "ReferenceImage"
    import "Import"
    combine "Combine"
    coil "Coil"
    split "Split"
    gear "Gear"
    rib "Rib"
    draft "Draft"
    delete_face "DeleteFace"
    offset_face "OffsetFace"
    move_face "MoveFace"
    thicken "Thicken"
    lid "Lid"
    contour_flange "ContourFlange"
    flange "Flange"
    convert_to_sheet "ConvertToSheet"
    scale "Scale"
    thread "Thread"
}

each_kind! {
    entities, Sketch, "SketchEntity", |kind| sketches_are_written("SketchEntity", kind),
    line "Line"
    circle "Circle"
    arc "Arc"
    projected "Projected"
    curve "Curve"
    spline "Spline"
    text "Text"
    ellipse "Ellipse"
    elliptical_arc "EllipticalArc"
}

each_kind! {
    constraints, Sketch, "SketchConstraint", |kind| sketches_are_written("SketchConstraint", kind),
    coincident "Coincident"
    horizontal "Horizontal"
    vertical "Vertical"
    distance "Distance"
    point_line_distance "PointLineDistance"
    radius "Radius"
    parallel "Parallel"
    perpendicular "Perpendicular"
    angle "Angle"
    equal_length "EqualLength"
    tangent "Tangent"
    point_on_entity "PointOnEntity"
    symmetric "Symmetric"
    midpoint "Midpoint"
    midpoint_between "MidpointBetween"
    equal_radius "EqualRadius"
    concentric "Concentric"
    horizontal_points "HorizontalPoints"
    vertical_points "VerticalPoints"
    equal_distance "EqualDistance"
    collinear "Collinear"
    fix "Fix"
    arm_length "ArmLength"
}

each_kind! {
    patterns, Sketch, "PatternKind", |kind| sketches_are_written("PatternKind", kind),
    mirror "Mirror"
    linear "Linear"
    circular "Circular"
    offset "Offset"
}

/// Beside its steps: parameters, units, folders, names and materials of bodies, flat patterns.
#[test]
fn everything_beside_the_steps_is_written() {
    let mut checked = 0;
    for round in 0..ROUNDS {
        let Some(data) = filled::<PersistentData>(round, "", "") else {
            continue;
        };
        let mut data = serde_json::to_value(data).expect("a part is JSON");
        let step = &mut data["steps"][0];
        step["expressions"] = json!([]);
        step["merged"] = json!(false);
        // A folder holds steps of its part.
        data["folders"][0]["steps"] = json!([data["steps"][0]["id"]]);
        let empty = |value: &Value| *value == json!([]) || value.is_null();
        for (field, value) in data.as_object().expect("a part has fields") {
            assert!(!empty(value), "{field} is not filled");
        }
        assert_written(&serde_json::from_value(data).expect("a filled part reads"));
        checked += 1;
    }
    assert!(checked > 0, "no part was filled");
}
