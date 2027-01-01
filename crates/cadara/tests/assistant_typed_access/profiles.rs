//! Exercise profile edits through the grant, the real build and saved History.
#[path = "profile_history.rs"]
mod history;
#[path = "profile_receipts.rs"]
mod receipts;
#[path = "regions.rs"]
pub(super) mod regions;

use super::{
    common::Fixture, over_limit, revert, Error, ModelingModule, ModelingTransaction as Tx, Rename,
    Role, UserId, Window,
};
use crate::bare::bare;
use modeling_module::{
    expression::Parameter,
    number::Input,
    operation::{
        extrude::ExtrudeMode,
        sketch::{Point2D, Sketch, SketchEntity, SketchPoint},
        sketch_polygon::PolygonFit,
        sweep::{RoundProfile, Sweep, SweepChange},
        ModelingChange, ModelingOperation as Feature,
    },
    persistent_data::Create,
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn profiles(doc: Uuid) -> Value {
    json!([
        {"op":"sketch_edit","document":doc,"as":"rim","edit":{
            "action":"regular_polygon","sketch":id(1),"x_mm":0,"y_mm":0,
            "sides":6,"fit":"circumscribed","radius_mm":"span"}},
        {"op":"sketch_edit","document":doc,"as":"hole","edit":{
            "action":"slot","sketch":id(1),"x_mm":"-span / 4","y_mm":0,
            "spacing_mm":"span / 2","width_mm":3}}
    ])
}

fn path(doc: Uuid) -> Value {
    json!([
        {"op":"sketch_edit","document":doc,"as":"rail","edit":{"action":"create","name":"Path","plane":"xy"}},
        {"op":"sketch_edit","document":doc,"as":"a","edit":{"action":"point","sketch":{"ref":"rail"},"xy_mm":[0,0],"fixed":true}},
        {"op":"sketch_edit","document":doc,"as":"b","edit":{"action":"point","sketch":{"ref":"rail"},"xy_mm":[20,2],"fixed":true}},
        {"op":"sketch_edit","document":doc,"as":"c","edit":{"action":"point","sketch":{"ref":"rail"},"xy_mm":[40,0],"fixed":true}},
        {"op":"sketch_edit","document":doc,"as":"curve","edit":{
            "action":"spline","sketch":{"ref":"rail"},"through":[{"ref":"a"},{"ref":"b"},{"ref":"c"}]}},
        {"op":"part_edit","document":doc,"as":"pipe","edit":{
            "action":"sweep","name":"Pipe","mode":"new_body","path_sketch":{"ref":"rail"},
            "path":[{"ref":"curve"}],"profile":{"kind":"round","diameter_mm":2,"wall_mm":0.4}}},
        {"op":"part_edit","document":doc,"edit":{"action":"number","step":{"ref":"pipe"},"field":"diameter","unit":"mm","value":3}}
    ])
}

fn tamper(w: &mut Window, doc: Uuid, ops: &Value, index: usize, marker: &str) {
    let len = w.project.log_len();
    let mut bad = ops.clone();
    bad[index]["as"] = json!(marker);
    assert_eq!(
        w.batch(doc, &bad, false, Uuid::new_v4()),
        Err(Error::Denied.at(index))
    );
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn profiles_replay_exactly_and_revert_without_replacing_a_renamed_sketch() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(Sketch::default()));
    f.part_change(data, Tx::SetParameter(Parameter::new("span", "12 mm")));
    let doc = doc.uuid();
    let ops = profiles(doc);
    let mut viewer = Window::with_role(f.project().fork_replica(UserId::new()), Role::View);
    let len = viewer.project.log_len();
    viewer.batch(doc, &ops, true, Uuid::new_v4()).unwrap();
    assert_eq!(
        viewer.batch(doc, &ops, false, Uuid::new_v4()),
        Err(Error::ReadOnly)
    );
    assert_eq!(viewer.project.log_len(), len);

    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    for index in 0..2 {
        tamper(&mut w, doc, &ops, index, "tamper_profile");
        tamper(&mut w, doc, &ops, index, "tamper_solver");
    }
    let request = Uuid::new_v4();
    let result = w.batch(doc, &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let step = &current.persistent.steps()[0];
    let Feature::Sketch(sketch) = &step.operation else {
        panic!()
    };
    let [(polygon, shape)] = sketch.polygons.as_slice() else {
        panic!()
    };
    let aliases = &result["result"]["aliases"];
    assert_eq!(json!(polygon), aliases["rim"]["id"]);
    assert_eq!(shape.sides, 6);
    assert_eq!(shape.fit, PolygonFit::Circumscribed);
    let ops = &result["result"]["operations"];
    assert_eq!(ops[1]["center"], aliases["hole"]["id"]);
    assert_eq!(ops[0]["solver"]["status"], "converged");
    assert_eq!(ops[1]["solver"]["status"], "converged");
    for key in [
        &ops[0]["radius_constraint"],
        &ops[1]["x_constraint"],
        &ops[1]["spacing_constraint"],
    ] {
        assert!(step
            .formula(&Input::Dimension(
                serde_json::from_value(key.clone()).unwrap()
            ))
            .is_some());
    }
    let rename = Tx::Rename(Rename {
        id: id(1),
        new_name: "Later".into(),
    });
    let before = f.view();
    let original = before.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut expected = original.persistent.clone();
    expected.apply(rename.clone());
    w.manual(&current, rename);
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&original, &expected);
}

