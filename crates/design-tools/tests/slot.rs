#![cfg(not(target_arch = "wasm32"))]

use design_tools::{
    commands::sketch_edit::{Coordinate, Edit, Length, Target},
    part_edit, sketch_edit, PlanError,
};
use modeling_module::{
    operation::{
        sketch::{Point2D, SketchEntity},
        ModelingChange,
    },
    persistent_data::{ModelingTransaction, PersistentData},
};
use module::DataSection;
use serde_json::{json, Value};
use std::f64::consts::PI;
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1);
const FIRST: Uuid = Uuid::from_u128(2);

fn edit(part: &mut PersistentData, seed: Uuid, mut args: Value) -> Value {
    if args["action"] != "create" {
        args["sketch"] = json!({"ref":"profile"});
    }
    let mut edit: Edit = serde_json::from_value(args).unwrap();
    assert!(edit.resolve(|name| (name == "profile").then_some(PROFILE)));
    let model = part.build();
    let plan = || sketch_edit::plan(part, &model, &edit, seed).unwrap();
    let (writes, object, report) = plan();
    if matches!(edit, Edit::Slot { .. }) {
        assert_eq!(plan().0, writes);
        assert_eq!(object, FIRST);
        assert_eq!(report["object"], json!(FIRST));
        assert_eq!(report["center"], json!(FIRST));
        assert_eq!(
            report["solver"]["state"], "fully_constrained",
            "{edit:?} {report}"
        );
        assert_eq!(report["solver"]["dof"], 0);
    }
    for tx in writes {
        part.apply(tx);
    }
    report
}

