//! Exercise real geometry reads, grant binding and the worker's typed path.
use super::{common::Fixture, AssemblyModule, Error, ModelingModule, UserId, Window};
use crate::bare::bare;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    persistent_data::ModelingTransaction,
    snap::SnapGeometry,
};
use serde_json::{json, Value};
use uuid::Uuid;

#[test]
fn a_part_pick_is_bound_to_the_issuing_grant_document_and_revision() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let (other, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut query = |kind| {
        w.call("geometry", json!({"query":kind,"document":doc}))
            .unwrap()["result"]["items"][0]["selection"]
            .clone()
    };
    let edge = query("edges");
    let face = query("faces");
    let fillet = json!({"op":"part_edit","document":doc,"as":"round","edit":{
        "action":"fillet","name":"Corners","radius_mm":0.1,"edges":[edge]}});
    let len = w.project.log_len();
    for (field, forged) in [
        ("id", json!(Uuid::new_v4())),
        ("id", face["id"].clone()),
        ("snapshot", json!(Uuid::new_v4())),
        ("document", json!(other)),
    ] {
        let mut bad = fillet.clone();
        bad["edit"]["edges"][0][field] = forged;
        assert_eq!(
            w.batch(doc.uuid(), &json!([bad]), false, Uuid::new_v4()),
            Err(Error::Stale.at(0))
        );
    }
    let mut redirected = fillet.clone();
    redirected["document"] = json!(other);
    assert_eq!(
        w.batch(doc.uuid(), &json!([redirected]), false, Uuid::new_v4()),
        Err(Error::Stale.at(0))
    );
    let mut foreign = Window::new(f.project().fork_replica(UserId::new()));
    let fresh = foreign.call("snapshot", json!({"document":doc})).unwrap();
    let mut stolen = fillet.clone();
    stolen["edit"]["edges"][0]["snapshot"] = fresh["snapshot"].clone();
    assert_eq!(
        foreign.batch(doc.uuid(), &json!([stolen]), true, Uuid::new_v4()),
        Err(Error::Stale.at(0))
    );

    let shell = json!({"op":"part_edit","document":doc,"edit":{
        "action":"shell","name":"Walls","thickness_mm":0.1,"faces":[face]}});
    let chamfer = json!({"op":"part_edit","document":doc,"edit":{
        "action":"chamfer","name":"Corners","distance_mm":0.1,"edges":[edge]}});
    for edit in [&fillet, &chamfer, &shell] {
        w.batch(doc.uuid(), &json!([edit]), true, Uuid::new_v4())
            .unwrap();
        let mut resized = edit.clone();
        resized["as"] = json!("tamper_feature");
        assert_eq!(
            w.batch(doc.uuid(), &json!([resized]), false, Uuid::new_v4()),
            Err(Error::Denied.at(0))
        );
    }
    assert_eq!(
        w.batch(doc.uuid(), &json!([fillet, chamfer]), false, Uuid::new_v4())
            .map_err(bare),
        Err(Error::Stale.at(1))
    );
    assert_eq!(w.project.log_len(), len);

    let rename = json!({"op":"part_edit","document":doc,"edit":{
        "action":"rename","step":{"ref":"round"},"name":"Rounded edge"}});
    let mut redirected = rename.clone();
    redirected["as"] = json!("redirect_alias");
    assert_eq!(
        w.batch(
            doc.uuid(),
            &json!([fillet, redirected]),
            false,
            Uuid::new_v4()
        ),
        Err(Error::Denied.at(1))
    );
    assert_eq!(w.project.log_len(), len);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &json!([fillet, rename]), false, request)
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .steps()[2]
            .name,
        "Rounded edge"
    );
    assert_eq!(
        w.batch(doc.uuid(), &json!([shell]), false, Uuid::new_v4()),
        Err(Error::Stale.at(0))
    );
    w.reopen();
    assert!(super::revert::committed(&w.project, request));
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
fn staged_joint_picks_cannot_move_to_another_placement_or_outlive_a_source_edit() {
    let mut f = Fixture::new();
    let (part, data) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, data, 0.);
    f.place(assembly, 11, data, 2.);
    f.place(assembly, 12, data, 4.);
    let first = Uuid::from_u128(10);
    let second = Uuid::from_u128(11);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let page = w
        .call(
            "geometry",
            json!({"query":"faces","document":doc,"path":[first]}),
        )
        .unwrap();
    let pick = &page["result"]["items"][0]["selection"];
    let joint = json!({"op":"assembly_edit","document":doc,"as":"hinge","edit":{
        "action":"create_joint","first":first,"second":second,"kind":"revolute","axis":"z","flip":true,"picks":[pick]}});
    let len = w.project.log_len();
    for (field, forged) in [("path", json!([second])), ("kind", json!("edge"))] {
        let mut bad = joint.clone();
        bad["edit"]["picks"][0][field] = forged;
        assert_eq!(
            w.batch(doc.uuid(), &json!([bad]), false, Uuid::new_v4()),
            Err(Error::Stale.at(0))
        );
    }
    let resize = json!({"op":"part_edit","document":part,"edit":{
        "action":"number","step":Uuid::from_u128(2),"field":"depth","value":2.,"unit":"mm"}});
    assert_eq!(
        w.batch(doc.uuid(), &json!([resize, joint]), false, Uuid::new_v4()),
        Err(Error::Stale.at(1))
    );
    assert_eq!(w.project.log_len(), len);
    let mut extra = joint.clone();
    extra["as"] = json!("extra_move");
    assert_eq!(
        w.batch(doc.uuid(), &json!([extra]), false, Uuid::new_v4()),
        Err(Error::Denied.at(0))
    );
    assert_eq!(w.project.log_len(), len);
    let revision = &page["revision"];
    let request = Uuid::new_v4();
    let start = w
        .call(
            "stage_chunk",
            json!({"revision":revision,"request_id":request,
        "index":0,"operations":[joint]}),
        )
        .unwrap();
    let rename = json!({"op":"assembly_edit","document":doc,"edit":{
        "action":"rename_joint","joint":{"ref":"hinge"},"name":"Hinge"}});
    w.call(
        "stage_chunk",
        json!({"revision":revision,"request_id":request,"index":1,"operations":[rename]}),
    )
    .unwrap();
    assert_eq!(w.project.log_len(), len);
    w.call(
        "finalize_batch",
        json!({"revision":revision,"request_id":request,"job":start["result"]["job"],"chunks":2}),
    )
    .unwrap();
    let view = w.view();
    let placed = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let j = &placed.persistent.joints()[0];
    assert_eq!(j.name, "Hinge");
    let snap = j.first.as_ref().unwrap();
    assert_eq!(snap.instance, first);
    assert!(matches!(snap.at, SnapGeometry::FaceCenter(_)));
    let page = w
        .call(
            "geometry",
            json!({"query":"faces","document":doc,"path":[second]}),
        )
        .unwrap();
    let next = &page["result"]["items"][0]["selection"];
    let repick = json!({"op":"assembly_edit","document":doc,"edit":{
        "action":"repick_snap","joint":j.id,"side":"second","instance":second,"picks":[next]}});
    w.batch(doc.uuid(), &json!([repick]), true, Uuid::new_v4())
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent
    );
}