#[test]
fn a_spline_and_its_tube_follow_aliases_and_restore_after_a_numeric_edit() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let doc = doc.uuid();
    let ops = path(doc);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    tamper(&mut w, doc, &ops, 1, "tamper_solver");
    tamper(&mut w, doc, &ops, 4, "tamper_profile");
    tamper(&mut w, doc, &ops, 4, "tamper_solver");
    tamper(&mut w, doc, &ops, 5, "tamper_feature");
    let len = w.project.log_len();
    let request = Uuid::new_v4();
    let result = w.batch(doc, &ops, false, request).unwrap();
    assert_eq!(w.project.log_len(), len + 2);
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let part = current.persistent;
    let aliases = &result["result"]["aliases"];
    let Feature::Sweep(sweep) = &part.steps()[1].operation else {
        panic!()
    };
    assert_eq!(json!(sweep.path_sketch), aliases["rail"]["id"]);
    assert_eq!(json!(sweep.path), json!([aliases["curve"]["id"]]));
    assert_eq!(json!(part.steps()[1].id), aliases["pipe"]["id"]);
    assert_eq!(
        sweep.round,
        Some(RoundProfile {
            diameter: 3.,
            wall: Some(0.4)
        })
    );
    let model = part.build();
    assert!(model.errors.is_empty());
    assert_eq!(model.body_count(), 1);
    assert!(model.shape.volume() > 0.);
    w.undo_batch(key).unwrap();
    assert!(w
        .view()
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .steps()
        .is_empty());
}

fn rail() -> Sketch {
    Sketch {
        points: [(10, 0., 0.), (11, 20., 2.), (12, 40., 0.)]
            .map(|(i, x, y)| {
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: true,
                    },
                )
            })
            .into(),
        entities: vec![(
            id(20),
            SketchEntity::Line {
                start: id(10),
                end: id(12),
            },
        )],
        ..Sketch::default()
    }
}

#[test]
fn equal_ids_in_another_sketch_cannot_substitute_a_point_or_a_path() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    for i in [1, 2] {
        f.step(data, i, Feature::Sketch(rail()));
    }
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let len = w.project.log_len();
    let point = json!({"op":"sketch_edit","document":doc,"as":"fit","edit":{"action":"release_fix","sketch":id(1),"geometry":id(10)}});
    let spline = json!({"op":"sketch_edit","document":doc,"edit":{"action":"spline","sketch":id(2),"through":[{"ref":"fit"},id(11),id(12)]}});
    let line = json!({"op":"sketch_edit","document":doc,"as":"curve","edit":{"action":"construction","sketch":id(1),"entity":id(20),"construction":true}});
    let sweep = json!({"op":"part_edit","document":doc,"edit":{"action":"sweep","name":"Rod","mode":"new_body","path_sketch":id(2),"path":[{"ref":"curve"}],"profile":{"kind":"round","diameter_mm":2}}});
    for ops in [json!([point, spline]), json!([line, sweep])] {
        assert_eq!(
            w.batch(doc.uuid(), &ops, false, Uuid::new_v4())
                .map_err(bare),
            Err(Error::Invalid.at(1))
        );
    }
    assert_eq!(w.project.log_len(), len);
}

fn spline_on_rail(doc: Uuid) -> Value {
    json!({"op":"sketch_edit","document":doc,"as":"wire","edit":{
        "action":"spline","sketch":id(1),"through":[id(10),id(11),id(12)]}})
}

