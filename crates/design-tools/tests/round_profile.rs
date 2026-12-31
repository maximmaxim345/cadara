#![cfg(not(target_arch = "wasm32"))]

use design_tools::{
    commands::sketch_edit::{Coordinate, Edit, Length, Target},
    part_edit, sketch_edit, PlanError,
};
use modeling_module::{
    operation::sketch::{Point2D, SketchEntity, ORIGIN},
    persistent_data::PersistentData,
};
use module::DataSection;
use serde_json::{json, Value};
use std::f64::consts::PI;
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1);
const CENTER: Uuid = Uuid::from_u128(2);

fn apply(part: &mut PersistentData, seed: Uuid, mut args: Value) -> Result<Value, PlanError> {
    if args["action"] != "create" {
        args["sketch"] = json!({"ref":"profile"});
    }
    let mut edit: Edit = serde_json::from_value(args).unwrap();
    if !edit.resolve(|name| match name {
        "profile" => Some(PROFILE),
        "center" => Some(CENTER),
        _ => None,
    }) {
        return Err(PlanError::Invalid);
    }
    let model = part.build();
    let plan = || sketch_edit::plan(part, &model, &edit, seed);
    let (writes, object, report) = plan()?;
    assert_eq!(report["sketch"], json!(PROFILE));
    if !matches!(edit, Edit::Create { .. }) {
        assert_eq!(report["object"], json!(object));
        assert_eq!(report["solver"]["status"], "converged");
        assert_eq!(plan()?.0, writes);
    }
    for tx in writes {
        part.apply(tx);
    }
    Ok(report)
}

fn profile() -> PersistentData {
    let mut part = PersistentData::default();
    apply(
        &mut part,
        PROFILE,
        json!({"action":"create","name":"Profile","plane":"xy"}),
    )
    .unwrap();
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

fn edit(part: &mut PersistentData, args: Value) -> Value {
    apply(part, Uuid::new_v4(), args).unwrap()
}

fn inspect(part: &PersistentData) -> Value {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let read = sketch_edit::inspect(part, &model, PROFILE, 0).unwrap();
    assert_eq!(read["solver"]["state"], "fully_constrained");
    assert_eq!(read["solver"]["dof"], 0);
    assert_eq!(read["diagnostics"]["dof_without_fixes"], 0);
    assert_eq!(read["diagnostics"]["anchors"]["count"], 0);
    assert_eq!(read["diagnostics"]["fix_constraints"]["count"], 0);
    read
}

fn item<'a>(read: &'a Value, id: &Value) -> &'a Value {
    read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == *id)
        .unwrap()
}

#[test]
fn three_formulas_move_and_resize_the_extruded_circle_on_parameter_changes() {
    let mut part = profile();
    let span = feature(
        &mut part,
        json!({"action":"add_parameter","name":"span","expression":"4 cm"}),
    );
    let result = apply(
        &mut part,
        CENTER,
        json!({"action":"round_profile","x_mm":"-span / 2","y_mm":"span - 2 cm","radius_mm":"span / 4 + 1 mm"}),
    )
    .unwrap();
    assert_eq!(result["object"], json!(CENTER));
    assert_eq!(result["center"], json!(CENTER));
    assert_eq!(result["solver"]["dof"], 0);
    let circle: Uuid = serde_json::from_value(result["circle"].clone()).unwrap();
    feature(
        &mut part,
        json!({"action":"extrude","mode":"new_body","depth_mm":5,"name":"Pin","sketch":PROFILE}),
    );

    for (x, y, radius) in [(-20., 20., 11.), (-30., 40., 16.)] {
        let model = part.build();
        let sketch = &model.sketches[0].1;
        assert_eq!(sketch.points.len(), 1);
        assert!(
            sketch
                .point_position(CENTER)
                .unwrap()
                .distance(Point2D::new(x, y))
                < 1e-6
        );
        let Some(SketchEntity::Circle {
            center,
            radius: solved,
        }) = sketch.entity(circle)
        else {
            panic!("The circle disappeared");
        };
        assert_eq!(center, CENTER);
        assert!((solved - radius).abs() < 1e-6);
        let solid = model.shape.measures().unwrap();
        assert!((solid.volume - PI * radius * radius * 5.).abs() < 1e-5);
        assert!((solid.center[0] - x).abs() < 1e-6);
        assert!((solid.center[1] - y).abs() < 1e-6);
        let read = inspect(&part);
        assert_eq!(read["diagnostics"]["formula_dimensions"], 3);
        for (key, value) in [
            ("x_constraint", -x),
            ("y_constraint", y),
            ("radius_constraint", radius * 2.),
        ] {
            let dimension = item(&read, &result[key]);
            assert_eq!(dimension["driven"], false);
            assert_eq!(dimension["diameter"], key == "radius_constraint");
            assert_eq!(dimension["value"], value);
            assert_eq!(dimension["unit"], "mm");
            assert!(dimension["expression"].as_str().unwrap().contains("span"));
        }
        if radius == 11. {
            feature(
                &mut part,
                json!({"action":"edit_parameter","parameter":span,"expression":"60 mm"}),
            );
        }
    }
}

