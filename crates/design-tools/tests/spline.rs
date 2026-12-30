#![cfg(not(target_arch = "wasm32"))]

use design_tools::{
    commands::sketch_edit::{Edit, Target},
    sketch_edit, PlanError,
};
use modeling_module::{
    free_curve::Chain,
    operation::{
        sketch::{Point2D, SketchChange, SketchEntity, SketchPoint},
        sketch_spline::SplinePoint,
        ModelingChange,
    },
    persistent_data::{ModelingTransaction, PersistentData},
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

const SKETCH: Uuid = Uuid::from_u128(10);
const CURVE: Uuid = Uuid::from_u128(11);

fn commit(part: &mut PersistentData, seed: Uuid, edit: Value) -> Result<Value, PlanError> {
    let edit: Edit = serde_json::from_value(edit).unwrap();
    let model = part.build();
    let (writes, _, output) = sketch_edit::plan(part, &model, &edit, seed)?;
    assert_eq!(sketch_edit::plan(part, &model, &edit, seed)?.0, writes);
    for write in writes {
        part.apply(write);
    }
    Ok(output)
}

fn points(part: &mut PersistentData, positions: &[[f64; 2]]) -> Vec<Uuid> {
    commit(
        part,
        SKETCH,
        json!({"action":"create","name":"Route","plane":"xy"}),
    )
    .unwrap();
    positions
        .iter()
        .map(|pos| {
            let id = Uuid::new_v4();
            commit(
                part,
                id,
                json!({"action":"point","sketch":SKETCH,"xy_mm":pos}),
            )
            .unwrap();
            id
        })
        .collect()
}

fn desktop_spline(part: &mut PersistentData, ids: &[Uuid], closed: bool) {
    part.apply(ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: CURVE,
            entity: SketchEntity::Spline {
                through: ids.iter().copied().map(SplinePoint::new).collect(),
                closed,
            },
        }),
    });
}

fn contacts(part: &PersistentData) -> Vec<(Uuid, Uuid, [Uuid; 2])> {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    sketch_edit::image::collapsed_splines(&model).collect()
}

fn inspect(part: &PersistentData) -> Value {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let read = sketch_edit::inspect(part, &model, SKETCH, 0).unwrap();
    read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(CURVE))
        .unwrap()["curve"]
        .clone()
}

#[test]
fn inspecting_a_longer_desktop_spline_distinguishes_the_visible_prefix() {
    for count in [16, 17] {
        let mut part = PersistentData::default();
        let coords: Vec<_> = (0..count)
            .map(|x| [f64::from(x), f64::from(x % 3)])
            .collect();
        let ids = points(&mut part, &coords);
        desktop_spline(&mut part, &ids, false);
        let row = inspect(&part);
        assert_eq!(row["point_count"], count);
        assert_eq!(row["through"], json!(&ids[..16]));
        assert_eq!(
            row.get("truncated"),
            (count > 16).then_some(&Value::Bool(true))
        );
    }
}

#[test]
fn a_spline_keeps_fit_points_in_order_and_follows_a_move() {
    for closed in [false, true] {
        let mut part = PersistentData::default();
        let ids = points(&mut part, &[[0., 0.], [8., -3.], [14., 7.], [5., 10.]]);
        let result = commit(
            &mut part,
            CURVE,
            json!({"action":"spline","sketch":SKETCH,"through":ids,"closed":closed}),
        )
        .unwrap();
        assert_eq!(result["object"], json!(CURVE));
        assert_eq!(result["solver"]["status"], "converged");
        let row = inspect(&part);
        assert_eq!(row["kind"], "spline");
        assert_eq!(row["point_count"], 4);
        assert_eq!(row["closed"], closed);
        assert_eq!(row["through"], json!(ids));
        assert!(row.get("truncated").is_none());
        commit(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"move_point","sketch":SKETCH,"point":ids[1],"xy_mm":[8.,-6.]}),
        )
        .unwrap();
        assert_eq!(inspect(&part), row);
        let model = part.build();
        let sketch = &model
            .sketches
            .iter()
            .find(|(id, _)| *id == SKETCH)
            .unwrap()
            .1;
        assert!((sketch.point_position(ids[1]).unwrap().y + 6.).abs() < 1e-8);
        let SketchEntity::Spline { through, .. } = sketch.entity(CURVE).unwrap() else {
            panic!("expected an editable spline")
        };
        assert_eq!(through.iter().map(|p| p.point).collect::<Vec<_>>(), ids);
        assert!(through
            .iter()
            .all(|p| p.handle.is_none() && p.back.is_none()));
    }
}