fn rod() -> Sweep {
    Sweep {
        chain: false,
        mode: ExtrudeMode::NewBody,
        path_sketch: id(1),
        path: vec![id(20)],
        round: Some(RoundProfile {
            diameter: 2.,
            wall: Some(0.4),
        }),
        ..Sweep::default()
    }
}

#[test]
fn a_sweep_can_use_a_polygon_in_a_different_sketch_and_skips_no_path_input() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    let doc = doc.uuid();
    let ops = json!([
        {"op":"sketch_edit","document":doc,"as":"section","edit":{"action":"create","name":"Section","plane":"yz"}},
        {"op":"sketch_edit","document":doc,"as":"hex","edit":{
            "action":"regular_polygon","sketch":{"ref":"section"},"x_mm":0,"y_mm":0,
            "sides":6,"fit":"inscribed","radius_mm":2}},
        {"op":"part_edit","document":doc,"as":"beam","edit":{
            "action":"sweep","name":"Beam","mode":"new_body","path_sketch":id(1),
            "path":[id(20)],"profile":{"kind":"sketch","sketch":{"ref":"section"}}}}
    ]);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let request = Uuid::new_v4();
    let result = w.batch(doc, &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let Feature::Sweep(sweep) = &current.persistent.steps()[2].operation else {
        panic!()
    };
    assert_eq!(
        json!(sweep.profile_sketch),
        result["result"]["aliases"]["section"]["id"]
    );
    assert_eq!(sweep.path, vec![id(20)]);
    assert_eq!(sweep.round, None);
    let model = current.persistent.build();
    assert!(model.errors.is_empty());
    assert!((model.shape.volume() - 240. * 3_f64.sqrt()).abs() < 1e-6);
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
    );
}

fn linked_tube(f: &mut Fixture) -> (project::DocumentId, project::DataId, Parameter, Parameter) {
    use modeling_module::{
        expression::{Expression, Units},
        number::Number,
    };

    let (doc, data) = f.document::<ModelingModule>();
    let span = Parameter::new("span", "4 mm");
    let scale = Parameter::new("multiplier", "1");
    for p in [&span, &scale] {
        f.part_change(data, Tx::SetParameter(p.clone()));
    }
    f.step(data, 1, Feature::Sketch(rail()));
    f.step(data, 2, Feature::Sweep(rod()));
    f.part_change(
        data,
        Tx::SetExpression {
            step_id: id(2),
            input: Input::Number(Number::Diameter),
            expression: Some(Expression::new("span * multiplier", Units::default())),
            settled: None,
        },
    );
    (doc, data, span, scale)
}

#[test]
fn a_nested_tube_must_keep_its_bore_on_edit_and_on_revert_with_a_later_override() {
    use super::AssemblyModule;
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    use modeling_module::{
        expression::{Expression, Units},
        number::Number,
    };

    let mut f = Fixture::new();
    let (doc, data, span, scale) = linked_tube(&mut f);
    let (_, places) = f.document::<AssemblyModule>();
    f.place(places, 10, data, 0.);
    let multiplier = |value| AssemblyTransaction::EditInstance {
        id: id(10),
        change: InstanceChange::SetOverrides(
            [(scale.id, Expression::new(value, Units::default()))].into(),
        ),
    };
    f.change(places, multiplier("0.3"));
    let (_, parent) = f.document::<AssemblyModule>();
    f.place(parent, 11, places, 0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let resize = |value: &str| {
        json!([{"op":"part_edit","document":doc,"edit":{
        "action":"edit_parameter","parameter":span.id,"expression":value}}])
    };
    let len = w.project.log_len();
    // A diameter of 2 mm fits a 0.4 mm wall in the source. In the placed
    // tube the outer diameter would be just 0.6 mm.
    assert_eq!(
        w.batch(doc.uuid(), &resize("2 mm"), false, Uuid::new_v4())
            .map_err(bare),
        Err(Error::Invalid.at(0))
    );
    assert_eq!(w.project.log_len(), len);
    w.batch(doc.uuid(), &resize("8 mm"), false, Uuid::new_v4())
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    let refuse = |w: &mut Window| {
        let len = w.project.log_len();
        assert_eq!(w.undo_batch(key).map_err(bare), Err(Error::Invalid));
        assert_eq!(w.project.log_len(), len);
    };
    let set = |w: &mut Window, value| {
        w.manual(
            &w.view().open_data_by_id::<AssemblyModule>(places).unwrap(),
            multiplier(value),
        );
    };
    // A diameter of 1 mm is safe even when the new override is only
    // pending. Revert must preserve the designer's Redo.
    let mut safe = Window::new(w.project.fork_replica(UserId::new()));
    set(&mut safe, "0.25");
    safe.project.undo();
    safe.undo_batch(key).unwrap();
    safe.project.redo();
    let placed = safe.view();
    let overrides = &placed
        .open_data_by_id::<AssemblyModule>(places)
        .unwrap()
        .persistent
        .instance(id(10))
        .unwrap()
        .overrides;
    let tube = placed
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .overridden(overrides);
    let resolved = tube.resolve(&tube.steps()[1], &[]).unwrap();
    assert_eq!(Number::Diameter.get(&resolved.operation), Some(1.));
    assert!(tube.build().errors.is_empty());

    // Redo can also reinsert a whole placement with its own override.
    let mut added = Window::new(w.project.fork_replica(UserId::new()));
    let mut instance = super::common::instance(12, data, 5.);
    instance
        .overrides
        .insert(scale.id, Expression::new("0.15", Units::default()));
    added.manual(
        &added
            .view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap(),
        AssemblyTransaction::AddInstance(instance),
    );
    added.project.undo();
    refuse(&mut added);

    set(&mut w, "0.15");
    refuse(&mut w);
    w.project.undo();
    refuse(&mut w);
    // A second session can remove the placement without clearing the first
    // session's Redo. Its own Undo could still put the placement back.
    let mut hidden = Window::new(w.project.fork_replica(UserId::new()));
    hidden.manual(
        &hidden
            .view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap(),
        AssemblyTransaction::RemoveInstance(id(10)),
    );
    refuse(&mut hidden);
    w.project.redo();
    set(&mut w, "0.25");
    // Undo of 0.25 can still expose 0.15. Undoing both keeps the older
    // value reachable on Redo until a replacement clears that stack.
    refuse(&mut w);
    w.project.undo();
    w.project.undo();
    refuse(&mut w);
    w.project.redo();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent
            .instance(id(10))
            .unwrap()
            .overrides[&scale.id]
            .text,
        "0.15"
    );
    w.project.undo();
    set(&mut w, "0.25");
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
    );
}