#[test]
fn one_batch_joins_a_whole_row_with_the_picks_of_one_snapshot() {
    let mut f = Fixture::new();
    let (part, data) = f.part(0.);
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(data, ModelingTransaction::SetParameter(depth.clone()));
    let reads = ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("depth", Units::default())),
        settled: None,
    };
    f.modeling(data, reads);
    let (doc, assembly) = f.document::<AssemblyModule>();
    let row = [10, 11, 12, 13].map(Uuid::from_u128);
    for (id, x) in [(10, 0.), (11, 5.), (12, 10.), (13, 15.)] {
        f.place(assembly, id, data, x);
        let change = assembly_module::assembly::InstanceChange::SetGrounded(id == 10);
        let id = Uuid::from_u128(id);
        let grounded = assembly_module::assembly::AssemblyTransaction::EditInstance { id, change };
        f.change(assembly, grounded);
    }
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut snapshot = Value::Null;
    // The first face and the one across from it.
    let picks = row.map(|id| {
        let mut asked = json!({"query":"faces","document":doc,"path":[id]});
        if !snapshot.is_null() {
            asked["snapshot"] = snapshot.clone();
        }
        let page = w.call("geometry", asked).unwrap();
        snapshot = page["snapshot"].clone();
        let faces = page["result"]["items"].as_array().unwrap();
        [&faces[0], &faces[5]].map(|face| face["selection"].clone())
    });
    let edit = |edit: Value| json!({"op":"assembly_edit","document":doc,"edit":edit});
    let joint = |n: usize| {
        edit(
            json!({"action":"create_joint","first":row[n],"second":row[n + 1],"kind":"rigid",
            "axis":"z","flip":false,"picks":[picks[n][1],picks[n + 1][0]]}),
        )
    };
    let start = w.project.log_len();
    // What a batch does to a part before the joint still ends the picks on it.
    let deeper = [row[0], row[1]].map(|id| {
        edit(json!({"action":"set_override","instance":id,
            "parameter":depth.id,"expression":"3 mm"}))
    });
    let renamed = edit(json!({"action":"rename_instance","instance":row[0],"name":"Foot"}));
    let resize = json!({"op":"part_edit","document":part,"edit":{
        "action":"edit_parameter","parameter":depth.id,"expression":"2 mm"}});
    for [first, second] in [deeper, [renamed, resize]] {
        let ops = json!([first, second, joint(0)]);
        let refused = w.batch(doc.uuid(), &ops, false, Uuid::new_v4());
        assert_eq!(refused, Err(Error::Stale.at(2)), "{ops}");
    }
    assert_eq!(w.project.log_len(), start);

    let ops = json!([joint(0), joint(1), joint(2)]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let view = w.view();
    let placed = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let joints = placed.persistent.joints();
    assert_eq!(joints.len(), 3);
    for snap in joints.iter().flat_map(|j| [&j.first, &j.second]) {
        let at = &snap.as_ref().unwrap().at;
        assert!(matches!(at, SnapGeometry::FaceCenter(_)), "{at:?}");
    }
}

