//! Exercise the real typed planner, grant and compensation for Part and sketch edits.
use super::{
    common::Fixture, revert, Call, Dispatch, Error, ModelingModule, ModelingTransaction, Rename,
    Role, UserId, Window,
};
use crate::bare::bare;
use modeling_module::operation::{
    sketch::{Point2D, Sketch, SketchPoint},
    ModelingOperation,
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

fn profiles(doc: Uuid) -> Value {
    json!([
        {"op":"part_edit","document":doc,"edit":{"action":"add_parameter","name":"span","expression":"8 mm"}},
        {"op":"sketch_edit","document":doc,"as":"lower","edit":{"action":"create","name":"Bottom","plane":"xy"}},
        {"op":"sketch_edit","document":doc,"as":"center","edit":{"action":"round_profile","sketch":{"ref":"lower"},"x_mm":0,"y_mm":0,"radius_mm":"span / 2"}},
        {"op":"sketch_edit","document":doc,"as":"upper","edit":{"action":"create","name":"Top","plane":"xy","offset_mm":10}},
        {"op":"sketch_edit","document":doc,"edit":{"action":"round_profile","sketch":{"ref":"upper"},"x_mm":0,"y_mm":0,"radius_mm":2}},
        {"op":"part_edit","document":doc,"as":"cone","edit":{"action":"loft","name":"Reducer","sections":[{"ref":"lower"},{"ref":"upper"}],"mode":"new_body"}},
        {"op":"part_edit","document":doc,"edit":{"action":"move","name":"Shift","body_step":{"ref":"cone"},"translation_mm":[3,0,0]}},
        {"op":"part_edit","document":doc,"edit":{"action":"scale","name":"Shrink","body_steps":[{"ref":"cone"}],"factor":0.8,"center":"bodies"}}
    ])
}

#[test]
fn round_sketch_and_solid_edits_reject_redirected_writes_then_revert_after_reopen() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let doc = doc.uuid();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = profiles(doc);
    let len = w.project.log_len();
    for index in [2, 5, 6, 7] {
        let mut bad = ops.clone();
        bad[index]["as"] = if index == 2 {
            json!("tamper_solver")
        } else {
            json!("tamper_feature")
        };
        assert_eq!(
            w.batch(doc, &bad, false, Uuid::new_v4()),
            Err(Error::Denied.at(index))
        );
    }
    let mut duplicate = ops.clone();
    duplicate[5]["edit"]["sections"][1] = json!({"ref":"lower"});
    assert!(w.batch(doc, &duplicate, false, Uuid::new_v4()).is_err());
    let preview = w.batch(doc, &ops, true, Uuid::new_v4()).unwrap();
    assert_eq!(w.project.log_len(), len);
    let request = Uuid::new_v4();
    let saved = w.batch(doc, &ops, false, request).unwrap();
    // What a write adds has the IDs of its preview, so it takes the models built for that.
    assert_eq!(
        saved["result"]["aliases"]["cone"],
        preview["result"]["aliases"]["cone"]
    );
    assert_eq!(w.project.log_len(), len + 2);
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let steps = part.persistent.steps();
    assert_eq!(steps.len(), 5);
    assert_eq!(json!(steps[2].id), saved["result"]["aliases"]["cone"]["id"]);
    assert!(matches!(steps[2].operation, ModelingOperation::Loft(_)));
    assert!(matches!(steps[3].operation, ModelingOperation::Move(_)));
    assert!(matches!(steps[4].operation, ModelingOperation::Scale(_)));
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
fn move_uses_the_selected_bodys_pivot_before_each_translation() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.cube(data, 7., 3);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([
        {"op":"part_edit","document":doc,"edit":{"action":"move","name":"Raise","body_step":Uuid::from_u128(4),"translation_mm":[0,0,3]}},
        {"op":"part_edit","document":doc,"edit":{"action":"move","name":"Slide","body_step":Uuid::from_u128(4),"translation_mm":[1,0,0]}}
    ]);
    let len = w.project.log_len();
    for index in [0, 1] {
        let mut bad = ops.clone();
        bad[index]["as"] = json!("tamper_pivot");
        assert_eq!(
            w.batch(doc.uuid(), &bad, false, Uuid::new_v4()),
            Err(Error::Denied.at(index))
        );
    }
    assert_eq!(w.project.log_len(), len);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    for (i, z) in [(4, 0.5), (5, 3.5)] {
        let ModelingOperation::Move(movement) = &part.persistent.steps()[i].operation else {
            panic!()
        };
        assert!(movement
            .pivot
            .iter()
            .zip([7.5, 0.5, z])
            .all(|(value, expected)| (*value - expected).abs() < 1e-8));
    }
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
fn combine_cannot_keep_a_tool_without_being_asked() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.cube(data, 3., 3);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([
        {"op":"part_edit","document":doc,"edit":{"action":"move","name":"Fit","body_step":Uuid::from_u128(4),"translation_mm":[-2.5,0,0]}},
        {"op":"part_edit","document":doc,"as":"cut","edit":{"action":"combine","name":"Trim","target_step":Uuid::from_u128(2),"tool_steps":[Uuid::from_u128(4)],"mode":"subtract","keep_tools":false}}
    ]);
    let mut bad = ops.clone();
    bad[1]["as"] = json!("tamper_feature");
    let len = w.project.log_len();
    assert_eq!(
        w.batch(doc.uuid(), &bad, false, Uuid::new_v4()),
        Err(Error::Denied.at(1))
    );
    assert_eq!(w.project.log_len(), len);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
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
fn point_and_coordinate_changes_restore_the_existing_sketch() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, ModelingOperation::Sketch(Sketch::default()));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let sketch = Uuid::from_u128(1);
    let setup = json!([
        {"op":"sketch_edit","document":doc,"edit":{"action":"round_profile","sketch":sketch,"x_mm":0,"y_mm":4,"radius_mm":2}},
        {"op":"sketch_edit","document":doc,"edit":{"action":"point","sketch":sketch,"fixed":true,"xy_mm":[9,1]}}
    ]);
    let result = w.batch(doc.uuid(), &setup, false, Uuid::new_v4()).unwrap();
    let original = w.view();
    let items = &result["result"]["operations"];
    let ops = json!([
        {"op":"sketch_edit","document":doc,"as":"offset","edit":{"action":"set_coordinate","sketch":sketch,"constraint":items[0]["x_constraint"],"offset_mm":-5}},
        {"op":"sketch_edit","document":doc,"as":"released","edit":{"action":"release_fix","sketch":sketch,"geometry":items[1]["object"]}},
        {"op":"sketch_edit","document":doc,"edit":{"action":"move_point","sketch":sketch,"point":{"ref":"released"},"xy_mm":[6,2]}}
    ]);
    for index in [0, 1, 2] {
        let mut bad = ops.clone();
        bad[index]["as"] = json!("tamper_solver");
        assert_eq!(
            w.batch(doc.uuid(), &bad, false, Uuid::new_v4()),
            Err(Error::Denied.at(index))
        );
    }
    let result = w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    assert_eq!(
        result["result"]["aliases"]["offset"]["id"],
        items[0]["x_constraint"]
    );
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let original = original.open_data_by_id::<ModelingModule>(data).unwrap();
    let rename = ModelingTransaction::Rename(Rename {
        id: sketch,
        new_name: "Later".into(),
    });
    let mut expected = original.persistent.clone();
    expected.apply(rename.clone());
    w.manual(&original, rename);
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&original, &expected);
}