#[test]
fn extending_a_new_spline_keeps_the_old_end_and_its_handle_on_reopen() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let mut route = rail();
    for (i, y) in [(13, -20.), (14, 20.)] {
        route.points.push((
            id(i),
            SketchPoint {
                pos: Point2D::new(45., y),
                fixed: true,
            },
        ));
    }
    route.entities[0].1 = SketchEntity::Line {
        start: id(13),
        end: id(14),
    };
    f.step(data, 1, Feature::Sketch(route));
    let ops = json!([
        spline_on_rail(doc.uuid()),
        {"op":"sketch_edit","document":doc,"edit":{
            "action":"extend","sketch":id(1),"entity":{"ref":"wire"},"endpoint":id(12)}}
    ]);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let request = Uuid::new_v4();
    let result = w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let curve = serde_json::from_value(result["result"]["aliases"]["wire"]["id"].clone()).unwrap();
    let now = w.view();
    let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let Feature::Sketch(stored) = &current.persistent.steps()[0].operation else {
        panic!()
    };
    let points = stored.spline_points(curve).unwrap();
    assert_eq!(points.len(), 4);
    assert_eq!(points[2].point, id(12));
    assert!(points[2].handle.is_some());
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
    );
}

#[test]
fn reverting_a_spline_must_preserve_a_later_sweep_even_while_undone() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let mut route = rail();
    route.entities.clear();
    f.step(data, 1, Feature::Sketch(route));
    let ops = json!([spline_on_rail(doc.uuid())]);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let result = w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let curve = serde_json::from_value(result["result"]["aliases"]["wire"]["id"].clone()).unwrap();
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        Tx::Create(Create {
            id: id(2),
            name: "Tube".into(),
            operation: Feature::Sweep(Sweep {
                path: vec![curve],
                ..rod()
            }),
            joins_touching: true,
            before: None,
            folder: None,
            part_number: Some(1),
        }),
    );
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    w.project.undo();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    w.project.redo();
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    assert!(model.errors.is_empty());
    assert_eq!(model.body_count(), 1);
}