#[test]
fn the_spline_rejects_stale_or_coincident_points_without_a_partial_curve() {
    let mut part = PersistentData::default();
    let ids = points(&mut part, &[[0., 0.], [8., -3.], [14., 7.], [0., 0.]]);
    let before = part.clone();
    for end in [ids[1], ids[3], Uuid::new_v4()] {
        assert!(commit(
            &mut part,
            CURVE,
            json!({"action":"spline","sketch":SKETCH,"through":[ids[0],ids[1],end]})
        )
        .is_err());
        assert_eq!(part, before);
    }
}

#[test]
fn two_names_resolving_to_one_point_are_refused() {
    let mut edit = Edit::Spline {
        sketch: Target::Id(SKETCH),
        through: ["a", "b", "c"]
            .map(|s| Target::Named { alias: s.into() })
            .to_vec(),
        closed: false,
    };
    assert!(edit.valid());
    assert!(!edit.resolve(|name| Some(if name == "b" {
        Uuid::from_u128(21)
    } else {
        Uuid::from_u128(22)
    })));
}

#[test]
fn the_kernel_cannot_silently_drop_a_fit_point() {
    let mut part = PersistentData::default();
    let ids = points(
        &mut part,
        &[[0., 0.], [8., -3.], [8., -3. + 1e-8], [19., 5.]],
    );
    let result = commit(
        &mut part,
        CURVE,
        json!({"action":"spline","sketch":SKETCH,"through":ids}),
    );
    assert!(
        matches!(result, Err(PlanError::Design(message)) if message.contains("distinct fit points"))
    );
}

#[test]
fn moving_a_fit_point_cannot_drop_a_span_or_open_a_closed_spline() {
    for (closed, other) in [(true, 1), (true, 2), (false, 1), (false, 2)] {
        let mut part = PersistentData::default();
        let ids = points(&mut part, &[[0., 0.], [8., -3.], [14., 7.]]);
        commit(
            &mut part,
            CURVE,
            json!({"action":"spline","sketch":SKETCH,"through":ids,"closed":closed}),
        )
        .unwrap();
        let before = part.clone();
        let result = commit(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"move_point","sketch":SKETCH,"point":ids[other],"xy_mm":[0.,0.]}),
        );
        assert!(
            matches!(&result, Err(PlanError::Design(message)) if message.contains("distinct fit points")),
            "{result:?}"
        );
        assert_eq!(part, before);
    }
}

fn parameter(part: &mut PersistentData, args: Value) -> Result<Uuid, PlanError> {
    let edit = serde_json::from_value(args).unwrap();
    let (writes, id, _) =
        design_tools::part_edit::plan(part, &part.build(), &edit, Uuid::new_v4())?;
    for write in writes {
        part.apply(write);
    }
    Ok(id)
}