#[test]
fn a_point_alias_cannot_select_an_identically_named_point_in_another_sketch() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    // Both points and the second sketch step intentionally reuse one UUID.
    let point = Uuid::from_u128(2);
    for (id, fixed) in [(1, true), (2, false)] {
        f.step(
            data,
            id,
            ModelingOperation::Sketch(Sketch {
                points: vec![(
                    point,
                    SketchPoint {
                        pos: Point2D::new(0., 4.),
                        fixed,
                    },
                )],
                ..Sketch::default()
            }),
        );
    }
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let first = Uuid::from_u128(1);
    let release = json!({"op":"sketch_edit","document":doc,"as":"released","edit":{"action":"release_fix","sketch":first,"geometry":point}});
    let len = w.project.log_len();
    for edit in [
        json!({"action":"move_point","point":{"ref":"released"},"xy_mm":[5,7]}),
        json!({"action":"circle","center":{"ref":"released"},"radius_mm":2}),
        json!({"action":"constrain","relation":{"kind":"fix","geometry":{"ref":"released"}}}),
    ] {
        let mut ops = json!([release, {"op":"sketch_edit","document":doc,"edit":edit}]);
        ops[1]["edit"]["sketch"] = json!(point);
        assert_eq!(
            w.batch(doc.uuid(), &ops, false, Uuid::new_v4())
                .map_err(bare),
            Err(Error::Invalid.at(1))
        );
        ops[1]["edit"]["sketch"] = json!(first);
        w.batch(doc.uuid(), &ops, true, Uuid::new_v4()).unwrap();
    }
    let rename = json!({"op":"part_edit","document":doc,"edit":{"action":"rename","step":{"ref":"released"},"name":"Other"}});
    assert_eq!(
        w.batch(doc.uuid(), &json!([release, rename]), false, Uuid::new_v4())
            .map_err(bare),
        Err(Error::Invalid.at(1))
    );
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn advanced_actions_honor_view_and_own_branch_grants_and_cannot_outlive_a_revision() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let ops = json!([{"op":"part_edit","document":doc,"edit":{"action":"move","name":"Shift","body_step":Uuid::from_u128(2),"translation_mm":[3,0,0]}}]);
    let mut viewer = Window::with_role(f.project().fork_replica(UserId::new()), Role::View);
    let len = viewer.project.log_len();
    viewer
        .batch(doc.uuid(), &ops, true, Uuid::new_v4())
        .unwrap();
    assert_eq!(
        viewer.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
        Err(Error::ReadOnly)
    );
    assert_eq!(viewer.project.log_len(), len);
    let mut own = Window::with_role(f.project().fork_replica(UserId::new()), Role::Own);
    let branch = own.auth.get(own.channel).unwrap().target.branch;
    let result = own.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    assert_eq!(result["branch"], json!(branch));
    let reg = modules::registry();
    let branch_view = own.project.create_view_at(&reg, branch, u64::MAX).unwrap();
    assert_eq!(
        branch_view
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .steps()
            .len(),
        3
    );
    assert_eq!(
        own.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .steps()
            .len(),
        2
    );

    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let page = w.call("snapshot", json!({"document":doc})).unwrap();
    let args = json!({"grant":page["grant"],"revision":page["revision"],"request_id":Uuid::new_v4(),"operations":ops});
    let call = Call::parse("batch", args.clone()).unwrap();
    let Dispatch::Run(work) = w
        .auth
        .begin(w.channel, &w.project, &w.cache, &reg, call)
        .unwrap()
    else {
        unreachable!()
    };
    let done = work.run(|_, _| unreachable!());
    let view = w.view();
    w.manual(
        &view.open_data_by_id::<ModelingModule>(data).unwrap(),
        ModelingTransaction::Rename(Rename {
            id: Uuid::from_u128(2),
            new_name: "New name".into(),
        }),
    );
    let len = w.project.log_len();
    assert_eq!(
        w.auth
            .finish(w.channel, &mut w.project, &w.cache, &reg, done, || true),
        Err(Error::Stale)
    );
    assert_eq!(w.call("batch", args), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
}
