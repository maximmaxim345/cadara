#![cfg(not(target_arch = "wasm32"))]

use design_tools::{
    commands::sketch_edit::{self as wire, Edit},
    part_edit, sketch_edit, PlanError,
};
use modeling_module::{
    operation::{
        sketch::{Point2D, SketchChange, SketchEntity, ORIGIN},
        sketch_commit::solve_edit,
        sketch_polygon::{polygon_part, PolygonFit, PolygonPart, SketchPolygon},
        ModelingChange,
    },
    persistent_data::{ModelingTransaction, PersistentData},
    ModelingModule,
};
use module::DataSection;
use project::{Change, ChangeBuilder, Project};
use serde_json::{json, Value};
use std::f64::consts::PI;
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1);
const POLYGON: Uuid = Uuid::from_u128(2);
const FITS: [(&str, PolygonFit); 2] = [
    ("inscribed", PolygonFit::Inscribed),
    ("circumscribed", PolygonFit::Circumscribed),
];

fn plan(
    part: &PersistentData,
    seed: Uuid,
    mut args: Value,
) -> Result<(Vec<ModelingTransaction>, Value), PlanError> {
    if args["action"] != "create" {
        args["sketch"] = json!({"ref":"profile"});
    }
    let mut edit: Edit = serde_json::from_value(args).unwrap();
    if !edit.resolve(|name| (name == "profile").then_some(PROFILE)) {
        return Err(PlanError::Invalid);
    }
    let model = part.build();
    let planned = sketch_edit::plan(part, &model, &edit, seed)?;
    if matches!(edit, Edit::RegularPolygon { .. }) {
        assert_eq!(planned, sketch_edit::plan(part, &model, &edit, seed)?);
        assert_eq!(planned.1, seed);
        assert_eq!(planned.2["object"], json!(seed));
        assert_eq!(planned.2["solver"]["dof"], 0);
    }
    Ok((planned.0, planned.2))
}

fn apply(part: &mut PersistentData, seed: Uuid, args: Value) -> Value {
    let (writes, report) = plan(part, seed, args).unwrap();
    for tx in writes {
        part.apply(tx);
    }
    report
}

fn sketch() -> Value {
    json!({"action":"create","name":"Profile","plane":"xy"})
}

fn part() -> PersistentData {
    let mut part = PersistentData::default();
    apply(&mut part, PROFILE, sketch());
    part
}

fn feature(part: &mut PersistentData, args: Value) -> Uuid {
    let edit = serde_json::from_value(args).unwrap();
    let (writes, id, _) = part_edit::plan(part, &part.build(), &edit, Uuid::new_v4()).unwrap();
    for tx in writes {
        part.apply(tx);
    }
    id
}

fn polygon(sides: u32, fit: &str) -> Value {
    json!({"action":"regular_polygon","x_mm":0,"y_mm":0,"radius_mm":10,"sides":sides,"fit":fit})
}