#[test]
fn a_parameter_cannot_solve_two_distinct_fit_points_onto_each_other() {
    use modeling_module::{
        expression::{Expression, ParameterOverrides, Units},
        operation::sketch::ORIGIN,
    };

    let mut part = PersistentData::default();
    let ids = points(&mut part, &[[20., 0.], [8., 0.], [6., 12.]]);
    let reach = parameter(
        &mut part,
        json!({"action":"add_parameter","name":"reach","expression":"8 mm"}),
    )
    .unwrap();
    parameter(
        &mut part,
        json!({"action":"add_parameter","name":"pitch","expression":"reach * 2"}),
    )
    .unwrap();
    commit(
        &mut part,
        Uuid::new_v4(),
        json!({"action":"constrain","sketch":SKETCH,"relation":{
            "kind":"horizontal_points","a":ids[1],"b":ORIGIN,
        }}),
    )
    .unwrap();
    let dimension = commit(
        &mut part,
        Uuid::new_v4(),
        json!({"action":"constrain","sketch":SKETCH,"relation":{
            "kind":"distance","a":ORIGIN,"b":ids[1],"axis":"horizontal","distance_mm":8,
        }}),
    )
    .unwrap();
    let expression = |formula| {
        json!({
            "action":"expression","sketch":SKETCH,"constraint":dimension["object"],
            "expression":formula,"unit":"mm",
        })
    };
    commit(&mut part, Uuid::new_v4(), expression("pitch / 2")).unwrap();
    commit(
        &mut part,
        CURVE,
        json!({"action":"spline","sketch":SKETCH,"through":ids,"closed":true}),
    )
    .unwrap();
    let change =
        |mm| json!({"action":"edit_parameter","parameter":reach,"expression":format!("{mm} mm")});
    parameter(&mut part, change(15)).unwrap();
    let model = part.build();
    assert!((model.sketches[0].1.point_position(ids[1]).unwrap().x - 15.).abs() < 1e-7);
    let before = part.clone();
    let direct = commit(&mut part, Uuid::new_v4(), expression("pitch / 2 + 5 mm"));
    assert!(
        matches!(direct, Err(PlanError::Design(message)) if message.contains("distinct fit points"))
    );
    let result = parameter(&mut part, change(20));
    assert!(
        matches!(&result, Err(PlanError::Design(message)) if message.contains("distinct fit points")),
        "{result:?}"
    );
    assert_eq!(part, before);

    // Override checks have no previous build. Compare the evaluated positions
    // in both placements, including a repair of an existing contact.
    let collapsed = part.overridden(&ParameterOverrides::from([(
        reach,
        Expression::new("20 mm", Units::default()),
    )]));
    assert!(matches!(
        design_tools::part_edit::check_budget(&part, &collapsed),
        Err(PlanError::Design(message)) if message.contains("distinct fit points")
    ));
    design_tools::part_edit::check_budget(&collapsed, &part).unwrap();
    assert!(contacts(&part).is_empty());
    assert_eq!(
        contacts(&collapsed),
        vec![(SKETCH, CURVE, [ids[0], ids[1]])]
    );
    let opened = collapsed.build();
    let sketch = &opened.sketches[0].1;
    let chain = Chain::of(sketch, &sketch.entity(CURVE).unwrap()).unwrap();
    assert!(!chain.is_closed());
    assert_eq!(chain.pieces().len(), 1);
    check_large_placement(part, reach, [ids[0], ids[1]]);
}

// The desktop can successfully build a sketch above the planner's extra
// solve budget. Compare actual placements even when preflight has to defer.
fn check_large_placement(mut part: PersistentData, reach: Uuid, pair: [Uuid; 2]) {
    use modeling_module::expression::{Expression, ParameterOverrides, Units};

    for x in 0..256 {
        part.apply(ModelingTransaction::Edit {
            step_id: SKETCH,
            change: ModelingChange::Sketch(SketchChange::AddPoint {
                id: Uuid::new_v4(),
                point: SketchPoint {
                    pos: Point2D::new(f64::from(x), -5.),
                    fixed: true,
                },
            }),
        });
    }
    let resize = |mm| {
        part.overridden(&ParameterOverrides::from([(
            reach,
            Expression::new(format!("{mm} mm"), Units::default()),
        )]))
    };
    let valid = resize(16);
    design_tools::part_edit::check_budget(&part, &valid).unwrap();
    assert!(contacts(&valid).is_empty());
    assert_eq!(contacts(&resize(20)), vec![(SKETCH, CURVE, pair)]);
}

#[test]
fn the_built_curve_reports_the_closing_span_even_beyond_the_inspection_page() {
    for closed in [false, true] {
        let mut part = PersistentData::default();
        let mut coords: Vec<_> = (0..17).map(|x| [f64::from(x), f64::from(x % 3)]).collect();
        coords.push([0., 1e-8]);
        let ids = points(&mut part, &coords);
        desktop_spline(&mut part, &ids, closed);
        let expected = closed.then_some((SKETCH, CURVE, [ids[17], ids[0]]));
        assert_eq!(contacts(&part), expected.as_slice());
    }
}

