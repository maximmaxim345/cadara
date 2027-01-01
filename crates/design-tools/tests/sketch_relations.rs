#![cfg(not(target_arch = "wasm32"))]

use design_tools::{commands::sketch_edit::Edit, sketch_edit, PlanError};
use modeling_module::{
    operation::sketch::{Point2D, SketchEntity, ORIGIN, X_AXIS, Y_AXIS},
    persistent_data::PersistentData,
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

fn id(name: &str) -> Uuid {
    Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes())
}

fn apply(part: &mut PersistentData, name: &str, mut input: Value) -> Result<Value, PlanError> {
    if input["action"] != "create" {
        input["sketch"] = json!(id("profile"));
    }
    let mut edit: Edit = serde_json::from_value(input).unwrap();
    assert!(edit.valid());
    assert!(edit.resolve(|name| Some(id(name))));
    let model = part.build();
    let plan = || sketch_edit::plan(part, &model, &edit, id(name));
    let (writes, object, report) = plan()?;
    if matches!(edit, Edit::Constrain { .. }) {
        assert_eq!(object, id(name));
        assert_eq!(plan()?.0, writes);
        assert_eq!(report["solver"]["status"], "converged");
    }
    for tx in writes {
        part.apply(tx);
    }
    Ok(report)
}

fn profile(points: &[(&str, [i32; 2], bool)]) -> PersistentData {
    let mut part = PersistentData::default();
    apply(
        &mut part,
        "profile",
        json!({"action":"create","name":"Layout","plane":"xy"}),
    )
    .unwrap();
    for &(name, xy, fixed) in points {
        apply(
            &mut part,
            name,
            json!({"action":"point","xy_mm":xy,"fixed":fixed}),
        )
        .unwrap();
    }
    part
}

fn constrain(part: &mut PersistentData, relation: Value) -> Value {
    apply(
        part,
        "rule",
        json!({"action":"constrain","relation":relation}),
    )
    .unwrap();
    let page = sketch_edit::inspect(part, &part.build(), id("profile"), 0).unwrap();
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id("rule")))
        .unwrap()
        .clone()
}

fn point(part: &PersistentData, name: &str) -> Point2D {
    part.build().sketches[0].1.point_position(id(name)).unwrap()
}

fn radius(part: &PersistentData, name: &str) -> f64 {
    let Some(SketchEntity::Circle { radius, .. }) = part.build().sketches[0].1.entity(id(name))
    else {
        panic!("Expected a circle.");
    };
    radius
}

#[test]
fn symmetric_mirrors_a_point_across_a_sketch_axis_and_can_be_removed() {
    let mut part = profile(&[("a", [-3, 4], true), ("b", [4, 5], false)]);
    let row = constrain(
        &mut part,
        json!({"kind":"symmetric","a":{"ref":"a"},"b":{"ref":"b"},"axis":Y_AXIS}),
    );
    assert_eq!(row["relation"], "symmetric");
    assert_eq!(row["references"], json!([id("a"), id("b"), Y_AXIS]));
    assert!(point(&part, "b").distance(Point2D::new(3., 4.)) < 1e-6);
    let result = apply(
        &mut part,
        "remove",
        json!({"action":"remove_constraint","constraint":id("rule")}),
    )
    .unwrap();
    assert_eq!(result["solver"]["dof"], 2);
    assert!(part.build().sketches[0].1.constraints.is_empty());
}

#[test]
fn tangency_uses_the_side_of_contact_and_solves_the_radii() {
    for (distance, internal) in [(3, true), (14, false)] {
        let mut part = profile(&[("a", [0, 0], true), ("b", [distance, 0], true)]);
        for (curve, center, size) in [("outer", "a", 8), ("other", "b", 4)] {
            apply(
                &mut part,
                curve,
                json!({"action":"circle","center":id(center),"radius_mm":size}),
            )
            .unwrap();
        }
        let row = constrain(
            &mut part,
            json!({"kind":"tangent","a":{"ref":"outer"},"b":{"ref":"other"}}),
        );
        assert_eq!(row["relation"], "tangent");
        assert_eq!(row["internal"], internal);
        let (a, b) = (radius(&part, "outer"), radius(&part, "other"));
        let gap = if internal { (a - b).abs() } else { a + b };
        assert!((gap - f64::from(distance)).abs() < 1e-6);
    }
}