#[test]
fn independent_axis_snaps_can_be_kept_and_changed_to_signed_distances_and_back() {
    let mut part = profile();
    let report = apply(
        &mut part,
        CENTER,
        json!({"action":"round_profile","x_mm":0,"y_mm":0,"radius_mm":"0.5 cm"}),
    )
    .unwrap();
    let read = inspect(&part);
    for (key, relation) in [
        ("x_constraint", "vertical_points"),
        ("y_constraint", "horizontal_points"),
    ] {
        let row = item(&read, &report[key]);
        assert_eq!(row["relation"], relation);
        assert_eq!(row["automatic"], true);
        assert_eq!(row["snapped"], json!(CENTER));
        assert_eq!(row["references"], json!([CENTER, ORIGIN]));
    }
    let x = &report["x_constraint"];
    let y = &report["y_constraint"];
    edit(&mut part, json!({"action":"keep","constraint":x}));
    let read = inspect(&part);
    assert_eq!(item(&read, x)["automatic"], false);
    assert_eq!(item(&read, y)["automatic"], true);
    for (id, offset, expected) in [
        (x, -7, [-7, 0]),
        (y, -4, [-7, -4]),
        (x, 6, [6, -4]),
        (y, 0, [6, 0]),
        (x, 0, [0, 0]),
    ] {
        let changed = edit(
            &mut part,
            json!({"action":"set_coordinate","constraint":id,"offset_mm":offset}),
        );
        assert_eq!(changed["object"], *id);
        let read = inspect(&part);
        let row = item(&read, id);
        assert_eq!(row["automatic"], offset == 0);
        if offset != 0 {
            assert_eq!(row["axis"], if id == x { "horizontal" } else { "vertical" });
            assert_eq!(row["value"], f64::from(offset).abs());
        }
        let pos = part.build().sketches[0].1.point_position(CENTER).unwrap();
        assert!(pos.distance(Point2D::new(expected[0].into(), expected[1].into())) < 1e-7);
        assert_eq!(item(&read, &report["circle"])["curve"]["radius_mm"], 5.);
    }
    edit(
        &mut part,
        json!({"action":"dimension","constraint":report["radius_constraint"],"value":18,"unit":"mm"}),
    );
    let read = inspect(&part);
    let circle = item(&read, &report["circle"]);
    assert!((circle["curve"]["radius_mm"].as_f64().unwrap() - 9.).abs() < 1e-6);
}

#[test]
fn resetting_a_linked_coordinate_needs_consent_and_leaves_the_radius_linked() {
    let mut part = profile();
    let bore = feature(
        &mut part,
        json!({"action":"add_parameter","name":"bore","expression":"8 mm"}),
    );
    let report = apply(
        &mut part,
        CENTER,
        json!({"action":"round_profile","x_mm":"-bore / 2","y_mm":0,"radius_mm":"bore / 2"}),
    )
    .unwrap();
    for value in [json!(0), json!("-3 mm"), json!("bore - bore")] {
        let result = apply(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"set_coordinate","constraint":report["x_constraint"],"offset_mm":value}),
        );
        assert!(matches!(result, Err(PlanError::Design(_))));
    }
    let diameter = json!({"action":"dimension","constraint":report["radius_constraint"],"value":16,"unit":"mm"});
    assert!(apply(&mut part, Uuid::new_v4(), diameter).is_err());
    let before_snap = part.build();
    edit(
        &mut part,
        json!({"action":"set_coordinate","constraint":report["x_constraint"],"offset_mm":0,"replace_expression":true}),
    );
    let after_snap = serde_json::from_value(json!({
        "action":"set_coordinate","sketch":PROFILE,"constraint":report["x_constraint"],"offset_mm":5
    }))
    .unwrap();
    assert_eq!(
        sketch_edit::plan(&part, &before_snap, &after_snap, Uuid::new_v4()),
        Err(PlanError::Stale)
    );
    edit(
        &mut part,
        json!({"action":"set_coordinate","constraint":report["y_constraint"],"offset_mm":"-bore"}),
    );
    feature(
        &mut part,
        json!({"action":"edit_parameter","parameter":bore,"expression":"10 mm"}),
    );
    let read = inspect(&part);
    assert_eq!(read["diagnostics"]["formula_dimensions"], 2);
    assert_eq!(
        item(&read, &report["x_constraint"])["relation"],
        "vertical_points"
    );
    let sketch = &part.build().sketches[0].1;
    assert!(
        sketch
            .point_position(CENTER)
            .unwrap()
            .distance(Point2D::new(0., -10.))
            < 1e-6
    );
    let circle = item(&read, &report["circle"]);
    assert!((circle["curve"]["radius_mm"].as_f64().unwrap() - 5.).abs() < 1e-6);
}