fn profile() -> PersistentData {
    let mut part = PersistentData::default();
    edit(
        &mut part,
        PROFILE,
        json!({"action":"create","name":"Slot","plane":"xy"}),
    );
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

fn check_slot(
    part: &PersistentData,
    report: &Value,
    [x, y]: [f64; 2],
    [end_x, end_y]: [f64; 2],
    width: f64,
) -> Value {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let sketch = &model.sketches[0].1;
    let second: Uuid = serde_json::from_value(report["second_center"].clone()).unwrap();
    let [a, b, c, d]: [Uuid; 4] = serde_json::from_value(report["points"].clone()).unwrap();
    let lines: [Uuid; 2] = serde_json::from_value(report["lines"].clone()).unwrap();
    let arcs: [Uuid; 2] = serde_json::from_value(report["arcs"].clone()).unwrap();
    assert_eq!(sketch.points.len(), 6);
    assert_eq!(sketch.entities.len(), 4);
    let first_pos = Point2D::new(x, y);
    let second_pos = Point2D::new(end_x, end_y);
    let spacing = first_pos.distance(second_pos);
    let radius = width / 2.;
    let dx = (y - end_y) * radius / spacing;
    let dy = (end_x - x) * radius / spacing;
    for (id, expected) in [
        (FIRST, first_pos),
        (second, second_pos),
        (a, Point2D::new(x + dx, y + dy)),
        (b, Point2D::new(end_x + dx, end_y + dy)),
        (c, Point2D::new(end_x - dx, end_y - dy)),
        (d, Point2D::new(x - dx, y - dy)),
    ] {
        let actual = sketch.point_position(id).unwrap();
        assert!(
            actual.distance(expected) < 1e-6,
            "{actual:?} != {expected:?}"
        );
    }
    for (line, start, end) in [(lines[0], a, b), (lines[1], c, d)] {
        assert_eq!(sketch.entity(line), Some(SketchEntity::Line { start, end }));
    }
    for (arc, center, start, end) in [(arcs[0], FIRST, a, d), (arcs[1], second, c, b)] {
        assert_eq!(
            sketch.entity(arc),
            Some(SketchEntity::Arc { center, start, end })
        );
    }
    let read = sketch_edit::inspect(part, &model, PROFILE, 0).unwrap();
    assert_eq!(read["solver"]["state"], "fully_constrained");
    assert_eq!(read["solver"]["dof"], 0);
    assert_eq!(read["diagnostics"]["dof_without_fixes"], 0);
    assert_eq!(read["diagnostics"]["anchors"]["count"], 0);
    assert_eq!(read["diagnostics"]["fix_constraints"]["count"], 0);
    let rows = read["items"].as_array().unwrap();
    for (relation, count) in [("tangent", 4), ("equal_radius", 1)] {
        assert_eq!(
            rows.iter()
                .filter(|row| row["relation"] == relation)
                .count(),
            count
        );
    }
    for (key, value) in [("width_constraint", width), ("spacing_constraint", spacing)] {
        let row = rows.iter().find(|row| row["id"] == report[key]).unwrap();
        assert_eq!(row["relation"], "distance");
        assert_eq!(row["unit"], "mm");
        assert_eq!(row["value"], value);
        assert_eq!(row["driven"], false);
    }
    read
}

#[test]
fn formulas_move_and_resize_both_caps_of_an_extruded_slot() {
    let mut part = profile();
    let span = feature(
        &mut part,
        json!({"action":"add_parameter","name":"span","expression":"4 cm"}),
    );
    let report = edit(
        &mut part,
        FIRST,
        json!({"action":"slot","x_mm":"-span / 2","y_mm":"span / 8",
               "spacing_mm":"span + 2 mm","width_mm":"span / 4"}),
    );
    feature(
        &mut part,
        json!({"action":"extrude","mode":"new_body","depth_mm":5,"name":"Pad","sketch":PROFILE}),
    );
    for size in [40., 60.] {
        if size == 60. {
            feature(
                &mut part,
                json!({"action":"edit_parameter","parameter":span,"expression":"60 mm"}),
            );
        }
        let width = size / 4.;
        let first = [-size / 2., size / 8.];
        let second = [size / 2. + 2., size / 8.];
        let read = check_slot(&part, &report, first, second, width);
        assert_eq!(read["diagnostics"]["formula_dimensions"], 4);
        for (key, formula) in [
            ("spacing_constraint", "span + 2 mm"),
            ("width_constraint", "span / 4"),
        ] {
            let item = read["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == report[key])
                .unwrap();
            assert_eq!(item["expression"], formula);
        }
        let solid = part.build().shape.measures().unwrap();
        let area = width * (size + 2.) + PI * width * width / 4.;
        assert!((solid.volume - area * 5.).abs() < 1e-5);
        assert!((solid.center[0] - 1.).abs() < 1e-6);
        assert!((solid.center[1] - size / 8.).abs() < 1e-6);
    }
}

#[test]
fn a_vertical_slot_can_move_off_the_origin_and_resize_each_dimension_in_place() {
    let mut part = profile();
    let report = edit(
        &mut part,
        FIRST,
        json!({"action":"slot","x_mm":0,"y_mm":0,"spacing_mm":"1.4 cm","width_mm":"8 mm","vertical":true}),
    );
    let read = check_slot(&part, &report, [0., 0.], [0., 14.], 8.);
    assert_eq!(read["diagnostics"]["formula_dimensions"], 0);
    for (key, value) in [("x_constraint", -8), ("y_constraint", 4)] {
        edit(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"set_coordinate","constraint":report[key],"offset_mm":value}),
        );
    }
    check_slot(&part, &report, [-8., 4.], [-8., 18.], 8.);
    for (key, value, width) in [("spacing_constraint", 6, 8.), ("width_constraint", 12, 12.)] {
        edit(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"dimension","constraint":report[key],"value":value,"unit":"mm"}),
        );
        check_slot(&part, &report, [-8., 4.], [-8., 10.], width);
    }
}

