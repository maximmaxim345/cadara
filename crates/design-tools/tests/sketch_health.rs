#![cfg(not(target_arch = "wasm32"))]

use design_tools::{commands::PAGE_SIZE, health::sketches, part_edit, sketch_edit, PlanError};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::Input,
    operation::{
        sketch::{
            DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint as Constraint,
            SketchEntity as Entity, SketchPlane, SketchPoint, ORIGIN, Y_AXIS,
        },
        sketch_pattern::{PatternKind, PatternRow, PatternValue, SketchPattern},
        sketch_spline::{arm_changes, SplinePoint},
        ModelingChange, ModelingOperation, Operation,
    },
    persistent_data::{Create, ModelingTransaction as Tx, PersistentData},
    session_data::Rollback,
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1000);
const A: Uuid = Uuid::from_u128(1);
const B: Uuid = Uuid::from_u128(2);
const CURVE: Uuid = Uuid::from_u128(3);
const LENGTH: Uuid = Uuid::from_u128(4);

fn add(part: &mut PersistentData, id: Uuid, sketch: Sketch) {
    part.apply(Tx::Create(Create {
        id,
        name: "private step name".into(),
        operation: ModelingOperation::Sketch(sketch),
        folder: None,
        part_number: None,
        joins_touching: true,
        before: None,
    }));
}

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
        constraints: vec![(LENGTH, length(5.))],
        ..Sketch::default()
    }
}

fn formula(part: &mut PersistentData) {
    part.apply(Tx::SetExpression {
        step_id: PROFILE,
        input: Input::Dimension(LENGTH),
        expression: Some(Expression::new("private_span", Units::default())),
        settled: None,
    });
}

fn report(part: &PersistentData) -> Value {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    sketches(part, &model).unwrap()
}

fn rectangle(part: &mut PersistentData, width: Value) {
    add(part, PROFILE, Sketch::default());
    let edit = serde_json::from_value(json!({
        "action":"rectangle", "sketch":PROFILE, "anchor":"center", "xy_mm":[0., 0.],
        "width_mm":width, "height_mm":10.
    }))
    .unwrap();
    let (changes, _, _) = sketch_edit::plan(part, &part.build(), &edit, A).unwrap();
    for change in changes {
        part.apply(change);
    }
}

fn extrude(part: &mut PersistentData) {
    let edit = serde_json::from_value(json!({
        "action":"extrude","mode":"new_body","depth_mm":3,"name":"Body","sketch":PROFILE
    }))
    .unwrap();
    let (changes, _, _) =
        part_edit::plan(part, &part.build(), &edit, Uuid::from_u128(2000)).unwrap();
    for change in changes {
        part.apply(change);
    }
}

#[test]
fn a_parameter_driven_rectangle_stays_fully_constrained_when_resized() {
    let mut part = PersistentData::default();
    let mut span = Parameter::new("private_span", "40 mm");
    part.apply(Tx::SetParameter(span.clone()));
    rectangle(&mut part, json!("private_span"));
    let before = part.build();
    let summary = sketches(&part, &before).unwrap();
    assert_eq!(
        summary["items"],
        json!([{
            "step":PROFILE, "state":"fully_constrained", "dof":0, "dof_without_fixes":0,
            "anchors":0, "fixes":0, "formula_dimensions":1, "driving_dimensions":2, "hints":[]
        }])
    );

    span.expression = Expression::new("55 mm", Units::default());
    part.apply(Tx::SetParameter(span));
    let after = part.build();
    assert_ne!(before.sketches[0].1.points, after.sketches[0].1.points);
    assert_eq!(sketches(&part, &after).unwrap(), summary);
}

