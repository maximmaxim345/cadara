//! An exploded view belongs to its Assembly. A Drawing can only refer to it.
use super::{
    common::{self, Fixture},
    revert, AssemblyModule, DrawingModule, Error, UserId, Window,
};
use crate::bare::bare;
use assembly_module::{assembly::AssemblyTransaction as A, explosion::ExplosionChange as Field};
use drawing_module::{DrawingTransaction as D, ViewChange};
use module::DataSection;
use project::DataId;
use serde_json::{json, Value};
use uuid::Uuid;

fn assembly(f: &mut Fixture) -> (Uuid, DataId) {
    let (_, part) = f.part(0.);
    let (doc, data) = f.document::<AssemblyModule>();
    f.place(data, 10, part, 0.);
    f.place(data, 11, part, 4.);
    (doc.uuid(), data)
}

fn create(doc: Uuid) -> Value {
    json!({"op":"assembly_edit","document":doc,"as":"apart","edit":{"action":"create_explosion","name":"Lid off","instances":[Uuid::from_u128(10)],"translation_mm":[0,0,20]}})
}

#[test]
fn explosion_steps_change_only_the_requested_motion_and_revert_as_one_batch() {
    let mut f = Fixture::new();
    let (doc, data) = assembly(&mut f);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([
        create(doc),
        {"op":"assembly_edit","document":doc,"as":"slide","edit":{"action":"add_step","explosion":{"ref":"apart"},"instances":[Uuid::from_u128(11)],"translation_mm":[3,4,0]}},
        {"op":"assembly_edit","document":doc,"as":"edited","edit":{"action":"edit_step","explosion":{"ref":"apart"},"step":{"ref":"slide"},"instances":[Uuid::from_u128(11)],"translation_mm":[12,0,0]}},
        {"op":"assembly_edit","document":doc,"edit":{"action":"rename_explosion","explosion":{"ref":"apart"},"name":"Cover off"}},
        {"op":"assembly_edit","document":doc,"edit":{"action":"set_trails","explosion":{"ref":"apart"},"trails":false}}
    ]);
    let len = w.project.log_len();
    for index in [0, 1, 2] {
        let mut bad = ops.clone();
        bad[index]["as"] = json!("tamper_explosion");
        assert_eq!(
            w.batch(doc, &bad, false, Uuid::new_v4()),
            Err(Error::Denied.at(index))
        );
    }
    let remove = json!({"op":"assembly_edit","document":doc,"edit":{"action":"remove_step","explosion":{"ref":"apart"},"step":{"ref":"edited"}}});
    let mut stale = ops.clone();
    stale
        .as_array_mut()
        .unwrap()
        .extend([remove.clone(), remove]);
    assert_eq!(
        w.batch(doc, &stale, false, Uuid::new_v4()),
        Err(Error::Stale.at(6))
    );
    let missing = json!([create(doc), {"op":"assembly_edit","document":doc,"edit":{"action":"remove_instance","instance":Uuid::from_u128(10)}}]);
    assert!(w.batch(doc, &missing, false, Uuid::new_v4()).is_err());
    w.batch(doc, &ops, true, Uuid::new_v4()).unwrap();
    assert_eq!(w.project.log_len(), len);
    let request = Uuid::new_v4();
    let result = w.batch(doc, &ops, false, request).unwrap();
    assert_eq!(w.project.log_len(), len + 2);
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let before = f.view();
    let original = before
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent;
    let now = w.view();
    let saved = now
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent;
    assert_eq!(saved.instances(), original.instances());
    let explosion = &saved.explosions()[0];
    assert_eq!(
        json!(explosion.id),
        result["result"]["aliases"]["apart"]["id"]
    );
    assert_eq!(explosion.name, "Cover off");
    assert!(!explosion.trails);
    assert_eq!(explosion.steps.len(), 2);
    assert_eq!(explosion.steps[1].distance.to_bits(), 12f64.to_bits());
    assert_eq!(
        json!(explosion.steps[1].id),
        result["result"]["aliases"]["edited"]["id"]
    );
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .persistent,
        original
    );
}