fn check(
    part: &PersistentData,
    report: &Value,
    fit: PolygonFit,
    sides: u32,
    center: Point2D,
    radius: f64,
) {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let read = sketch_edit::inspect(part, &model, PROFILE, 0).unwrap();
    assert_eq!(read["solver"]["state"], "fully_constrained");
    assert_eq!(read["solver"]["dof"], 0);
    assert_eq!(read["diagnostics"]["dof_without_fixes"], 0);
    assert_eq!(read["diagnostics"]["fix_constraints"]["count"], 0);
    let s = &model.sketches[0].1;
    let center_id = polygon_part(POLYGON, PolygonPart::Center);
    let circle_id = polygon_part(POLYGON, PolygonPart::Circle);
    assert_eq!(report["center"], json!(center_id));
    assert_eq!(report["circle"], json!(circle_id));
    assert_eq!(
        s.polygon(POLYGON),
        Some(&SketchPolygon {
            center: center_id,
            sides,
            fit
        })
    );
    assert_eq!(s.construction, [circle_id]);
    assert!(s.points.iter().all(|(_, p)| !p.fixed));
    assert_eq!(s.points.len(), sides as usize + 1);
    assert_eq!(s.entities.len(), sides as usize + 1);
    assert_eq!(s.constraints.len(), 4);
    assert!(s.point_position(center_id).unwrap().distance(center) < 1e-6);
    let Some(SketchEntity::Circle {
        center: own_center,
        radius: r,
    }) = s.entity(circle_id)
    else {
        panic!("Missing construction circle");
    };
    assert_eq!(own_center, center_id);
    assert!((r - radius).abs() < 1e-6);
    let half = PI / f64::from(sides);
    let (corner_radius, turn) = match fit {
        PolygonFit::Inscribed => (radius, 0.),
        PolygonFit::Circumscribed => (radius / half.cos(), -half),
    };
    for k in 0..sides {
        let start = polygon_part(POLYGON, PolygonPart::Corner(k));
        let end = polygon_part(POLYGON, PolygonPart::Corner((k + 1) % sides));
        let line = polygon_part(POLYGON, PolygonPart::Side(k));
        assert_eq!(report["corners"][k as usize], json!(start));
        assert_eq!(report["lines"][k as usize], json!(line));
        assert_eq!(s.entity(line), Some(SketchEntity::Line { start, end }));
        let (sin, cos) = (turn + 2. * f64::from(k) * half).sin_cos();
        let expected = Point2D::new(
            center.x + corner_radius * cos,
            center.y + corner_radius * sin,
        );
        let actual = s.point_position(start).unwrap();
        assert!(
            actual.distance(expected) < 1e-6,
            "corner {k}: {actual:?} vs {expected:?}"
        );
    }
}