#[test]
fn the_probe_uses_evaluated_dimensions_and_ignores_driven_ones() {
    let mut part = PersistentData::default();
    let mut sketch = line();
    // The stored 8 mm cannot fit between the two held points. Only the
    // resolved parameter value of 5 mm makes this sketch consistent.
    sketch.constraints[0].1 = length(8.);
    sketch.points[0].1.fixed = true;
    sketch
        .constraints
        .push((Uuid::from_u128(5), Constraint::Fix { geometry: B }));
    let reference = Uuid::from_u128(6);
    sketch.constraints.push((reference, length(5.)));
    sketch.driven.push(reference);
    add(&mut part, PROFILE, sketch);
    part.apply(Tx::SetParameter(Parameter {
        id: Uuid::from_u128(7),
        name: "private_span".into(),
        expression: Expression::new("5 mm", Units::default()),
    }));
    formula(&mut part);
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert_eq!(model.sketches[0].1.constraints[0].1, length(5.));
    let before = model.sketches.clone();
    let summary = sketches(&part, &model).unwrap();
    assert_eq!(
        summary,
        json!({
            "total":1, "omitted":0, "counts":{"fully_constrained":1},
            "items":[{
                "step":PROFILE, "state":"fully_constrained", "dof":0, "dof_without_fixes":3,
                "anchors":1, "fixes":1, "formula_dimensions":1, "driving_dimensions":1,
                "hints":["replace_fixes_with_dimensions_or_relations"]
            }]
        })
    );
    let full = sketch_edit::inspect(&part, &model, PROFILE, 0).unwrap();
    assert_eq!(
        summary["items"][0]["dof_without_fixes"],
        full["diagnostics"]["dof_without_fixes"]
    );
    assert_eq!(before, model.sketches);
}

#[test]
fn the_release_probe_preserves_a_projected_edge_and_skips_the_extrude_step() {
    let mut part = PersistentData::default();
    let base = Sketch {
        points: vec![(A, point(0., false))],
        entities: vec![(
            CURVE,
            Entity::Circle {
                center: A,
                radius: 5.,
            },
        )],
        ..Sketch::default()
    };
    add(&mut part, PROFILE, base);
    extrude(&mut part);
    let next = Uuid::from_u128(100);
    add(
        &mut part,
        next,
        Sketch {
            points: vec![(B, point(8., true))],
            ..Sketch::default()
        },
    );
    let edge = part
        .build()
        .projectable(next)
        .into_iter()
        .find(|edge| matches!(edge.curve, Some(Entity::Circle { .. })))
        .unwrap();
    part.apply(Tx::Edit {
        step_id: next,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: edge.id,
            entity: edge.entity,
        }),
    });
    let summary = report(&part);
    assert_eq!(summary["total"], 2);
    assert_eq!(
        summary["counts"],
        json!({"under_constrained":1, "fully_constrained":1})
    );
    let rows = &summary["items"];
    assert_eq!(rows[0]["step"], json!(PROFILE));
    assert_eq!(rows[0]["dof"], 3);
    assert_eq!(rows[0]["dof_without_fixes"], 3);
    assert_eq!(rows[0]["hints"], json!(["add_dimensions_or_relations"]));
    assert_eq!(rows[1]["step"], json!(next));
    assert_eq!(rows[1]["anchors"], 1);
    assert_eq!(rows[1]["dof"], 0);
    assert_eq!(rows[1]["dof_without_fixes"], 2);
}