#[test]
fn reverting_steps_preserves_an_independent_name_and_refuses_a_later_step_redo() {
    let mut f = Fixture::new();
    let (doc, data) = assembly(&mut f);
    let id = Uuid::new_v4();
    f.change(data, common::pulled_apart(id, 10, [2., 0., 0.]));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let setup = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"add_step","explosion":id,"instances":[Uuid::from_u128(11)],"translation_mm":[0,0,3]}}]);
    let result = w.batch(doc, &setup, false, Uuid::new_v4()).unwrap();
    let original = w.view();
    let original = original.open_data_by_id::<AssemblyModule>(data).unwrap();
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"remove_step","explosion":id,"step":result["result"]["operations"][0]["id"]}}]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let name = A::EditExplosion {
        id,
        change: Field::Rename("Manual".into()),
    };
    let mut expected = original.persistent.clone();
    expected.apply(name.clone());
    w.manual(&original, name);
    let mut conflict = Window::new(w.project.fork_replica(UserId::new()));
    let mut steps = original.persistent.explosion(id).unwrap().steps.clone();
    steps[0].distance = 6.;
    conflict.manual(
        &original,
        A::EditExplosion {
            id,
            change: Field::SetSteps(steps),
        },
    );
    assert_eq!(conflict.undo_batch(key), Err(Error::Stale));
    conflict.project.undo();
    assert_eq!(conflict.undo_batch(key), Err(Error::Stale));
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&original, &expected);
}

#[test]
fn a_motion_alias_cannot_switch_exploded_views_when_step_ids_collide() {
    let mut f = Fixture::new();
    let (doc, data) = assembly(&mut f);
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    for id in [first, second] {
        f.change(data, common::pulled_apart(id, 10, [2., 0., 0.]));
    }
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut ops = json!([
        {"op":"assembly_edit","document":doc,"as":"slide","edit":{"action":"edit_step","explosion":first,"step":Uuid::from_u128(1),"instances":[Uuid::from_u128(10)],"translation_mm":[3,0,0]}},
        {"op":"assembly_edit","document":doc,"edit":{"action":"edit_step","explosion":second,"step":{"ref":"slide"},"instances":[Uuid::from_u128(11)],"translation_mm":[4,0,0]}}
    ]);
    let len = w.project.log_len();
    assert_eq!(
        w.batch(doc, &ops, false, Uuid::new_v4()).map_err(bare),
        Err(Error::Invalid.at(1))
    );
    assert_eq!(w.project.log_len(), len);
    ops[1]["edit"]["step"] = json!(Uuid::from_u128(1));
    w.batch(doc, &ops, true, Uuid::new_v4()).unwrap();
}

#[test]
fn reverting_an_explosion_cannot_reintroduce_a_removed_placement() {
    let mut f = Fixture::new();
    let (doc, data) = assembly(&mut f);
    let explosion = Uuid::new_v4();
    f.change(data, common::pulled_apart(explosion, 10, [2., 0., 0.]));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"edit_step","explosion":explosion,"step":Uuid::from_u128(1),"instances":[Uuid::from_u128(11)],"translation_mm":[3,0,0]}}]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let now = w.view();
    w.manual(
        &now.open_data_by_id::<AssemblyModule>(data).unwrap(),
        A::RemoveInstance(Uuid::from_u128(10)),
    );
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    w.project.undo();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
}