#[test]
fn view_can_preview_a_pick_but_cannot_write_or_stage_it() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let target = w.auth.get(w.channel).unwrap().target.clone();
    w.channel = Uuid::new_v4();
    w.auth.connect(w.channel, "Reader".into());
    w.auth
        .approve(
            w.channel,
            &target,
            desktop_mcp::policy::Role::View,
            super::Open {
                project: &mut w.project,
                cache: &w.cache,
                reg: &modules::registry(),
            },
            || true,
        )
        .unwrap();
    let len = w.project.log_len();
    let page = w
        .call("geometry", json!({"query":"edges","document":doc}))
        .unwrap();
    let pick = &page["result"]["items"][0]["selection"];
    let ops = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"fillet","name":"Corners","radius_mm":0.1,"edges":[pick]}}]);
    w.batch(doc.uuid(), &ops, true, Uuid::new_v4()).unwrap();
    assert_eq!(
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
        Err(Error::ReadOnly)
    );
    assert_eq!(
        w.call(
            "stage_chunk",
            json!({"revision":page["revision"],"request_id":Uuid::new_v4(),
        "index":0,"operations":ops})
        ),
        Err(Error::ReadOnly)
    );
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn overrides_and_renames_follow_the_placement_alias_and_revert_after_reopen() {
    use modeling_module::expression::Parameter;
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let depth = Parameter::new("depth", "1 mm");
    f.part_change(
        part,
        super::ModelingTransaction::SetParameter(depth.clone()),
    );
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    f.place(assembly, 11, part, 2.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let first = Uuid::from_u128(10);
    let second = Uuid::from_u128(11);
    let rename = json!({"op":"assembly_edit","document":doc,"as":"placed","edit":{
        "action":"rename_instance","instance":first,"name":"Wall"}});
    let set = json!({"op":"assembly_edit","document":doc,"edit":{
        "action":"set_override","instance":{"ref":"placed"},"parameter":depth.id,"expression":"4 mm"}});
    w.batch(doc.uuid(), &json!([rename, set]), false, Uuid::new_v4())
        .unwrap();
    let view = w.view();
    let a = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .unwrap()
        .persistent;
    let wall = a.instance(first).unwrap();
    assert_eq!(wall.name, "Wall");
    assert_eq!(wall.overrides[&depth.id].text, "4 mm");
    assert!(a.instance(second).unwrap().overrides.is_empty());
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let reset = json!({"op":"assembly_edit","document":doc,"edit":{
        "action":"reset_override","instance":first,"parameter":depth.id}});
    w.batch(doc.uuid(), &json!([reset]), true, Uuid::new_v4())
        .unwrap();
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent
    );
}