#[test]
fn an_edge_seen_end_on_is_valid_until_a_relation_needs_its_line() {
    let mut part = PersistentData::default();
    rectangle(&mut part, json!(20.));
    extrude(&mut part);
    let next = Uuid::from_u128(100);
    add(&mut part, next, line());
    let edge = part
        .build()
        .projectable(next)
        .into_iter()
        .find(|e| {
            matches!(e.curve, Some(Entity::Line { .. }))
                && (e.points[0].1.x - e.points[1].1.x).abs() < 1e-8
        })
        .expect("the block has a side parallel to Y");
    let edit = |change| Tx::Edit {
        step_id: next,
        change: ModelingChange::Sketch(change),
    };
    part.apply(edit(SketchChange::AddEntity {
        id: edge.id,
        entity: edge.entity.clone(),
    }));
    let plane = SketchPlane::World(Plane::XZ);
    part.apply(edit(SketchChange::SetBase(plane.clone())));
    add(
        &mut part,
        Uuid::from_u128(101),
        Sketch {
            plane,
            entities: vec![(edge.id, edge.entity)],
            ..Sketch::default()
        },
    );
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, sketch) = built.sketches.iter().find(|(id, _)| *id == next).unwrap();
    assert!(matches!(
        sketch.entity(edge.id),
        Some(Entity::Projected { .. })
    ));
    assert_eq!(sketch.points.len(), 2);
    let summary = sketches(&part, &built).unwrap();
    assert_eq!(summary["items"][1]["state"], "under_constrained");
    assert_eq!(summary["items"][1]["dof"], 3);
    assert_eq!(summary["items"][2]["state"], "empty");
    assert_eq!(summary["items"][2]["dof"], Value::Null);

    part.apply(edit(SketchChange::AddConstraint {
        id: Uuid::from_u128(5),
        constraint: Constraint::Horizontal { line: edge.id },
    }));
    let summary = report(&part);
    assert_unknown(&summary["items"][1]);
}

#[test]
fn a_projected_vertex_still_needs_its_fixed_point() {
    let mut part = PersistentData::default();
    rectangle(&mut part, json!(20.));
    extrude(&mut part);
    let next = Uuid::from_u128(100);
    add(&mut part, next, Sketch::default());
    let vertex = part
        .build()
        .projectable(next)
        .into_iter()
        .find(|p| p.entity.projected_vertex(p.id).is_some())
        .expect("the block has a named vertex");
    part.apply(Tx::Edit {
        step_id: next,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: vertex.id,
            entity: vertex.entity,
        }),
    });
    let mut built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let summary = sketches(&part, &built).unwrap();
    let row = &summary["items"][1];
    assert_eq!(row["anchors"], 0);
    assert_eq!(row["dof"], 0);
    assert_eq!(row["dof_without_fixes"], 0);

    let (_, sketch) = built
        .sketches
        .iter_mut()
        .find(|(id, _)| *id == next)
        .unwrap();
    sketch.points.clear();
    assert_unknown(&sketches(&part, &built).unwrap()["items"][1]);
}

#[test]
fn a_failed_driving_formula_keeps_the_repair_rows_but_has_no_rank() {
    let mut part = PersistentData::default();
    let mut sketch = line();
    sketch.constraints.extend([
        (Uuid::from_u128(5), Constraint::Horizontal { line: CURVE }),
        (
            Uuid::from_u128(6),
            Constraint::Coincident { a: A, b: ORIGIN },
        ),
    ]);
    add(&mut part, PROFILE, sketch);
    let other = Uuid::from_u128(1001);
    add(&mut part, other, line());
    formula(&mut part);
    let failed = part.build();
    assert!(failed.errors.iter().any(|e| e.step == PROFILE));
    let summary = sketches(&part, &failed).unwrap();
    assert_eq!(summary["items"][0]["state"], "failed");
    assert_eq!(summary["items"][0]["dof"], Value::Null);
    let detail = sketch_edit::inspect(&part, &failed, PROFILE, 0).unwrap();
    assert_eq!(detail["resolved"], true);
    assert_eq!(detail["items"][3]["id"], json!(LENGTH));
    assert_eq!(detail["items"][3]["expression"], "private_span");
    assert_eq!(detail["items"][3]["references"], json!([A, B]));
    assert_eq!(detail.get("solver"), Some(&Value::Null));
    assert_eq!(detail.get("diagnostics"), Some(&Value::Null));
    assert_eq!(detail["items"][0]["free"], Value::Null);
    assert_eq!(detail["items"][2]["defined"], Value::Null);
    assert_eq!(
        sketch_edit::inspect(&part, &failed, other, 0).unwrap()["solver"]["dof"],
        3
    );

    // A valid expression can still give an unusable distance.
    let mut span = Parameter::new("private_span", "0 mm");
    part.apply(Tx::SetParameter(span.clone()));
    let out_of_range = part.build();
    assert!(out_of_range.errors.iter().any(|e| e.step == PROFILE));
    let detail = sketch_edit::inspect(&part, &out_of_range, PROFILE, 0).unwrap();
    assert_eq!(detail["resolved"], true);
    assert_eq!(detail.get("solver"), Some(&Value::Null));
    assert_eq!(detail.get("diagnostics"), Some(&Value::Null));

    span.expression = Expression::new("8 mm", Units::default());
    part.apply(Tx::SetParameter(span));
    let repaired = part.build();
    assert!(repaired.errors.is_empty(), "{:?}", repaired.errors);
    let detail = sketch_edit::inspect(&part, &repaired, PROFILE, 0).unwrap();
    assert_eq!(detail["items"][3]["value"], 8.);
    assert_eq!(detail["solver"]["state"], "fully_constrained");
    assert_eq!(detail["solver"]["dof"], 0);
    assert_eq!(detail["diagnostics"]["dof_without_fixes"], 0);
}