#[test]
fn a_new_sheet_and_association_have_separate_targets_and_undo_preserves_later_notes() {
    let mut f = Fixture::new();
    let (source, assembly) = assembly(&mut f);
    let id = Uuid::new_v4();
    f.change(assembly, common::pulled_apart(id, 10, [2., 0., 0.]));
    let (drawing, data) = f.document::<DrawingModule>();
    let doc = drawing.uuid();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let setup = json!([{"op":"drawing_edit","document":doc,"edit":{"action":"start_sheet","source_document":source,"direction":"front"}}]);
    w.batch(doc, &setup, false, Uuid::new_v4()).unwrap();
    let before = w.view();
    let original = before.open_data_by_id::<DrawingModule>(data).unwrap();
    let ops = json!([
        {"op":"drawing_edit","document":doc,"as":"page","edit":{"action":"add_sheet","source_document":source,"direction":"top","name":"Detail"}},
        {"op":"drawing_edit","document":doc,"as":"base","edit":{"action":"add_base","sheet":{"ref":"page"},"source_document":source,"direction":"front","at_mm":[50,50]}},
        {"op":"drawing_edit","document":doc,"as":"linked","edit":{"action":"set_explosion","sheet":{"ref":"page"},"view":{"ref":"base"},"source_document":source,"explosion":id}}
    ]);
    let len = w.project.log_len();
    for (index, marker) in [(0, "tamper_sheet"), (2, "tamper_view")] {
        let mut bad = ops.clone();
        bad[index]["as"] = json!(marker);
        assert_eq!(
            w.batch(doc, &bad, false, Uuid::new_v4()),
            Err(Error::Denied.at(index))
        );
    }
    let mut wrong = ops.clone();
    wrong[2]["edit"]["source_document"] = json!(drawing);
    assert_eq!(
        w.batch(doc, &wrong, false, Uuid::new_v4()),
        Err(Error::Stale.at(2))
    );
    assert_eq!(w.project.log_len(), len);
    let result = w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let view = w.view();
    let now = view.open_data_by_id::<DrawingModule>(data).unwrap();
    let sheet = &now.persistent.sheets()[1];
    let base = sheet.views()[1].id;
    assert_eq!(sheet.name, "Detail");
    assert_eq!(now.persistent.explosion(base), Some(id));
    assert_eq!(json!(base), result["result"]["aliases"]["linked"]["id"]);
    let mut conflict = Window::new(w.project.fork_replica(UserId::new()));
    let note = drawing_module::Note {
        id: Uuid::new_v4(),
        text: "Keep".into(),
        at: [drawing_module::Finite::ZERO; 2],
    };
    conflict.manual(
        &now,
        D::AddNote {
            sheet: sheet.id,
            note,
        },
    );
    assert_eq!(conflict.undo_batch(key), Err(Error::Stale));
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<DrawingModule>(data)
            .unwrap()
            .persistent,
        original.persistent
    );
}

#[test]
fn a_later_drawing_reference_blocks_removing_the_explosion_even_while_undone() {
    let mut f = Fixture::new();
    let (source, _) = assembly(&mut f);
    let (doc, data) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let setup = json!([{"op":"drawing_edit","document":doc,"edit":{"action":"start_sheet","source_document":source,"direction":"iso"}}]);
    w.batch(doc.uuid(), &setup, false, Uuid::new_v4()).unwrap();
    let result = w
        .batch(source, &json!([create(source)]), false, Uuid::new_v4())
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    let explosion =
        serde_json::from_value(result["result"]["aliases"]["apart"]["id"].clone()).unwrap();
    let view = w.view();
    let drawing = view.open_data_by_id::<DrawingModule>(data).unwrap();
    let sheet = &drawing.persistent.sheets()[0];
    let id = sheet.views()[0].id;
    w.manual(
        &drawing,
        D::EditView {
            id,
            change: ViewChange::SetExplosion(Some(explosion)),
        },
    );
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    w.project.undo();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    w.project.redo();
    let original = w.view();
    let original = original.open_data_by_id::<DrawingModule>(data).unwrap();
    let clear = json!([{"op":"drawing_edit","document":doc,"edit":{"action":"set_explosion","sheet":sheet.id,"view":id,"source_document":source,"explosion":"assembled"}}]);
    w.batch(doc.uuid(), &clear, false, Uuid::new_v4()).unwrap();
    let clear_key = w.project.log().last().unwrap().key();
    assert_eq!(
        w.view()
            .open_data_by_id::<DrawingModule>(data)
            .unwrap()
            .persistent
            .explosion(id),
        None
    );
    let toggle = D::EditView {
        id,
        change: ViewChange::SetCenters(false),
    };
    let mut expected = original.persistent.clone();
    expected.apply(toggle.clone());
    w.manual(&original, toggle);
    w.undo_batch(clear_key).unwrap();
    w.check_manual_undo(&original, &expected);
}