#[test]
fn rectangle_and_overall_dimensions_use_only_their_resolved_targets() {
    use super::DrawingModule;

    let mut f = Fixture::new();
    let (part, model) = f.part(0.);
    let (doc, data) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([
        {"op":"sketch_edit","document":part,"as":"profile","edit":{
            "action":"create","name":"Outline","plane":"xy"}},
        {"op":"sketch_edit","document":part,"as":"anchor","edit":{
            "action":"rectangle","sketch":{"ref":"profile"},"anchor":"center",
            "xy_mm":[0.,0.],"width_mm":20.,"height_mm":15.}},
        {"op":"drawing_edit","document":doc,"as":"page","edit":{
            "action":"start_sheet","source_document":part,"direction":"front"}},
        {"op":"drawing_edit","document":doc,"as":"top","edit":{
            "action":"add_base","sheet":{"ref":"page"},"source_document":part,
            "direction":"top","at_mm":[80.,80.]}},
        {"op":"drawing_edit","document":doc,"as":"dim","edit":{
            "action":"add_dimension","sheet":{"ref":"page"},"view":{"ref":"top"},
            "picks":{"overall":"width"}}},
        {"op":"drawing_edit","document":doc,"edit":{
            "action":"repick_dimension","sheet":{"ref":"page"},"dimension":{"ref":"dim"},
            "picks":{"overall":"height"}}}
    ]);
    w.batch(part.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let after = w.view();
    let drawing = after.open_data_by_id::<DrawingModule>(data).unwrap();
    let page = &drawing.persistent.sheets()[0];
    assert_eq!(page.dimensions().len(), 1);
    assert_eq!(page.dimensions()[0].view, page.views()[1].id);
    w.undo_batch(key).unwrap();
    let restored = w.view();
    assert!(restored
        .open_data_by_id::<DrawingModule>(data)
        .unwrap()
        .persistent
        .sheets()
        .is_empty());
    assert_eq!(
        restored
            .open_data_by_id::<ModelingModule>(model)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(model)
            .unwrap()
            .persistent
    );
}

// Older saved sketches have no SettleCopies until an edit affects nested patterns.
fn old_pattern(f: &mut Fixture) -> (Uuid, project::DataId, Uuid) {
    use modeling_module::{
        expression::{Expression, Parameter, Units},
        number::Input,
        operation::{
            sketch::{
                DistanceAxis, Point2D, Sketch, SketchChange as C, SketchConstraint, SketchEntity,
                SketchPoint, X_AXIS,
            },
            sketch_pattern::{mixed_copy_id, PatternKind, PatternRow, SketchPattern},
            ModelingOperation, Operation,
        },
        persistent_data::{Create, ModelingTransaction as Tx},
    };

    let (doc, data) = f.document::<ModelingModule>();
    let id = |n: u128| Uuid::from_u128(n << 100 | n << 20);
    let point = |n, x, y| C::AddPoint {
        id: id(n),
        point: SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    };
    let line = |n, start, end| C::AddEntity {
        id: id(n),
        entity: SketchEntity::Line { start, end },
    };
    let pattern = |n, source, spacing| C::SetPattern {
        id: id(n),
        pattern: SketchPattern::new(
            vec![id(source)],
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count: 2,
                    spacing,
                },
                second: None,
            },
        ),
    };
    let mut sketch = Sketch::default();
    for change in [
        point(1, 0., 0.),
        point(2, 10., 0.),
        line(11, id(1), id(2)),
        pattern(21, 11, 50.),
        point(3, 60., 20.),
        line(12, mixed_copy_id(id(21), id(2), 1), id(3)),
        pattern(22, 12, 100.),
        C::AddConstraint {
            id: id(41),
            constraint: SketchConstraint::Distance {
                a: id(1),
                b: id(2),
                value: 10.,
                axis: DistanceAxis::Aligned,
            },
        },
    ] {
        sketch.apply_change(change);
    }
    let parameter = Parameter::new("long", "10");
    let target = parameter.id;
    for tx in [
        Tx::Create(Create {
            id: id(900),
            before: None,
            name: "Pattern".into(),
            operation: ModelingOperation::Sketch(sketch),
            part_number: None,
            folder: None,
            joins_touching: true,
        }),
        Tx::SetParameter(parameter),
        Tx::SetExpression {
            step_id: id(900),
            input: Input::Dimension(id(41)),
            expression: Some(Expression::new("long", Units::default())),
            settled: None,
        },
    ] {
        f.part_change(data, tx);
    }
    (doc.uuid(), data, target)
}