#[test]
fn a_failed_build_can_leave_geometry_and_an_unbuilt_sketch_has_no_rank() {
    let mut part = PersistentData::default();
    add(&mut part, PROFILE, line());
    formula(&mut part);
    let plane = Uuid::from_u128(101);
    add(
        &mut part,
        plane,
        Sketch {
            plane: SketchPlane::Datum(Uuid::from_u128(999)),
            ..line()
        },
    );
    let skipped = Uuid::from_u128(102);
    add(&mut part, skipped, line());
    part.apply(Tx::Suppress {
        step_id: skipped,
        suppressed: true,
    });
    let empty = Uuid::from_u128(103);
    add(&mut part, empty, Sketch::default());
    add(&mut part, Uuid::from_u128(104), line());
    let model = part.build_until(Rollback::After(empty));
    assert!(model.errors.iter().any(|e| e.step == PROFILE));
    assert!(model.sketches.iter().any(|(id, _)| *id == PROFILE));
    assert!(!model.sketches.iter().any(|(id, _)| *id == plane));
    let summary = sketches(&part, &model).unwrap();
    assert!(!summary.to_string().contains("private"));
    assert_eq!(
        summary["counts"],
        json!({"failed":2,"suppressed":1,"empty":1,"unresolved":1})
    );
    assert_eq!(summary["items"][0]["formula_dimensions"], 1);
    for (row, state) in summary["items"].as_array().unwrap().iter().zip([
        "failed",
        "failed",
        "suppressed",
        "empty",
        "unresolved",
    ]) {
        assert_eq!(row["state"], state);
        assert!(row["dof"].is_null() && row["dof_without_fixes"].is_null());
        assert!(!row["hints"].as_array().unwrap().is_empty());
    }
}

#[test]
fn a_spare_fix_needs_no_advice_and_conflicts_are_not_classified_as_zero() {
    let mut part = PersistentData::default();
    let mut sketch = line();
    sketch.constraints.extend([
        (Uuid::from_u128(5), Constraint::Horizontal { line: CURVE }),
        (
            Uuid::from_u128(6),
            Constraint::Coincident { a: A, b: ORIGIN },
        ),
        (Uuid::from_u128(7), Constraint::Fix { geometry: B }),
    ]);
    add(&mut part, PROFILE, sketch.clone());
    sketch.constraints.push((Uuid::from_u128(8), length(5.)));
    add(&mut part, Uuid::from_u128(101), sketch);
    let mut conflict = line();
    conflict.points[0].1.fixed = true;
    conflict.points[1].1.fixed = true;
    conflict.constraints[0].1 = length(8.);
    add(&mut part, Uuid::from_u128(102), conflict);
    let summary = report(&part);
    let rows = &summary["items"];
    assert_eq!(rows[0]["fixes"], 1);
    assert_eq!(rows[0]["dof_without_fixes"], 0);
    assert_eq!(rows[0]["hints"], json!([]));
    assert_eq!(rows[1]["state"], "redundant");
    assert_eq!(rows[2]["state"], "inconsistent");
    for i in [1, 2] {
        assert!(rows[i]["dof"].is_null() && rows[i]["dof_without_fixes"].is_null());
    }
}