#[test]
fn invalid_dimensions_and_out_of_bounds_cap_tips_are_rejected() {
    let part = profile();
    let model = part.build();
    let base =
        json!({"action":"slot","sketch":PROFILE,"x_mm":0,"y_mm":0,"spacing_mm":20,"width_mm":8});
    for (key, value) in [
        ("width_mm", json!(0.)),
        ("spacing_mm", json!(-1.)),
        ("width_mm", json!("0.0001 mm")),
        ("spacing_mm", json!("1 cm - 10 mm")),
        ("width_mm", json!("10 deg")),
        ("spacing_mm", json!("1001 m")),
        ("width_mm", json!("missing")),
        ("x_mm", json!(-999_999.)),
        ("x_mm", json!(999_980.)),
        ("y_mm", json!(999_999.)),
    ] {
        let mut args = base.clone();
        args[key] = value;
        let edit = serde_json::from_value(args.clone()).unwrap();
        assert!(
            sketch_edit::plan(&part, &model, &edit, FIRST).is_err(),
            "{args}"
        );
        assert!(
            sketch_edit::profile_changes(&edit, FIRST).is_err(),
            "{args}"
        );
    }
    for invalid in [f64::NEG_INFINITY, f64::NAN, f64::INFINITY] {
        let edit = Edit::Slot {
            sketch: Target::Id(PROFILE),
            x_mm: Coordinate::Millimeters(0.),
            y_mm: Coordinate::Millimeters(0.),
            spacing_mm: Length::Millimeters(invalid),
            width_mm: Length::Millimeters(5.),
            vertical: false,
        };
        assert!(!edit.valid());
    }
}

#[test]
fn existing_points_keep_their_ids_and_freedom_even_on_a_new_wall() {
    let mut part = profile();
    let model = part.build();
    let slot = serde_json::from_value(json!({
        "action":"slot","sketch":PROFILE,"x_mm":0,"y_mm":0,
        "spacing_mm":20,"width_mm":8,
    }))
    .unwrap();
    let (_, _, report) = sketch_edit::plan(&part, &model, &slot, FIRST).unwrap();
    let conflict = serde_json::from_value(report["arcs"][1].clone()).unwrap();
    edit(&mut part, conflict, json!({"action":"point","xy_mm":[3,4]}));
    let built = part.build();
    assert!(sketch_edit::plan(&part, &built, &slot, FIRST).is_err());
    let (writes, _, report) = sketch_edit::plan(&part, &built, &slot, Uuid::new_v4()).unwrap();
    assert_eq!(report["solver"]["dof"], 2);
    for tx in writes {
        part.apply(tx);
    }
    let built = part.build();
    let read = sketch_edit::inspect(&part, &built, PROFILE, 0).unwrap();
    assert_eq!(read["diagnostics"]["free_points"]["ids"], json!([conflict]));
    let sketch = &built.sketches[0].1;
    assert_eq!(sketch.entities.len(), 4);
    assert_eq!(sketch.point_position(conflict), Some(Point2D::new(3., 4.)));
}

#[test]
fn slots_at_the_dimension_limits_keep_distinct_cap_centers_and_wall_ends() {
    for (spacing, width) in [
        (0.001, 0.001),
        (0.001, 100.),
        (100., 0.001),
        (500_000., 0.001),
        (500_000., 1_000_000.),
    ] {
        let mut part = profile();
        let report = edit(
            &mut part,
            FIRST,
            json!({"action":"slot","x_mm":0,"y_mm":0,"spacing_mm":spacing,"width_mm":width}),
        );
        check_slot(&part, &report, [0., 0.], [spacing, 0.], width);
    }
}

#[test]
fn the_solver_must_hold_every_tangency_even_if_the_cap_spacing_is_tiny() {
    let part = profile();
    let edit = serde_json::from_value(json!({
        "action":"slot","sketch":PROFILE,"x_mm":0,"y_mm":0,
        "spacing_mm":0.001,"width_mm":1_000_000,
    }))
    .unwrap();
    assert!(matches!(
        sketch_edit::plan(&part, &part.build(), &edit, FIRST),
        Err(PlanError::Design(_))
    ));
}

#[test]
fn rebuilding_a_literal_slot_recovers_the_planned_geometry_in_order() {
    let part = profile();
    for vertical in [false, true] {
        let slot = serde_json::from_value(json!({
            "action":"slot","sketch":PROFILE,"x_mm":0,"y_mm":-5,
            "spacing_mm":20,"width_mm":8,"vertical":vertical,
        }))
        .unwrap();
        let geometry = sketch_edit::profile_changes(&slot, FIRST).unwrap();
        let recovered: Vec<_> = geometry
            .into_iter()
            .map(|change| ModelingTransaction::Edit {
                step_id: PROFILE,
                change: ModelingChange::Sketch(change),
            })
            .collect();
        let (writes, _, _) = sketch_edit::plan(&part, &part.build(), &slot, FIRST).unwrap();
        assert_eq!(writes, recovered);
    }
}