#[test]
fn a_preexisting_desktop_contact_does_not_prevent_edits_or_repairs() {
    let mut part = PersistentData::default();
    let ids = points(&mut part, &[[0., 0.], [0., 0.], [8., -3.], [14., 7.]]);
    desktop_spline(&mut part, &ids, true);
    assert_eq!(contacts(&part), vec![(SKETCH, CURVE, [ids[0], ids[1]])]);

    // Moving the contact to a different span still loses a fit point.
    let before = part.clone();
    assert!(commit(
        &mut part,
        Uuid::new_v4(),
        json!({"action":"move_point","sketch":SKETCH,"point":ids[1],"xy_mm":[8.,-3.]}),
    )
    .is_err());
    assert_eq!(part, before);

    for (index, pos) in [(3, [15., 8.]), (1, [4., -2.])] {
        commit(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"move_point","sketch":SKETCH,"point":ids[index],"xy_mm":pos}),
        )
        .unwrap();
    }
    assert!(contacts(&part).is_empty());
    assert_eq!(inspect(&part)["through"], json!(ids));
    let before = part.clone();
    assert!(commit(
        &mut part,
        Uuid::new_v4(),
        json!({"action":"move_point","sketch":SKETCH,"point":ids[1],"xy_mm":[0.,0.]}),
    )
    .is_err());
    assert_eq!(part, before);
}

fn check_consecutive_drops(closed: bool) {
    let mut part = PersistentData::default();
    let mut coords: Vec<_> = (0..17).map(|x| [f64::from(x), f64::from(x % 3)]).collect();
    let (near, moved) = if closed { (16, 15) } else { (1, 2) };
    coords[near] = [-8e-8, 0.];
    coords[moved] = [1., 0.];
    let ids = points(&mut part, &coords);
    desktop_spline(&mut part, &ids, closed);
    let issue = |i| {
        let pair = if closed {
            [ids[i], ids[0]]
        } else {
            [ids[0], ids[i]]
        };
        (SKETCH, CURVE, pair)
    };
    assert_eq!(contacts(&part), [issue(near)]);

    // Check the native chain itself. The two near points are farther apart
    // than the tolerance, but both fall within it at the first retained fit.
    let mut native = part.clone();
    native.apply(ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: ids[moved],
            pos: Point2D::new(8e-8, 0.),
        }),
    });
    let count = |part: &PersistentData| {
        let model = part.build();
        let sketch = &model.sketches[0].1;
        Chain::of(sketch, &sketch.entity(CURVE).unwrap())
            .unwrap()
            .pieces()
            .len()
    };
    assert_eq!(count(&part), count(&native) + 1);

    let move_fit =
        |x| json!({"action":"move_point","sketch":SKETCH,"point":ids[moved],"xy_mm":[x,0.]});
    let before = part.clone();
    let result = commit(&mut part, Uuid::new_v4(), move_fit(8e-8));
    assert!(
        matches!(&result, Err(PlanError::Design(message)) if message.contains("distinct fit points")),
        "{result:?}"
    );
    assert_eq!(part, before);
    let lost = contacts(&native);
    assert_eq!(lost.len(), 2);
    assert!(lost.contains(&issue(near)));
    assert!(lost.contains(&issue(moved)));

    if !closed {
        // Close only to the point already discarded. The kernel keeps this fit.
        commit(&mut part, Uuid::new_v4(), move_fit(-1.6e-7)).unwrap();
        assert_eq!(contacts(&part), [issue(near)]);
        assert_eq!(count(&part), count(&before));
    }
}

#[test]
fn an_open_spline_compares_each_fit_to_the_last_retained_point() {
    check_consecutive_drops(false);
}

#[test]
fn a_closed_spline_can_drop_multiple_retained_points_at_the_seam() {
    check_consecutive_drops(true);
}

#[test]
fn the_seam_scan_handles_a_long_alternating_tail() {
    let mut part = PersistentData::default();
    let ids = points(
        &mut part,
        &[[0., 0.], [1., 0.], [0., 1.], [-8e-8, 0.], [8e-8, 0.]],
    );
    desktop_spline(&mut part, &ids[..3], true);
    let mut model = part.build();
    // Exercise only the build scanner. Every tail point survives the forward
    // pass and disappears at the seam, regardless of the number of fits.
    let SketchEntity::Spline { through, .. } = &mut model.sketches[0].1.entities[0].1 else {
        panic!("expected the desktop spline");
    };
    let count = 32_768;
    through.extend((0..count).map(|i| SplinePoint::new(ids[3 + i % 2])));
    let lost = sketch_edit::image::collapsed_splines(&model);
    assert_eq!(lost.filter(|(_, _, pair)| pair[1] == ids[0]).count(), count);
}