#[test]
fn a_common_arc_endpoint_determines_internal_contact_even_before_the_arcs_are_tangent() {
    let mut part = profile(&[
        ("a", [0, 0], false),
        ("b", [4, 3], false),
        ("touch", [8, 0], false),
        ("end_a", [0, 8], false),
        ("end_b", [4, 8], false),
    ]);
    for (name, center, end) in [("first", "a", "end_a"), ("second", "b", "end_b")] {
        apply(
            &mut part,
            name,
            json!({"action":"arc","center":id(center),"start":id("touch"),"end":id(end)}),
        )
        .unwrap();
    }
    let row = constrain(
        &mut part,
        json!({"kind":"tangent","a":id("first"),"b":id("second")}),
    );
    assert_eq!(row["internal"], true);
    let (a, b, p) = (point(&part, "a"), point(&part, "b"), point(&part, "touch"));
    assert!((a.distance(b) - (p.distance(a) - p.distance(b)).abs()).abs() < 1e-6);
}

#[test]
fn circle_and_axis_tangency_accepts_either_order() {
    for (a, b) in [(X_AXIS, id("circle")), (id("circle"), X_AXIS)] {
        let mut part = profile(&[("center", [2, 3], true)]);
        apply(
            &mut part,
            "circle",
            json!({"action":"circle","center":id("center"),"radius_mm":5}),
        )
        .unwrap();
        let row = constrain(&mut part, json!({"kind":"tangent","a":a,"b":b}));
        assert_eq!(row["references"], json!([X_AXIS, id("circle")]));
        assert_eq!(row["internal"], false);
        assert!((radius(&part, "circle") - 3.).abs() < 1e-6);
    }
}

#[test]
fn point_relations_use_an_existing_line_in_either_direction() {
    for (kind, on_line, target) in [
        ("horizontal_points", "horizontal", Point2D::new(6., 2.)),
        ("vertical_points", "vertical", Point2D::new(2., 4.)),
        ("midpoint_between", "midpoint", Point2D::new(4., 3.)),
    ] {
        for ends in [None, Some(("a", "b")), Some(("b", "a"))] {
            let midpoint = kind == "midpoint_between";
            let mut part = profile(&[
                ("a", [2, 2], true),
                ("b", [6, 4], midpoint),
                ("mid", [4, 2], false),
            ]);
            if let Some((start, end)) = ends {
                apply(
                    &mut part,
                    "line",
                    json!({"action":"line","start":id(start),"end":id(end)}),
                )
                .unwrap();
            }
            let mut relation = json!({"kind":kind,"a":{"ref":"a"},"b":{"ref":"b"}});
            if midpoint {
                relation["point"] = json!({"ref":"mid"});
            }
            let row = constrain(&mut part, relation);
            assert_eq!(row["relation"], if ends.is_some() { on_line } else { kind });
            let mut refs = if ends.is_some() {
                vec![id("line")]
            } else {
                vec![id("a"), id("b")]
            };
            if midpoint {
                refs.insert(0, id("mid"));
            }
            assert_eq!(row["references"], json!(refs));
            assert!(point(&part, if midpoint { "mid" } else { "b" }).distance(target) < 1e-6);
        }
    }
}

#[test]
fn equal_distances_allow_a_shared_point_and_the_origin() {
    let mut part = profile(&[("a", [3, 0], true), ("b", [3, 4], false)]);
    let row = constrain(
        &mut part,
        json!({"kind":"equal_distance","a":[ORIGIN,{"ref":"a"}],"b":[{"ref":"a"},{"ref":"b"}]}),
    );
    assert_eq!(row["relation"], "equal_distance");
    assert_eq!(
        row["references"],
        json!([ORIGIN, id("a"), id("a"), id("b")])
    );
    assert!((point(&part, "a").distance(point(&part, "b")) - 3.).abs() < 1e-6);
}

#[test]
fn an_ellipse_can_be_made_tangent_to_a_line() {
    let mut part = profile(&[
        ("center", [0, 3], true),
        ("major", [8, 3], true),
        ("left", [-10, 0], true),
        ("right", [10, 0], true),
    ]);
    apply(
        &mut part,
        "ellipse",
        json!({"action":"ellipse","center":id("center"),"major":id("major"),"minor_mm":2}),
    )
    .unwrap();
    apply(
        &mut part,
        "line",
        json!({"action":"line","start":id("left"),"end":id("right")}),
    )
    .unwrap();
    let row = constrain(
        &mut part,
        json!({"kind":"tangent","a":id("ellipse"),"b":id("line")}),
    );
    assert_eq!(row["references"], json!([id("line"), id("ellipse")]));
    let Some(SketchEntity::Ellipse { minor, .. }) =
        part.build().sketches[0].1.entity(id("ellipse"))
    else {
        panic!("Expected an ellipse.");
    };
    assert!((minor - 3.).abs() < 1e-6);
}