#[test]
fn invalid_sizes_and_expressions_leave_no_partial_geometry() {
    let mut part = profile();
    feature(
        &mut part,
        json!({"action":"add_parameter","name":"span","expression":"20 mm"}),
    );
    let base = json!({"action":"round_profile","x_mm":2,"y_mm":-3,"radius_mm":4});
    for (key, value) in [
        ("x_mm", json!("span - span")),
        ("y_mm", json!("unknown")),
        ("x_mm", json!("10 deg")),
        ("y_mm", json!("-1001 m")),
        ("radius_mm", json!("0 mm")),
        ("radius_mm", json!("-span")),
        ("radius_mm", json!("501 m")),
        ("radius_mm", json!("2 deg")),
        ("radius_mm", json!("1 / 0")),
    ] {
        let mut args = base.clone();
        args[key] = value;
        assert!(apply(&mut part, CENTER, args.clone()).is_err(), "{args}");
    }
    for invalid in [f64::NEG_INFINITY, f64::NAN, f64::INFINITY] {
        let edit = Edit::RoundProfile {
            sketch: Target::Id(PROFILE),
            x_mm: Coordinate::Millimeters(invalid),
            y_mm: Coordinate::Millimeters(0.),
            radius_mm: Length::Millimeters(1.),
        };
        assert!(!edit.valid());
    }
    // The supplied value fits, but its displayed diameter would be truncated.
    let mut oversized = base.clone();
    oversized["radius_mm"] = json!(format!("span{} + 1 mm", " ".repeat(1013)));
    assert_eq!(
        apply(&mut part, CENTER, oversized),
        Err(PlanError::TooLarge)
    );
    assert!(part.build().sketches[0].1.points.is_empty());
    let collision = Uuid::new_v5(&CENTER, &3_u32.to_be_bytes());
    apply(
        &mut part,
        collision,
        json!({"action":"point","xy_mm":[5,8]}),
    )
    .unwrap();
    assert!(apply(&mut part, CENTER, base).is_err());
    let model = part.build();
    assert!(model.sketches[0].1.entities.is_empty());
    assert_eq!(
        model.sketches[0].1.point_position(collision),
        Some(Point2D::new(5., 8.))
    );
}

#[test]
fn moving_the_center_preserves_the_side_of_a_linked_point() {
    let mut part = profile();
    let circle = apply(
        &mut part,
        CENTER,
        json!({"action":"round_profile","x_mm":10,"y_mm":0,"radius_mm":2}),
    )
    .unwrap();
    let mark = Uuid::new_v4();
    apply(&mut part, mark, json!({"action":"point","xy_mm":[20,0]})).unwrap();
    for relation in [
        json!({"kind":"horizontal_points","a":CENTER,"b":mark}),
        json!({"kind":"distance","a":CENTER,"b":mark,"axis":"horizontal","distance_mm":10}),
    ] {
        edit(&mut part, json!({"action":"constrain","relation":relation}));
    }

    let x = &circle["x_constraint"];
    let mut dimensioned = part.clone();
    edit(
        &mut dimensioned,
        json!({"action":"dimension","constraint":x,"value":30,"unit":"mm"}),
    );
    let reference = dimensioned.build().sketches[0]
        .1
        .point_position(mark)
        .unwrap();
    assert!(reference.distance(Point2D::new(40., 0.)) < 1e-6);
    for offset in [30., -30., -10., 0., 30., -30., 30.] {
        edit(
            &mut part,
            json!({"action":"set_coordinate","constraint":x,"offset_mm":offset}),
        );
        inspect(&part);
        let solved = &part.build().sketches[0].1;
        assert!(
            solved
                .point_position(CENTER)
                .unwrap()
                .distance(Point2D::new(offset, 0.))
                < 1e-6
        );
        let expected = Point2D::new(offset + 10., 0.);
        let actual = solved.point_position(mark).unwrap();
        assert!(
            actual.distance(expected) < 1e-6,
            "got {actual:?}, expected {expected:?}"
        );
    }
}