#[test]
fn parameters_move_and_resize_both_fits_and_their_extrusions() {
    for (name, fit) in FITS {
        let mut part = part();
        let span = feature(
            &mut part,
            json!({"action":"add_parameter","name":"span","expression":"4 cm"}),
        );
        let report = apply(
            &mut part,
            POLYGON,
            json!({
                "action":"regular_polygon","sides":5,"fit":name,
                "x_mm":"-span / 2","y_mm":"span + 1 mm","radius_mm":"span / 4 + 1 mm"
            }),
        );
        feature(
            &mut part,
            json!({"action":"extrude","mode":"new_body","depth_mm":5,"name":"Prism","sketch":PROFILE}),
        );
        for size in [40., 60.] {
            if size == 60. {
                feature(
                    &mut part,
                    json!({"action":"edit_parameter","parameter":span,"expression":"60 mm"}),
                );
            }
            let center = Point2D::new(-size / 2., size + 1.);
            let radius = size / 4. + 1.;
            check(&part, &report, fit, 5, center, radius);
            let model = part.build();
            let solid = model.shape.measures().unwrap();
            let area = match fit {
                PolygonFit::Inscribed => 2.5 * radius * radius * (2. * PI / 5.).sin(),
                PolygonFit::Circumscribed => 5. * radius * radius * (PI / 5.).tan(),
            };
            assert!((solid.volume - area * 5.).abs() < 1e-5);
            assert!((solid.center[0] - center.x).abs() < 1e-6);
            assert!((solid.center[1] - center.y).abs() < 1e-6);
            let read = sketch_edit::inspect(&part, &model, PROFILE, 0).unwrap();
            assert_eq!(read["diagnostics"]["formula_dimensions"], 3);
            for (key, value) in [
                ("x_constraint", -center.x),
                ("y_constraint", center.y),
                ("radius_constraint", radius * 2.),
            ] {
                let row = read["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["id"] == report[key])
                    .unwrap();
                assert_eq!(row["value"], value);
                assert_eq!(row["driven"], false);
                assert_eq!(row["diameter"], key == "radius_constraint");
                assert!(row["expression"].as_str().unwrap().contains("span"));
            }
        }
    }
}

#[test]
fn the_diameter_resizes_the_polygon_and_only_the_orientation_holds_its_turn() {
    for (sides, name, fit) in [
        (3, "circumscribed", PolygonFit::Circumscribed),
        (32, "inscribed", PolygonFit::Inscribed),
    ] {
        let mut part = part();
        let report = apply(&mut part, POLYGON, polygon(sides, name));
        check(&part, &report, fit, sides, Point2D::default(), 10.);
        apply(
            &mut part,
            Uuid::new_v4(),
            json!({
                "action":"dimension","constraint":report["radius_constraint"],"value":32,"unit":"mm"
            }),
        );
        check(&part, &report, fit, sides, Point2D::default(), 16.);
        let free = apply(
            &mut part,
            Uuid::new_v4(),
            json!({
                "action":"remove_constraint","constraint":report["orientation_constraint"]
            }),
        );
        assert_eq!(free["solver"]["dof"], 1);
    }
}

#[test]
fn signed_center_edits_keep_the_same_size_and_turn_across_both_axes() {
    for (name, fit) in FITS {
        let mut part = part();
        let report = apply(&mut part, POLYGON, polygon(5, name));
        for (axis, offset, x, y) in [
            ("x_constraint", -12., -12., 0.),
            ("y_constraint", 8., -12., 8.),
            ("x_constraint", 26., 26., 8.),
            ("y_constraint", -8., 26., -8.),
            ("x_constraint", 0., 0., -8.),
            ("y_constraint", 0., 0., 0.),
        ] {
            let moved = apply(
                &mut part,
                Uuid::new_v4(),
                json!({
                    "action":"set_coordinate","constraint":report[axis],"offset_mm":offset,
                }),
            );
            assert_eq!(moved["object"], report[axis]);
            check(&part, &report, fit, 5, Point2D::new(x, y), 10.);
        }
    }
}

#[test]
fn an_axis_alignment_on_a_generated_corner_is_not_a_center_coordinate() {
    let mut part = part();
    let report = apply(&mut part, POLYGON, polygon(6, "inscribed"));
    apply(
        &mut part,
        Uuid::new_v4(),
        json!({
            "action":"remove_constraint","constraint":report["orientation_constraint"]
        }),
    );
    let alignment = apply(
        &mut part,
        Uuid::new_v4(),
        json!({
            "action":"constrain",
            "relation":{"kind":"horizontal_points","a":report["corners"][3],"b":ORIGIN}
        }),
    );
    assert_eq!(alignment["solver"]["dof"], 0);
    let offset = json!({
        "action":"set_coordinate","constraint":alignment["object"],"offset_mm":2
    });
    assert!(matches!(
        plan(&part, Uuid::new_v4(), offset),
        Err(PlanError::Input(_))
    ));
}

#[test]
fn the_native_side_count_edit_keeps_the_other_dimensions_and_remaining_ids() {
    for (name, fit) in FITS {
        let mut part = part();
        let report = apply(&mut part, POLYGON, polygon(8, name));
        let model = part.build();
        let sketch = &model.sketches[0].1;
        let edit = SketchChange::SetPolygon {
            id: POLYGON,
            polygon: SketchPolygon {
                sides: 5,
                ..*sketch.polygon(POLYGON).unwrap()
            },
        };
        for change in solve_edit(sketch, None, vec![edit], true).unwrap() {
            part.apply(ModelingTransaction::Edit {
                step_id: PROFILE,
                change: ModelingChange::Sketch(change),
            });
        }
        check(&part, &report, fit, 5, Point2D::default(), 10.);
    }
}

#[test]
fn both_fits_work_at_the_limits_of_the_radius_and_side_count() {
    for (name, fit) in FITS {
        for (sides, radius) in [(3, 500_000.), (32, 0.001)] {
            let mut part = part();
            let mut args = polygon(sides, name);
            args["radius_mm"] = json!(radius);
            let report = apply(&mut part, POLYGON, args);
            check(&part, &report, fit, sides, Point2D::default(), radius);
        }
    }
}

#[test]
fn invalid_sizes_and_outlying_generated_corners_are_refused() {
    let part = part();
    for (key, value) in [
        ("sides", json!(2)),
        ("sides", json!(33)),
        ("radius_mm", json!(0)),
        ("radius_mm", json!("1 mm - 1 mm")),
        ("radius_mm", json!("2 deg")),
        ("radius_mm", json!("1 / 0")),
        ("radius_mm", json!("501 m")),
        ("x_mm", json!(999_999)),
        // Only corner 1 of this triangle crosses the coordinate limit.
        ("y_mm", json!(999_999)),
    ] {
        let mut args = polygon(3, "circumscribed");
        args[key] = value;
        assert!(plan(&part, POLYGON, args.clone()).is_err(), "{args}");
        args["sketch"] = json!(PROFILE);
        let edit = serde_json::from_value(args).unwrap();
        assert!(sketch_edit::profile_changes(&edit, POLYGON).is_err());
    }
    for radius in [f64::NEG_INFINITY, f64::NAN, f64::INFINITY] {
        let edit = Edit::RegularPolygon {
            sketch: wire::Target::Id(PROFILE),
            x_mm: wire::Coordinate::Millimeters(0.),
            y_mm: wire::Coordinate::Millimeters(0.),
            radius_mm: wire::Length::Millimeters(radius),
            sides: 5,
            fit: wire::PolygonFit::Inscribed,
        };
        assert!(!edit.valid());
        assert!(sketch_edit::profile_changes(&edit, POLYGON).is_err());
    }
}

#[test]
fn creating_a_polygon_cannot_replace_geometry_at_its_generated_ids() {
    let mut part = part();
    let corner = polygon_part(POLYGON, PolygonPart::Corner(3));
    apply(&mut part, corner, json!({"action":"point","xy_mm":[4,5]}));
    assert_eq!(
        plan(&part, POLYGON, polygon(6, "inscribed")),
        Err(PlanError::Invalid)
    );
    assert_eq!(
        part.build().sketches[0].1.point_position(corner),
        Some(Point2D::new(4., 5.))
    );
}

#[test]
fn undo_redo_and_reopen_keep_the_native_polygon_and_its_constraints_together() {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut changes, "/Prism".try_into().unwrap())
        .primary;
    for tx in plan(&PersistentData::default(), PROFILE, sketch())
        .unwrap()
        .0
    {
        changes.push(Change::new_transaction::<ModelingModule>(data, tx));
    }
    project.apply_changes(changes, &reg).unwrap();
    let read = |p: &Project| {
        p.create_view(&reg)
            .unwrap()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .clone()
    };
    let before = read(&project);
    let mut args = polygon(6, "circumscribed");
    let (writes, report) = plan(&before, POLYGON, args.clone()).unwrap();
    args["sketch"] = json!(PROFILE);
    let edit = serde_json::from_value(args).unwrap();
    let expected: Vec<_> = sketch_edit::profile_changes(&edit, POLYGON)
        .unwrap()
        .into_iter()
        .map(|change| ModelingTransaction::Edit {
            step_id: PROFILE,
            change: ModelingChange::Sketch(change),
        })
        .collect();
    assert_eq!(expected.len(), 9);
    assert!(writes.starts_with(&expected));
    let mut changes = ChangeBuilder::from(&project.create_view(&reg).unwrap());
    for tx in writes {
        changes.push(Change::new_transaction::<ModelingModule>(data, tx));
    }
    project.apply_changes(changes, &reg).unwrap();
    let after = read(&project);
    project.undo();
    assert_eq!(read(&project), before);
    project.redo();
    assert_eq!(read(&project), after);
    let reopened = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(read(&reopened), after);
    check(
        &read(&reopened),
        &report,
        PolygonFit::Circumscribed,
        6,
        Point2D::default(),
        10.,
    );
}
