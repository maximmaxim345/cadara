#![cfg(not(target_arch = "wasm32"))]

use design_tools::sketch_edit;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::Input,
    operation::{
        sketch::{
            projected_point_ids, DistanceAxis, Point2D, Sketch, SketchConstraint as Constraint,
            SketchEntity as Entity, SketchPoint, ORIGIN,
        },
        sketch_diagnostics::{sketch_diagnostics, SketchDiagnostics},
        ModelingOperation,
    },
    persistent_data::{Create, ModelingTransaction as Tx, PersistentData},
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1000);
const A: Uuid = Uuid::from_u128(1);
const B: Uuid = Uuid::from_u128(2);
const CURVE: Uuid = Uuid::from_u128(3);
const WIDTH: Uuid = Uuid::from_u128(4);

fn point(x: f64, fixed: bool) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, 0.),
        fixed,
    }
}

fn length(value: f64) -> Constraint {
    Constraint::Distance {
        a: A,
        b: B,
        axis: DistanceAxis::Aligned,
        value,
    }
}

fn line() -> Sketch {
    Sketch {
        points: vec![(A, point(0., false)), (B, point(5., false))],
        entities: vec![(CURVE, Entity::Line { start: A, end: B })],
        constraints: vec![(WIDTH, length(5.))],
        ..Sketch::default()
    }
}

fn part(sketch: Sketch) -> PersistentData {
    let mut part = PersistentData::default();
    part.apply(Tx::Create(Create {
        id: PROFILE,
        name: "Profile".into(),
        operation: ModelingOperation::Sketch(sketch),
        folder: None,
        part_number: None,
        joins_touching: true,
        before: None,
    }));
    part
}

fn read(part: &PersistentData) -> Value {
    sketch_edit::inspect(part, &part.build(), PROFILE, 0).unwrap()
}

#[test]
fn an_unlocated_length_moves_as_one_group_until_its_position_and_direction_are_defined() {
    let mut sketch = line();
    let floating = read(&part(sketch.clone()));
    let details = &floating["diagnostics"];
    assert_eq!(floating["solver"]["dof"], 3);
    assert_eq!(details["free_points"]["count"], 2);
    assert_eq!(details["free_entities"]["ids"], json!([CURVE]));
    let group = &details["motion"]["groups"][0];
    assert_eq!(group["turns"], true);
    assert_eq!(group["local_slide"], "any");
    assert_eq!(group["points"]["ids"], json!([A, B]));
    for index in 0..2 {
        assert_eq!(floating["items"][index]["motion_group"], json!(A));
    }

    let reference = Uuid::from_u128(7);
    sketch.constraints.extend([
        (Uuid::from_u128(5), Constraint::Horizontal { line: CURVE }),
        (
            Uuid::from_u128(6),
            Constraint::Coincident { a: A, b: ORIGIN },
        ),
        (reference, length(5.)),
    ]);
    sketch.driven.push(reference);
    let mut part = part(sketch);
    part.apply(Tx::SetParameter(Parameter {
        id: Uuid::from_u128(8),
        name: "width".into(),
        expression: Expression::new("8 mm", Units::default()),
    }));
    part.apply(Tx::SetExpression {
        step_id: PROFILE,
        input: Input::Dimension(WIDTH),
        expression: Some(Expression::new("width", Units::default())),
        settled: None,
    });
    let solved = read(&part);
    assert_eq!(solved["solver"]["state"], "fully_constrained");
    let details = &solved["diagnostics"];
    assert_eq!(details["relations"], 2);
    assert_eq!(details["driving_dimensions"], 1);
    assert_eq!(details["formula_dimensions"], 1);
    assert_eq!(details["driven_dimensions"], 1);
    assert_eq!(details["dof_without_fixes"], 0);
    assert_eq!(details["hints"], json!([]));
    assert_eq!(solved["items"][3]["value"], 8.);
}

#[test]
fn a_free_radius_does_not_imply_a_free_center() {
    let mut sketch = Sketch {
        points: vec![(A, point(0., true))],
        entities: vec![(
            CURVE,
            Entity::Circle {
                center: A,
                radius: 5.,
            },
        )],
        ..Sketch::default()
    };
    let report = read(&part(sketch.clone()));
    let details = &report["diagnostics"];
    assert_eq!(report["solver"]["dof"], 1);
    assert_eq!(details["dof_without_fixes"], 3);
    assert_eq!(details["anchors"]["ids"], json!([A]));
    assert_eq!(details["free_points"]["count"], 0);
    assert_eq!(details["free_entities"]["ids"], json!([CURVE]));
    assert!(details["hints"][0].as_str().unwrap().contains("radii"));

    sketch.points[0].1.fixed = false;
    let fix = Uuid::from_u128(5);
    sketch
        .constraints
        .push((fix, Constraint::Fix { geometry: CURVE }));
    let part = part(sketch);
    let model = part.build();
    let original = model.sketches.clone();
    let report = sketch_edit::inspect(&part, &model, PROFILE, 0).unwrap();
    assert_eq!(model.sketches, original);
    assert_eq!(report["solver"]["dof"], 0);
    let details = &report["diagnostics"];
    assert_eq!(details["anchors"]["count"], 0);
    assert_eq!(details["fix_constraints"]["ids"], json!([fix]));
    assert_eq!(details["driving_dimensions"], 0);
    assert_eq!(details["dof_without_fixes"], 3);
    assert!(!details["hints"].as_array().unwrap().is_empty());
}