fn assert_unknown(row: &Value) {
    assert_eq!(row["state"], "unknown");
    assert_eq!(row.get("dof"), Some(&Value::Null));
    assert_eq!(row.get("dof_without_fixes"), Some(&Value::Null));
    assert_eq!(row["hints"], json!(["check_sketch_inputs"]));
}

#[test]
fn a_horizontal_relation_requires_a_line_even_if_nothing_can_move() {
    let mut part = PersistentData::default();
    let mut sketch = line();
    for (_, p) in &mut sketch.points {
        p.fixed = true;
    }
    sketch.constraints = vec![(LENGTH, Constraint::Horizontal { line: A })];
    add(&mut part, PROFILE, sketch.clone());

    sketch.constraints[0].1 = Constraint::Horizontal { line: CURVE };
    add(&mut part, Uuid::from_u128(1001), sketch.clone());

    sketch.entities[0].1 = Entity::Circle {
        center: A,
        radius: 5.,
    };
    sketch.constraints.push((
        Uuid::from_u128(5),
        Constraint::Radius {
            entity: CURVE,
            value: 5.,
        },
    ));
    add(&mut part, Uuid::from_u128(1002), sketch);
    let summary = report(&part);
    let rows = &summary["items"];
    assert_unknown(&rows[0]);
    assert_eq!(rows[1]["state"], "fully_constrained");
    assert_eq!(rows[1]["dof"], 0);
    assert_unknown(&rows[2]);
    assert_eq!(
        summary["counts"],
        json!({"unknown":2,"fully_constrained":1})
    );
}

#[test]
fn an_ignored_relation_stays_visible_for_repair_without_a_solver_result() {
    let bad = Uuid::from_u128(5);
    let sketch = Sketch {
        points: vec![(A, point(0., true))],
        entities: vec![(
            CURVE,
            Entity::Circle {
                center: A,
                radius: 5.,
            },
        )],
        constraints: vec![
            (
                LENGTH,
                Constraint::Radius {
                    entity: CURVE,
                    value: 5.,
                },
            ),
            (bad, Constraint::Horizontal { line: CURVE }),
        ],
        ..Sketch::default()
    };
    let mut part = PersistentData::default();
    add(&mut part, PROFILE, sketch);
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert_unknown(&sketches(&part, &model).unwrap()["items"][0]);
    let detail = sketch_edit::inspect(&part, &model, PROFILE, 0).unwrap();
    assert_eq!(detail["resolved"], true);
    assert_eq!(detail["items"][3]["id"], json!(bad));
    assert_eq!(detail["items"][3]["relation"], "horizontal");
    assert_eq!(detail["items"][3]["references"], json!([CURVE]));
    assert_eq!(detail.get("solver"), Some(&Value::Null));
    assert_eq!(detail.get("diagnostics"), Some(&Value::Null));
    assert_eq!(detail["items"][0]["free"], Value::Null);
    assert_eq!(detail["items"][1]["defined"], Value::Null);
    assert_eq!(detail["items"][3]["conflicting"], Value::Null);

    let offset = serde_json::from_value(json!({
        "action":"offset", "sketch":PROFILE, "offset_mm":1.
    }))
    .unwrap();
    let seed = Uuid::from_u128(6);
    assert!(matches!(
        sketch_edit::plan(&part, &model, &offset, seed),
        Err(PlanError::Design(_))
    ));

    let remove = serde_json::from_value(json!({
        "action":"remove_constraint", "sketch":PROFILE, "constraint":bad
    }))
    .unwrap();
    let (changes, _, receipt) = sketch_edit::plan(&part, &model, &remove, seed).unwrap();
    assert_eq!(receipt["solver"]["state"], "fully_constrained");
    assert_eq!(receipt["solver"]["dof"], 0);
    for change in changes {
        part.apply(change);
    }
    let repaired = sketch_edit::inspect(&part, &part.build(), PROFILE, 0).unwrap();
    assert_eq!(repaired["solver"], receipt["solver"]);
    assert_eq!(repaired["items"].as_array().unwrap().len(), 3);
    assert_eq!(report(&part)["items"][0]["dof"], 0);
}