#[test]
fn parameter_edits_settle_only_the_required_nested_copies() {
    use modeling_module::operation::ModelingOperation;
    let mut f = Fixture::new();
    let (doc, data, parameter) = old_pattern(&mut f);
    let op = json!({"op":"part_edit","document":doc,"edit":{
        "action":"edit_parameter","parameter":parameter,"expression":"17"}});
    let mut preview = Window::new(f.project().fork_replica(UserId::new()));
    for edit in [
        json!({"action":"remove_parameter","parameter":parameter}),
        json!({"action":"rename_parameter","parameter":parameter,"name":"span"}),
        json!({"action":"add_parameter","name":"gap","expression":"3"}),
    ] {
        let ops = json!([{"op":"part_edit","document":doc,"edit":edit}]);
        preview.batch(doc, &ops, true, Uuid::new_v4()).unwrap();
    }
    for staged in [false, true] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let mut forged = op.clone();
        forged["as"] = json!("duplicate_settle");
        let len = w.project.log_len();
        assert_eq!(
            w.batch(doc, &json!([forged]), false, Uuid::new_v4()),
            Err(Error::Denied.at(0))
        );
        assert_eq!(w.project.log_len(), len);
        let request = Uuid::new_v4();
        if staged {
            let revision = w.call("snapshot", json!({"document":doc})).unwrap()["revision"].clone();
            let first = w
                .call(
                    "stage_chunk",
                    json!({"revision":revision,"request_id":request,"index":0,"operations":[op]}),
                )
                .unwrap();
            w.call("finalize_batch",json!({"revision":revision,"request_id":request,"job":first["result"]["job"],"chunks":1})).unwrap();
        } else {
            w.batch(doc, &json!([op]), false, request).unwrap();
        }
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        let view = w.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        assert!(
            matches!(&part.persistent.steps()[0].operation, ModelingOperation::Sketch(s) if s.settles)
        );
        assert_eq!(part.persistent.parameters()[0].expression.text, "17");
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
}