#[test]
fn a_coordinate_edit_keeps_an_existing_dimension_order_and_placement() {
    let mut part = profile();
    apply(&mut part, CENTER, json!({"action":"point","xy_mm":[-4,0]})).unwrap();
    edit(
        &mut part,
        json!({"action":"constrain","relation":{"kind":"horizontal_points","a":CENTER,"b":ORIGIN}}),
    );
    let width = edit(
        &mut part,
        json!({"action":"constrain","relation":{
            "kind":"distance","a":CENTER,"b":ORIGIN,"axis":"horizontal","distance_mm":4
        }}),
    );
    let id = &width["object"];
    edit(
        &mut part,
        json!({"action":"place_dimension","constraint":id,"along_mm":3,"across_mm":-5}),
    );
    edit(
        &mut part,
        json!({"action":"set_coordinate","constraint":id,"offset_mm":"0.9 cm"}),
    );
    let read = inspect(&part);
    let distance = item(&read, id);
    assert_eq!(distance["references"], json!([CENTER, ORIGIN]));
    assert_eq!(distance["label"], json!({"along_mm":3., "across_mm":-5.}));
    assert_eq!(distance["value"], 9.);
    assert_eq!(item(&read, &json!(CENTER))["xy_mm"], json!([9., 0.]));
}

#[test]
fn a_build_from_before_fix_cannot_authorize_moving_the_fixed_point() {
    let mut part = profile();
    apply(&mut part, CENTER, json!({"action":"point","xy_mm":[1,2]})).unwrap();
    let stale = part.build();
    edit(
        &mut part,
        json!({"action":"constrain","relation":{"kind":"fix","geometry":CENTER}}),
    );
    let move_point = Edit::MovePoint {
        sketch: Target::Id(PROFILE),
        point: Target::Id(CENTER),
        xy_mm: [3., 4.],
    };
    assert!(sketch_edit::plan(&part, &stale, &move_point, Uuid::new_v4()).is_err());
    let release = Edit::ReleaseFix {
        sketch: Target::Id(PROFILE),
        geometry: Target::Id(CENTER),
    };
    assert_eq!(
        sketch_edit::plan(&part, &stale, &release, Uuid::new_v4()),
        Err(PlanError::Stale)
    );
    let released = edit(&mut part, json!({"action":"release_fix","geometry":CENTER}));
    assert_eq!(released["solver"]["dof"], 2);
}

#[test]
fn an_unfixed_mark_can_move_to_the_rim_and_follow_the_diameter() {
    let mut part = profile();
    let report = apply(
        &mut part,
        CENTER,
        json!({"action":"round_profile","x_mm":0,"y_mm":0,"radius_mm":4}),
    )
    .unwrap();
    let point = edit(
        &mut part,
        json!({"action":"point","xy_mm":[2,1],"fixed":true}),
    );
    let mark = &point["object"];
    let place = json!({"action":"move_point","point":mark,"xy_mm":[4,0]});
    let release = json!({"action":"release_fix","geometry":mark});
    assert!(apply(&mut part, Uuid::new_v4(), place.clone()).is_err());
    let free = edit(&mut part, release.clone());
    assert_eq!(free["object"], *mark);
    assert_eq!(free["solver"]["dof"], 2);
    assert!(apply(&mut part, Uuid::new_v4(), release).is_err());
    let moved = edit(&mut part, place);
    assert_eq!(moved["object"], *mark);
    for relation in [
        json!({"kind":"horizontal_points","a":{"ref":"center"},"b":mark}),
        json!({"kind":"point_on_entity","point":mark,"entity":report["circle"]}),
    ] {
        edit(&mut part, json!({"action":"constrain","relation":relation}));
    }
    let before = inspect(&part);
    assert_eq!(item(&before, mark)["fixed"], false);
    edit(
        &mut part,
        json!({"action":"dimension","constraint":report["radius_constraint"],"value":10,"unit":"mm"}),
    );
    let after = inspect(&part);
    let at = &item(&after, mark)["xy_mm"];
    assert!((at[0].as_f64().unwrap() - 5.).abs() < 1e-6);
    assert!(at[1].as_f64().unwrap().abs() < 1e-6);
}