fn mirrored_spline(mixed_ids: bool) -> (Sketch, Uuid, Uuid) {
    let mut sketch = Sketch::default();
    let spline = Uuid::from_u128(0x5b);
    let mirror = Uuid::from_u128(0x77);
    let mut through = Vec::new();
    for (n, (x, y)) in (1..).zip([(0., 0.), (10., 8.), (22., 5.), (30., 12.), (41., 0.)]) {
        let id = Uuid::from_u128(n);
        sketch.points.push((
            id,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
        through.push(SplinePoint::new(id));
    }
    sketch.entities.push((
        spline,
        Entity::Spline {
            through,
            closed: false,
        },
    ));
    let (arm, changes) = arm_changes(&sketch, spline, 2, Point2D::new(27., 3.), || {
        Uuid::from_u128(31)
    })
    .unwrap();
    for change in changes {
        sketch.apply_change(change);
    }
    sketch.apply_change(SketchChange::SetSplineHandle {
        entity: spline,
        point: Uuid::from_u128(3),
        handle: Some(arm),
        back: Some(9.),
    });
    let pattern = SketchPattern {
        sources: vec![spline],
        kind: PatternKind::Mirror { axis: Y_AXIS },
        mixed_ids,
    };
    let copy = pattern.copy_id(mirror, arm, 1);
    sketch.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern,
    });
    (sketch, arm, copy)
}

#[test]
fn a_mirrored_spline_arm_can_be_measured_but_has_no_independent_driving_length() {
    let dimension = Uuid::from_u128(40);
    for mixed_ids in [false, true] {
        let (sketch, source, copy) = mirrored_spline(mixed_ids);
        let mut part = PersistentData::default();
        for (step, arm, driven) in [(100, copy, false), (101, source, false), (102, copy, true)] {
            let mut s = sketch.clone();
            let length = Constraint::ArmLength { arm, value: 9. };
            assert!(length.measured(&s).is_some());
            // A normal sketch edit cleans up dimensions on copied arms.
            // Simulate an existing project that still contains one.
            s.constraints.push((dimension, length));
            if driven {
                s.driven.push(dimension);
            }
            add(&mut part, Uuid::from_u128(step), s);
        }
        let model = part.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        let summary = sketches(&part, &model).unwrap();
        let rows = &summary["items"];
        assert_unknown(&rows[0]);
        let detail = |step| sketch_edit::inspect(&part, &model, Uuid::from_u128(step), 0).unwrap();
        let broken = detail(100);
        assert_eq!(broken.get("solver"), Some(&Value::Null));
        assert_eq!(
            broken["items"].as_array().unwrap().last().unwrap()["references"],
            json!([copy])
        );

        assert_eq!(rows[1]["state"], "under_constrained");
        assert_eq!(rows[2]["state"], "under_constrained");
        assert_eq!(rows[1]["dof"].as_u64().unwrap() + 1, rows[2]["dof"]);
        assert_eq!(detail(101)["solver"]["dof"], rows[1]["dof"]);
        let measured = detail(102);
        assert_eq!(measured["solver"]["dof"], rows[2]["dof"]);
        assert_eq!(measured["diagnostics"]["driven_dimensions"], 1);
    }
}