#[test]
fn adding_a_profile_cannot_expand_an_existing_whole_sketch_sweep_past_its_limit() {
    use modeling_module::operation::sketch::{Plane, SketchPlane};

    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    let mut section = Sketch {
        plane: SketchPlane::World(Plane::YZ),
        ..Sketch::default()
    };
    for index in 0..16_u32 {
        let center = id(100 + u128::from(index));
        let pos = Point2D::new(f64::from(index) * 4., 0.);
        section
            .points
            .push((center, SketchPoint { pos, fixed: true }));
        section.entities.push((
            id(200 + u128::from(index)),
            SketchEntity::Circle { center, radius: 1. },
        ));
    }
    f.step(data, 2, Feature::Sketch(section));
    f.step(
        data,
        3,
        Feature::Sweep(Sweep {
            profile_sketch: id(2),
            round: None,
            ..rod()
        }),
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let len = w.project.log_len();
    let ops = json!([{"op":"sketch_edit","document":doc,"edit":{
        "action":"regular_polygon","sketch":id(2),"x_mm":64,"y_mm":0,
        "sides":6,"fit":"inscribed","radius_mm":1}}]);
    for preview in [true, false] {
        assert!(over_limit(
            &w.batch(doc.uuid(), &ops, preview, Uuid::new_v4()),
            Some(0)
        ));
        assert_eq!(w.project.log_len(), len);
    }
}

#[test]
fn an_undone_path_repick_still_needs_the_new_spline() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    f.step(data, 2, Feature::Sweep(rod()));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let result = w
        .batch(
            doc.uuid(),
            &json!([spline_on_rail(doc.uuid())]),
            false,
            Uuid::new_v4(),
        )
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    let curve = serde_json::from_value(result["result"]["aliases"]["wire"]["id"].clone()).unwrap();
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        Tx::Edit {
            step_id: id(2),
            change: ModelingChange::Sweep(SweepChange::SetPath(vec![curve])),
        },
    );
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.project.redo();
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let Feature::Sweep(sweep) = &part.persistent.steps()[1].operation else {
        panic!()
    };
    assert_eq!(sweep.path, vec![curve]);
    assert!(part.persistent.build().errors.is_empty());
}

#[test]
fn removing_a_resized_tube_keeps_a_later_name_on_its_path_sketch() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    let mut ops = json!([
        spline_on_rail(doc.uuid()),
        {"op":"part_edit","document":doc,"as":"pipe","edit":{
            "action":"sweep","name":"Pipe","mode":"new_body","path_sketch":id(1),
            "path":[{"ref":"wire"}],"profile":{"kind":"round","diameter_mm":2,"wall_mm":0.4}}},
        {"op":"part_edit","document":doc,"edit":{"action":"number","step":{"ref":"pipe"},"field":"diameter","unit":"mm","value":3}}
    ]);
    let rename = Tx::Rename(Rename {
        id: id(1),
        new_name: "New name".into(),
    });
    let before = f.view();
    let original = before.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut expected = original.persistent.clone();
    expected.apply(rename.clone());
    for field in [
        None,
        Some(json!({"action":"rename","step":{"ref":"pipe"},"name":"Water line"})),
        Some(json!({"action":"suppress","step":{"ref":"pipe"},"suppressed":true})),
    ] {
        ops.as_array_mut().unwrap().truncate(3);
        if let Some(edit) = field {
            ops.as_array_mut()
                .unwrap()
                .push(json!({"op":"part_edit","document":doc,"edit":edit}));
        }
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
        let key = w.project.log().last().unwrap().key();
        w.manual(
            &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
            rename.clone(),
        );
        w.undo_batch(key).unwrap();
        w.check_manual_undo(&original, &expected);
    }
}

#[test]
fn trimming_a_spline_can_still_write_two_short_pieces_with_tangent_arms() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let mut route = rail();
    route.entities.clear();
    for (i, x) in [(30, 10.), (40, 30.)] {
        for (index, y) in [(i + 1, -20.), (i + 2, 20.)] {
            route.points.push((
                id(index),
                SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: true,
                },
            ));
        }
        route.entities.push((
            id(i),
            SketchEntity::Line {
                start: id(i + 1),
                end: id(i + 2),
            },
        ));
    }
    f.step(data, 1, Feature::Sketch(route));
    let ops = json!([
        spline_on_rail(doc.uuid()),
        {"op":"sketch_edit","document":doc,"edit":{
            "action":"trim","sketch":id(1),"entity":{"ref":"wire"},"at_mm":[20,2]}}
    ]);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let Feature::Sketch(stored) = &current.persistent.steps()[0].operation else {
        panic!()
    };
    assert_eq!(
        stored
            .entities
            .iter()
            .filter(
                |(_, e)| matches!(e, SketchEntity::Spline { through, closed:false }
        if through.len()==2 && through.iter().any(|p| p.handle.is_some()))
            )
            .count(),
        2
    );
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
    );
}