#[test]
fn releasing_a_curve_fix_requires_the_curve_and_a_move_preserves_other_constraints() {
    let mut part = profile();
    apply(&mut part, CENTER, json!({"action":"point","xy_mm":[1,0]})).unwrap();
    let center = json!({"ref":"center"});
    let circle = edit(
        &mut part,
        json!({"action":"circle","center":center,"radius_mm":1}),
    );
    let curve = &circle["object"];
    edit(
        &mut part,
        json!({"action":"constrain","relation":{"kind":"fix","geometry":curve}}),
    );
    for args in [
        json!({"action":"release_fix","geometry":center}),
        json!({"action":"move_point","point":center,"xy_mm":[1,4]}),
        json!({"action":"release_fix","geometry":ORIGIN}),
        json!({"action":"move_point","point":ORIGIN,"xy_mm":[1,4]}),
        json!({"action":"move_point","point":Uuid::new_v4(),"xy_mm":[1,4]}),
    ] {
        assert!(
            apply(&mut part, Uuid::new_v4(), args.clone()).is_err(),
            "{args}"
        );
    }
    let released = edit(&mut part, json!({"action":"release_fix","geometry":curve}));
    assert_eq!(released["object"], *curve);
    let line = edit(
        &mut part,
        json!({"action":"constrain","relation":{"kind":"horizontal_points","a":center,"b":ORIGIN}}),
    );
    let before = part.clone();
    for xy in [[1, 0], [4, 2]] {
        let args = json!({"action":"move_point","point":center,"xy_mm":xy});
        assert!(apply(&mut part, Uuid::new_v4(), args).is_err());
    }
    assert_eq!(part, before);
    let moved = edit(
        &mut part,
        json!({"action":"move_point","point":center,"xy_mm":[-4,0]}),
    );
    assert_eq!(moved["object"], json!(CENTER));
    let model = part.build();
    let sketch = &model.sketches[0].1;
    assert!(
        sketch
            .point_position(CENTER)
            .unwrap()
            .distance(Point2D::new(-4., 0.))
            < 1e-6
    );
    assert_eq!(sketch.constraints.len(), 1);
    assert_eq!(json!(sketch.constraints[0].0), line["object"]);
}

#[test]
fn coordinate_edits_require_an_origin_relation_and_an_editable_point() {
    let mut part = profile();
    let report = apply(
        &mut part,
        CENTER,
        json!({"action":"round_profile","x_mm":-5,"y_mm":0,"radius_mm":1}),
    )
    .unwrap();
    let other = edit(&mut part, json!({"action":"point","xy_mm":[2,0]}));
    let link = edit(
        &mut part,
        json!({"action":"constrain","relation":{"kind":"horizontal_points","a":CENTER,"b":other["object"]}}),
    );
    for target in [
        &report["radius_constraint"],
        &link["object"],
        &json!(Uuid::new_v4()),
    ] {
        let args = json!({"action":"set_coordinate","constraint":target,"offset_mm":2});
        assert!(apply(&mut part, Uuid::new_v4(), args).is_err());
    }
    edit(
        &mut part,
        json!({"action":"constrain","relation":{"kind":"fix","geometry":CENTER}}),
    );
    let args = json!({"action":"set_coordinate","constraint":report["x_constraint"],"offset_mm":2});
    assert!(apply(&mut part, Uuid::new_v4(), args).is_err());
    assert_eq!(
        part.build().sketches[0].1.point_position(CENTER),
        Some(Point2D::new(-5., 0.))
    );
}

#[test]
fn an_origin_coordinate_can_move_a_rectangle_without_resizing_it() {
    let mut part = profile();
    let result = apply(
        &mut part,
        CENTER,
        json!({
            "action":"rectangle","anchor":"center","xy_mm":[-7,0],"width_mm":8,"height_mm":6
        }),
    )
    .unwrap();
    let read = inspect(&part);
    let rows = read["items"].as_array().unwrap();
    for (selector, offset) in [("horizontal", 12.), ("horizontal_points", -5.)] {
        let row = rows
            .iter()
            .find(|row| row["axis"] == selector || row["relation"] == selector)
            .unwrap();
        edit(
            &mut part,
            json!({"action":"set_coordinate","constraint":row["id"],"offset_mm":offset}),
        );
    }
    let final_read = inspect(&part);
    let corners: [Uuid; 4] = serde_json::from_value(result["corners"].clone()).unwrap();
    let sketch = &part.build().sketches[0].1;
    for (corner, (x, y)) in corners
        .into_iter()
        .zip([(8., -8.), (16., -8.), (16., -2.), (8., -2.)])
    {
        assert!(
            sketch
                .point_position(corner)
                .unwrap()
                .distance(Point2D::new(x, y))
                < 1e-6
        );
    }
    assert_eq!(item(&final_read, &result["width_constraint"])["value"], 8.);
    assert_eq!(item(&final_read, &result["height_constraint"])["value"], 6.);
}