#[test]
fn image_limits_do_not_apply_to_detailed_inspection_or_edits() {
    let mut part = PersistentData::default();
    let sketch = Sketch {
        points: (1..=1025_u32)
            .map(|i| {
                (
                    Uuid::from_u128(i.into()),
                    point(1_000_000. + f64::from(i), false),
                )
            })
            .collect(),
        ..Sketch::default()
    };
    add(&mut part, PROFILE, sketch);
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let last = sketch_edit::inspect(&part, &model, PROFILE, 1024).unwrap();
    assert_eq!(last["solver"]["dof"], 2050);
    assert_eq!(last["items"][0]["free"], true);
    let offset = serde_json::from_value(json!({
        "action":"offset", "sketch":PROFILE, "offset_mm":1.
    }))
    .unwrap();
    let (_, _, receipt) = sketch_edit::plan(&part, &model, &offset, Uuid::from_u128(2000)).unwrap();
    assert_eq!(receipt["solver"], last["solver"]);
}

#[test]
fn only_dimensions_can_be_driven() {
    let mut part = PersistentData::default();
    let mut sketch = line();
    for (_, p) in &mut sketch.points {
        p.fixed = true;
    }
    let horizontal = Uuid::from_u128(5);
    sketch
        .constraints
        .push((horizontal, Constraint::Horizontal { line: CURVE }));
    sketch.driven = vec![horizontal];
    add(&mut part, PROFILE, sketch.clone());

    // A driven point ID would also silence the Fix made from its anchor.
    sketch.driven = vec![A];
    add(&mut part, Uuid::from_u128(1001), sketch);
    let summary = report(&part);
    assert_unknown(&summary["items"][0]);
    assert_unknown(&summary["items"][1]);
}

#[test]
fn unresolved_references_nonfinite_coordinates_and_ambiguous_builds_cannot_pass() {
    let mut part = PersistentData::default();
    let mut broken = line();
    broken.constraints.push((
        Uuid::from_u128(5),
        Constraint::Fix {
            geometry: Uuid::from_u128(999),
        },
    ));
    add(&mut part, PROFILE, broken);
    add(&mut part, Uuid::from_u128(1001), line());
    let mut wrong_kind = line();
    wrong_kind.constraints[0].1 = Constraint::Radius {
        entity: CURVE,
        value: 5.,
    };
    wrong_kind.points[0].1.fixed = true;
    wrong_kind.points[1].1.fixed = true;
    add(&mut part, Uuid::from_u128(1002), wrong_kind);
    let mut model = part.build();
    model.sketches[1].1.points[0].1.pos.x = f64::NAN;
    let summary = sketches(&part, &model).unwrap();
    assert_eq!(summary["counts"], json!({"unknown":3}));
    model.sketches.push(model.sketches[0].clone());
    assert_eq!(sketches(&part, &model), Err(PlanError::Invalid));
}

#[test]
fn per_sketch_and_total_limits_apply_before_the_two_probes() {
    let mut part = PersistentData::default();
    let points = |count: u32| Sketch {
        points: (1..=count)
            .map(|i| (Uuid::from_u128(i.into()), point(i.into(), i == 1)))
            .collect(),
        ..Sketch::default()
    };
    add(&mut part, PROFILE, points(257));
    for id in 1..=6 {
        add(&mut part, Uuid::from_u128(id), points(128));
    }
    let summary = report(&part);
    assert_eq!(summary["total"], 7);
    assert_eq!(summary["omitted"], 3);
    assert_eq!(summary["counts"], json!({"under_constrained":4}));
    for row in summary["items"].as_array().unwrap() {
        assert_eq!(row["dof"], 254);
        assert_eq!(row["dof_without_fixes"], 256);
    }
}

