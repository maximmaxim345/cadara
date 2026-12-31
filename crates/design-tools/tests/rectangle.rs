#![cfg(not(target_arch = "wasm32"))]

use design_tools::commands as wire;
use design_tools::part_edit;
use design_tools::sketch_edit;
use modeling_module::{
    operation::sketch::{Point2D, SketchEntity},
    persistent_data::PersistentData,
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1);
const ANCHOR: Uuid = Uuid::from_u128(2);

fn part() -> PersistentData {
    let mut part = PersistentData::default();
    let edit =
        serde_json::from_value(json!({"action":"create","name":"Profile","plane":"xy"})).unwrap();
    let (writes, _, _) = sketch_edit::plan(&part, &part.build(), &edit, PROFILE).unwrap();
    for tx in writes {
        part.apply(tx);
    }
    part
}

fn feature(part: &mut PersistentData, edit: Value) -> Uuid {
    let edit = serde_json::from_value(edit).unwrap();
    let (writes, id, _) = part_edit::plan(part, &part.build(), &edit, Uuid::new_v4()).unwrap();
    for tx in writes {
        part.apply(tx);
    }
    id
}

fn draw(
    part: &mut PersistentData,
    anchor: &str,
    at: [f64; 2],
    width: Value,
    height: Value,
) -> Value {
    let mut edit: wire::sketch_edit::Edit = serde_json::from_value(json!({
        "action":"rectangle", "sketch":{"ref":"profile"}, "anchor":anchor, "xy_mm":at,
        "width_mm":width, "height_mm":height,
    }))
    .unwrap();
    assert!(edit.valid());
    assert!(edit.resolve(|name| (name == "profile").then_some(PROFILE)));
    let model = part.build();
    let plan = || sketch_edit::plan(part, &model, &edit, ANCHOR).unwrap();
    let (writes, id, report) = plan();
    assert_eq!(plan().0, writes);
    assert_eq!(id, ANCHOR);
    assert_eq!(report["object"], json!(ANCHOR));
    assert_eq!(report["solver"]["state"], "fully_constrained");
    assert_eq!(report["solver"]["dof"], 0);
    for tx in writes {
        part.apply(tx);
    }
    assert!(sketch_edit::plan(part, &part.build(), &edit, ANCHOR).is_err());
    report
}