#[test]
fn a_point_moving_on_a_circle_has_a_local_direction_only() {
    let mut sketch = line();
    sketch.points[0].1.fixed = true;
    let report = read(&part(sketch));
    assert_eq!(report["solver"]["dof"], 1);
    assert_eq!(report["diagnostics"]["free_points"]["ids"], json!([B]));
    assert!(report["items"][0].get("local_slide").is_none());
    assert_eq!(report["items"][1]["local_slide"], json!([0., 1.]));
    assert_eq!(report["diagnostics"]["motion"]["group_count"], 0);
}

#[test]
fn contradicting_anchors_and_length_name_candidates_without_claiming_freedom() {
    let mut sketch = line();
    sketch.points[0].1.fixed = true;
    sketch.points[1].1.fixed = true;
    sketch.constraints[0].1 = length(8.);
    let report = read(&part(sketch));
    assert_eq!(report["solver"]["status"], "inconsistent");
    let details = &report["diagnostics"];
    let ids = details["conflicts"]["ids"].as_array().unwrap();
    for candidate in [A, B, WIDTH] {
        assert!(ids.contains(&json!(candidate)), "{details}");
    }
    assert!(details["dof_without_fixes"].is_null());
    assert!(details["free_points"].is_null());
    assert!(details["free_entities"].is_null());
    assert!(report["items"][0]["free"].is_null());
    assert!(report["items"][2]["defined"].is_null());
    assert_eq!(report["items"][0]["conflicting"], true);
    assert_eq!(report["items"][2]["conflicting"], true);
    assert_eq!(report["items"][3]["conflicting"], true);
}

#[test]
fn an_edit_that_contradicts_fixed_points_names_them() {
    let [center, start, end] = [21, 22, 23].map(Uuid::from_u128);
    let mut sketch = line();
    let at = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: true,
    };
    // One end of the arc is nearer to its center than the other.
    let fixed = [
        (center, at(20., 0.)),
        (start, at(30., 0.)),
        (end, at(20., 9.)),
    ];
    sketch.points.extend(fixed);
    let part = part(sketch);
    let arc = json!({"action":"arc","sketch":PROFILE,"center":center,"start":start,"end":end});
    let arc = serde_json::from_value(arc).unwrap();
    let refused = sketch_edit::plan(&part, &part.build(), &arc, Uuid::from_u128(99)).unwrap_err();
    let why = refused.to_string();
    assert!(
        [start, end].iter().any(|id| why.contains(&id.to_string())),
        "{why}"
    );
}

#[test]
fn an_extra_fix_on_a_defined_point_does_not_count_as_missing_dimensions() {
    let mut sketch = line();
    sketch.constraints.extend([
        (Uuid::from_u128(5), Constraint::Horizontal { line: CURVE }),
        (
            Uuid::from_u128(6),
            Constraint::Coincident { a: A, b: ORIGIN },
        ),
        (Uuid::from_u128(7), Constraint::Fix { geometry: B }),
    ]);
    let report = read(&part(sketch.clone()));
    assert_eq!(report["solver"]["state"], "fully_constrained");
    assert_eq!(report["diagnostics"]["fix_constraints"]["count"], 1);
    assert_eq!(report["diagnostics"]["dof_without_fixes"], 0);
    assert_eq!(report["diagnostics"]["hints"], json!([]));

    sketch.constraints.push((Uuid::from_u128(8), length(5.)));
    let report = read(&part(sketch));
    assert_eq!(report["solver"]["state"], "redundant");
    assert!(report["diagnostics"]["free_entities"].is_null());
    assert!(report["diagnostics"]["dof_without_fixes"].is_null());
}

#[test]
fn releasing_user_fixes_preserves_points_added_by_projection() {
    const fn shared<T: Send + Sync>() {}
    shared::<SketchDiagnostics>();
    let stored = Sketch {
        points: vec![(A, point(10., true))],
        ..Sketch::default()
    };
    let mut resolved = stored.clone();
    let [start, end, _] = projected_point_ids(CURVE);
    resolved
        .points
        .extend([(start, point(0., true)), (end, point(5., true))]);
    resolved.entities.push((CURVE, Entity::Line { start, end }));
    let analysis = sketch_diagnostics(&stored, &resolved);
    assert_eq!(analysis.anchors, [A]);
    assert_eq!(analysis.dof_without_fixes, Some(2));
}

#[test]
fn counts_cover_every_page_and_suppressed_sketches_have_no_solver_results() {
    let sketch = Sketch {
        points: (1..=257_u32)
            .map(|i| (Uuid::from_u128(i.into()), point(i.into(), false)))
            .collect(),
        ..Sketch::default()
    };
    let mut part = part(sketch);
    let model = part.build();
    let first = sketch_edit::inspect(&part, &model, PROFILE, 0).unwrap();
    let last = sketch_edit::inspect(&part, &model, PROFILE, 256).unwrap();
    assert_eq!(first["diagnostics"], last["diagnostics"]);
    assert_eq!(first["solver"]["dof"], 514);
    let details = &first["diagnostics"];
    assert_eq!(details["free_points"]["count"], 257);
    assert_eq!(details["free_points"]["ids"].as_array().unwrap().len(), 4);
    assert!(details["motion"].is_null());
    assert_eq!(last["items"][0]["free"], true);
    part.apply(Tx::Suppress {
        step_id: PROFILE,
        suppressed: true,
    });
    let skipped = read(&part);
    assert_eq!(skipped["resolved"], false);
    assert!(skipped["solver"].is_null());
    assert!(skipped["diagnostics"].is_null());
}