#[test]
fn a_source_edit_cannot_close_a_cycle_through_an_unused_placement_override() {
    use modeling_module::expression::Parameter;

    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    // Neither parameter feeds a step, so the geometry builds even with the cycle.
    let width = Parameter::new("width", "10 mm");
    let height = Parameter::new("height", "20 mm");
    for parameter in [&width, &height] {
        f.part_change(
            part,
            super::ModelingTransaction::SetParameter(parameter.clone()),
        );
    }
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let set = json!({"op":"assembly_edit","document":doc,"edit":{
        "action":"set_override","instance":Uuid::from_u128(10),"parameter":width.id,"expression":"height"}});
    let source_edit = json!({"op":"part_edit","document":source,"edit":{
        "action":"edit_parameter","parameter":height.id,"expression":"width"}});
    for op in [&set, &source_edit] {
        w.batch(doc.uuid(), &json!([op]), true, Uuid::new_v4())
            .unwrap();
    }
    let len = w.project.log_len();
    for preview in [true, false] {
        let result = w.batch(
            doc.uuid(),
            &json!([set, source_edit]),
            preview,
            Uuid::new_v4(),
        );
        assert!(matches!(result, Err(Error::Design(_))), "{result:?}");
        assert_eq!(w.project.log_len(), len);
    }
    // A later batch editing only the source must check the same dependent.
    w.batch(doc.uuid(), &json!([set]), false, Uuid::new_v4())
        .unwrap();
    let len = w.project.log_len();
    assert!(matches!(
        w.batch(source.uuid(), &json!([source_edit]), false, Uuid::new_v4()),
        Err(Error::Design(_))
    ));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn an_existing_override_error_neither_blocks_repairs_nor_masks_a_new_failure() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    use modeling_module::expression::{Expression, Parameter, Units};

    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let width = Parameter::new("width", "10 mm");
    let height = Parameter::new("height", "20 mm");
    for parameter in [&width, &height] {
        f.part_change(
            part,
            super::ModelingTransaction::SetParameter(parameter.clone()),
        );
    }
    let (doc, assembly) = f.document::<AssemblyModule>();
    for (instance, x, expression) in [(10, 0., "missing"), (11, 2., "height * 2")] {
        f.place(assembly, instance, part, x);
        f.change(
            assembly,
            AssemblyTransaction::EditInstance {
                id: Uuid::from_u128(instance),
                change: InstanceChange::SetOverrides(
                    [(width.id, Expression::new(expression, Units::default()))].into(),
                ),
            },
        );
    }
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let edit = |expression: &str| {
        json!({"op":"part_edit","document":source,"edit":{
        "action":"edit_parameter","parameter":height.id,"expression":expression}})
    };
    // An unchanged failure on the first placement stays private.
    let reply = w
        .batch(source.uuid(), &json!([edit("30 mm")]), true, Uuid::new_v4())
        .unwrap();
    assert_eq!(reply["result"]["diagnostics"], json!([]));
    // Both changes are valid in the source but invalid on the second placement.
    for value in ["width", "600000 mm"] {
        assert!(matches!(
            w.batch(source.uuid(), &json!([edit(value)]), true, Uuid::new_v4()),
            Err(Error::Design(_))
        ));
    }
    // A deleted parameter leaves a stored but inactive override.
    let remove = json!({"op":"part_edit","document":source,"edit":{
        "action":"remove_parameter","parameter":width.id}});
    w.batch(source.uuid(), &json!([remove]), true, Uuid::new_v4())
        .unwrap();
    let reset = json!({"op":"assembly_edit","document":doc,"edit":{
        "action":"reset_override","instance":Uuid::from_u128(10),"parameter":width.id}});
    w.batch(doc.uuid(), &json!([reset]), false, Uuid::new_v4())
        .unwrap();
}