#[test]
fn the_profile_keeps_its_center_and_edge_ids_when_a_parameter_resizes_the_solid() {
    let mut part = part();
    let span = feature(
        &mut part,
        json!({"action":"add_parameter","name":"span","expression":"4 cm"}),
    );
    let report = draw(
        &mut part,
        "center",
        [0., 0.],
        json!("span + 2 mm"),
        json!("span / 2"),
    );
    let corners: [Uuid; 4] = serde_json::from_value(report["corners"].clone()).unwrap();
    let lines: [Uuid; 4] = serde_json::from_value(report["lines"].clone()).unwrap();
    feature(
        &mut part,
        json!({"action":"extrude","mode":"new_body","depth_mm":5,"name":"Block","sketch":PROFILE}),
    );
    for (width, height) in [(42., 20.), (62., 30.)] {
        let model = part.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert!((model.shape.volume() - width * height * 5.).abs() < 1e-5);
        let s = &model.sketches[0].1;
        assert!(
            s.point_position(ANCHOR)
                .unwrap()
                .distance(Point2D::default())
                < 1e-6
        );
        for (i, (x, y)) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
            .into_iter()
            .enumerate()
        {
            assert!(
                s.point_position(corners[i])
                    .unwrap()
                    .distance(Point2D::new(x * width, y * height))
                    < 1e-6
            );
            assert_eq!(
                s.entity(lines[i]),
                Some(SketchEntity::Line {
                    start: corners[i],
                    end: corners[(i + 1) % 4]
                })
            );
        }
        let read = sketch_edit::inspect(&part, &model, PROFILE, 0).unwrap();
        assert_eq!(read["solver"]["state"], "fully_constrained");
        assert_eq!(read["diagnostics"]["dof_without_fixes"], 0);
        for (key, expression, value) in [
            ("width_constraint", "span + 2 mm", width),
            ("height_constraint", "span / 2", height),
        ] {
            let item = read["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == report[key])
                .unwrap();
            assert_eq!(item["expression"], expression);
            assert_eq!(item["driven"], false);
            assert_eq!(item["value"], value);
        }
        if width == 42. {
            feature(
                &mut part,
                json!({"action":"edit_parameter","parameter":span,"expression":"60 mm"}),
            );
        }
    }
}

#[test]
fn editing_a_plain_width_keeps_the_corner_and_the_height_formula() {
    let mut part = part();
    feature(
        &mut part,
        json!({"action":"add_parameter","name":"rise","expression":"2 cm"}),
    );
    let report = draw(&mut part, "corner", [-8., 3.], json!(10.), json!("rise"));
    assert_eq!(report["corners"][0], json!(ANCHOR));
    let dimension = |key: &str| {
        serde_json::from_value(json!({
            "action":"dimension", "sketch":PROFILE, "constraint":report[key], "value":35., "unit":"mm"
        })).unwrap()
    };
    let plan = |key: &str| sketch_edit::plan(&part, &part.build(), &dimension(key), Uuid::new_v4());
    assert!(plan("height_constraint").is_err());
    for tx in plan("width_constraint").unwrap().0 {
        part.apply(tx);
    }
    let model = part.build();
    let s = &model.sketches[0].1;
    let opposite = serde_json::from_value(report["corners"][2].clone()).unwrap();
    assert!(
        s.point_position(ANCHOR)
            .unwrap()
            .distance(Point2D::new(-8., 3.))
            < 1e-6
    );
    assert!(
        s.point_position(opposite)
            .unwrap()
            .distance(Point2D::new(27., 23.))
            < 1e-6
    );
}

#[test]
fn invalid_or_oversized_rectangles_cannot_be_planned() {
    let part = part();
    let model = part.build();
    let base = json!({"action":"rectangle","sketch":PROFILE,"anchor":"corner","xy_mm":[0.,0.],"width_mm":20.,"height_mm":15.});
    for (field, value) in [
        ("width_mm", json!(0.0)),
        ("height_mm", json!(1_000_001.0)),
        ("width_mm", json!(" ")),
        ("xy_mm", json!([-1_000_001., 0.])),
        ("xy_mm", json!([999_999., 0.])),
        ("height_mm", json!("unknown + 1 mm")),
        ("width_mm", json!("90 deg")),
        ("width_mm", json!("0 mm")),
        ("height_mm", json!("1001 m")),
    ] {
        let mut args = base.clone();
        args[field] = value;
        let edit = serde_json::from_value(args.clone()).unwrap();
        assert!(
            sketch_edit::plan(&part, &model, &edit, ANCHOR).is_err(),
            "{args}"
        );
    }
    for (field, value) in [
        ("anchor", json!("any")),
        ("width_mm", json!(true)),
        ("fixed", json!(true)),
    ] {
        let mut args = base.clone();
        args[field] = value;
        assert!(serde_json::from_value::<wire::sketch_edit::Edit>(args).is_err());
    }
}

#[test]
fn a_new_rectangle_cannot_reuse_an_existing_geometry_id() {
    let mut part = part();
    let edit = serde_json::from_value(json!({
        "action":"rectangle", "sketch":PROFILE, "anchor":"corner", "xy_mm":[0.,0.],
        "width_mm":10., "height_mm":20.
    }))
    .unwrap();
    let (_, _, report) = sketch_edit::plan(&part, &part.build(), &edit, ANCHOR).unwrap();
    let used = serde_json::from_value(report["corners"][2].clone()).unwrap();
    let point = serde_json::from_value(json!({
        "action":"point","sketch":PROFILE,"xy_mm":[8.,8.]
    }))
    .unwrap();
    for tx in sketch_edit::plan(&part, &part.build(), &point, used)
        .unwrap()
        .0
    {
        part.apply(tx);
    }
    assert!(sketch_edit::plan(&part, &part.build(), &edit, ANCHOR).is_err());
    let (writes, _, report) =
        sketch_edit::plan(&part, &part.build(), &edit, Uuid::new_v4()).unwrap();
    assert_eq!(report["solver"]["dof"], 2);
    for tx in writes {
        part.apply(tx);
    }
    assert_eq!(
        part.build().sketches[0].1.point_position(used),
        Some(Point2D::new(8., 8.))
    );
}

#[test]
fn an_origin_coincidence_can_be_restored_from_inspection() {
    for anchor in ["center", "corner"] {
        let mut part = part();
        draw(&mut part, anchor, [0., 0.], json!(20.), json!(10.));
        let inspect =
            |part: &PersistentData| sketch_edit::inspect(part, &part.build(), PROFILE, 0).unwrap();
        let report = inspect(&part);
        let coincidence = report["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["relation"] == "coincident")
            .unwrap();
        let origin = &report["origin"];
        assert_eq!(coincidence["references"], json!([ANCHOR, origin]));
        let remove = serde_json::from_value(json!({
            "action":"remove_constraint","sketch":PROFILE,"constraint":coincidence["id"]
        }))
        .unwrap();
        for tx in sketch_edit::plan(&part, &part.build(), &remove, Uuid::new_v4())
            .unwrap()
            .0
        {
            part.apply(tx);
        }
        assert_eq!(inspect(&part)["solver"]["dof"], 2);

        let restore = serde_json::from_value(json!({
            "action":"constrain","sketch":PROFILE,
            "relation":{"kind":"coincident","a":ANCHOR,"b":origin}
        }))
        .unwrap();
        let seed = Uuid::new_v4();
        let (writes, id, result) = sketch_edit::plan(&part, &part.build(), &restore, seed).unwrap();
        assert_eq!(id, seed);
        assert_eq!(result["solver"]["dof"], 0);
        for tx in writes {
            part.apply(tx);
        }
        let restored = inspect(&part);
        assert_eq!(restored["diagnostics"]["dof_without_fixes"], 0);
        let rows = restored["items"].as_array().unwrap();
        assert!(rows
            .iter()
            .any(|r| r["id"] == json!(seed) && r["references"] == coincidence["references"]));
        assert!(rows.iter().all(|r| &r["id"] != origin));
    }
}