#[test]
fn invalid_operands_and_repeated_aliases_are_rejected_before_solving() {
    let mut part = profile(&[("a", [1, 2], false), ("b", [2, 4], false)]);
    let (a, b, line, circle) = (id("a"), id("b"), id("line"), id("circle"));
    apply(
        &mut part,
        "line",
        json!({"action":"line","start":a,"end":b}),
    )
    .unwrap();
    apply(
        &mut part,
        "circle",
        json!({"action":"circle","center":b,"radius_mm":2}),
    )
    .unwrap();
    let original = part.clone();
    for relation in [
        json!({"kind":"symmetric","a":a,"b":b,"axis":circle}),
        json!({"kind":"symmetric","a":a,"b":{"ref":"a"},"axis":X_AXIS}),
        json!({"kind":"symmetric","a":a,"b":line,"axis":X_AXIS}),
        json!({"kind":"tangent","a":X_AXIS,"b":line}),
        json!({"kind":"tangent","a":circle,"b":circle}),
        json!({"kind":"tangent","a":a,"b":circle}),
        json!({"kind":"horizontal_points","a":a,"b":a}),
        json!({"kind":"vertical_points","a":a,"b":X_AXIS}),
        json!({"kind":"midpoint_between","point":a,"a":a,"b":b}),
        json!({"kind":"midpoint_between","point":ORIGIN,"a":a,"b":{"ref":"a"}}),
        json!({"kind":"equal_distance","a":[a, {"ref":"a"}],"b":[a,b]}),
        json!({"kind":"equal_distance","a":[a,b],"b":[b,a]}),
        json!({"kind":"equal_distance","a":[a,b],"b":[line,b]}),
    ] {
        let result = apply(
            &mut part,
            "bad",
            json!({"action":"constrain","relation":relation}),
        );
        assert!(
            matches!(
                result,
                Err(PlanError::Invalid | PlanError::Input(_) | PlanError::Stale)
            ),
            "{relation}: {result:?}"
        );
    }
    let error = apply(
        &mut part,
        "bad",
        json!({"action":"constrain","relation":{
            "kind":"symmetric","a":a,"b":ORIGIN,"axis":line
        }}),
    )
    .unwrap_err();
    assert!(
        matches!(error, PlanError::Design(ref message) if message.contains("mirror line") && message.contains(&a.to_string()))
    );
    assert_eq!(part, original);
}

#[test]
fn relation_arguments_are_strict_and_every_point_reference_must_resolve() {
    for relation in [
        json!({"kind":"equal_distance","a":[id("a")],"b":[id("b"),id("c")]}),
        json!({"kind":"tangent","a":id("a"),"b":id("b"),"internal":true}),
        json!({"kind":"symmetric","a":id("a"),"b":id("b")}),
    ] {
        assert!(serde_json::from_value::<Edit>(
            json!({"action":"constrain","sketch":id("profile"),"relation":relation})
        )
        .is_err());
    }
    let mut edit: Edit = serde_json::from_value(
        json!({"action":"constrain","sketch":id("profile"),"relation":{
            "kind":"equal_distance","a":[id("a"),id("b")],"b":[id("c"),{"ref":"missing"}]
        }}),
    )
    .unwrap();
    assert!(edit.valid());
    assert!(!edit.resolve(|_| None));
}

#[test]
fn discovery_lists_the_relations_and_requires_exactly_two_distinct_targets_per_distance() {
    let schema = design_tools::commands::schema::sketch();
    let constrain = schema["properties"]["edit"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["properties"]["action"]["const"] == "constrain")
        .unwrap();
    let variants = constrain["properties"]["relation"]["oneOf"]
        .as_array()
        .unwrap();
    for kind in [
        "symmetric",
        "tangent",
        "horizontal_points",
        "vertical_points",
        "midpoint_between",
        "equal_distance",
    ] {
        let variant = variants
            .iter()
            .find(|r| r["properties"]["kind"]["const"] == kind)
            .unwrap();
        assert_eq!(variant["additionalProperties"], false);
        if kind == "equal_distance" {
            for field in ["a", "b"] {
                let pair = &variant["properties"][field];
                assert_eq!(pair["minItems"], 2);
                assert_eq!(pair["maxItems"], 2);
                assert_eq!(pair["uniqueItems"], true);
            }
        }
    }
}