#[test]
fn the_result_reports_every_omission_including_sketches_past_the_page() {
    let mut part = PersistentData::default();
    assert_eq!(
        report(&part),
        json!({"total":0, "omitted":0, "counts":{}, "items":[]})
    );
    for id in 1..=PAGE_SIZE + 2 {
        add(&mut part, Uuid::from_u128(id as u128), line());
    }
    let summary = report(&part);
    assert_eq!(summary["total"], PAGE_SIZE + 2);
    assert_eq!(summary["omitted"], 2);
    assert_eq!(summary["items"].as_array().unwrap().len(), PAGE_SIZE);
    assert_eq!(summary["counts"]["under_constrained"], PAGE_SIZE);
}

#[test]
fn releasing_a_line_rejects_the_previous_build() {
    let mut part = PersistentData::default();
    let mut held = line();
    let fix = Uuid::from_u128(5);
    held.constraints
        .push((fix, Constraint::Fix { geometry: CURVE }));
    add(&mut part, PROFILE, held);
    let before = part.build();
    assert_eq!(sketches(&part, &before).unwrap()["items"][0]["dof"], 0);
    part.apply(Tx::Edit {
        step_id: PROFILE,
        change: ModelingChange::Sketch(SketchChange::DeleteConstraint { id: fix }),
    });
    assert_eq!(report(&part)["items"][0]["dof"], 3);
    assert_eq!(sketches(&part, &before), Err(PlanError::Stale));
}

#[test]
fn even_a_fully_constrained_profile_can_have_a_build_warning() {
    let mut part = PersistentData::default();
    let mut crossing = Sketch::default();
    for (i, (x, y)) in [(0., 0.), (5., 5.), (5., 0.), (0., 5.)]
        .into_iter()
        .enumerate()
    {
        let start = Uuid::from_u128(i as u128 + 1);
        let end = Uuid::from_u128((i as u128 + 1) % 4 + 1);
        crossing.points.push((
            start,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: true,
            },
        ));
        crossing
            .entities
            .push((Uuid::from_u128(i as u128 + 10), Entity::Line { start, end }));
    }
    add(&mut part, PROFILE, crossing);
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert!(model.warnings.iter().any(|w| w.step == PROFILE));
    let summary = sketches(&part, &model).unwrap();
    let item = &summary["items"][0];
    assert_eq!(item["state"], "fully_constrained");
    assert_eq!(
        item["hints"],
        json!([
            "replace_fixes_with_dimensions_or_relations",
            "review_build_warnings"
        ])
    );
}

#[test]
fn the_limit_also_applies_to_copies_added_by_a_formula_in_the_build() {
    let pattern = Uuid::from_u128(5);
    let mut sketch = line();
    sketch.apply_change(SketchChange::SetPattern {
        id: pattern,
        pattern: SketchPattern::new(
            vec![CURVE],
            PatternKind::Linear {
                first: PatternRow {
                    direction: Y_AXIS,
                    count: 2,
                    spacing: 10.,
                },
                second: None,
            },
        ),
    });
    let mut part = PersistentData::default();
    add(&mut part, PROFILE, sketch);
    let mut copies = Parameter::new("copies", "3");
    part.apply(Tx::SetParameter(copies.clone()));
    part.apply(Tx::SetExpression {
        step_id: PROFILE,
        input: Input::SketchPattern {
            pattern,
            value: PatternValue::Count,
        },
        expression: Some(Expression::new("copies", Units::default())),
        settled: None,
    });
    let small = report(&part);
    assert_eq!(small["items"][0]["dof"], 3);
    assert_eq!(small["items"][0]["formula_dimensions"], 0);

    copies.expression = Expression::new("100", Units::default());
    part.apply(Tx::SetParameter(copies));
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert_eq!(model.sketches[0].1.entities.len(), 100);
    assert_eq!(
        sketches(&part, &model).unwrap(),
        json!({"total":1,"omitted":1,"counts":{},"items":[]})
    );
}
