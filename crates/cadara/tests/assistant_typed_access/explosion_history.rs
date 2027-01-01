//! Check links to exploded views across a whole batch and the designer's Undo history.
#[path = "../../../assembly-module/tests/common/mod.rs"]
mod assembly_fixture;

use super::{
    common::{self, Fixture},
    revert, AssemblyModule, DrawingModule, Error, UserId, Window,
};
use assembly_module::{
    assembly::AssemblyTransaction as A,
    explosion::{Exploded, ExplosionChange, Extent},
    session::AssemblySession,
};
use design_tools::drawing_edit;
use drawing_module::{Dimension, DimensionChange, DrawingTransaction as D, ViewChange};
use project::{BranchId, DataId, DocumentId, LogKey, ProjectSource};
use render_setup::{RenderSetupChange, RenderSetupModule, SavedView, ViewContent, ViewField};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

const APART: Uuid = Uuid::from_u128(101);

fn assembly(f: &mut Fixture) -> (DocumentId, DataId, DocumentId) {
    let (part, solid) = f.part(0.);
    let (doc, data) = f.document::<AssemblyModule>();
    f.place(data, 10, solid, 0.);
    f.place(data, 11, solid, 4.);
    f.place(data, 12, solid, 8.);
    (doc, data, part)
}

fn sheet(w: &mut Window, doc: DocumentId, data: DataId, source: DocumentId) -> (Uuid, Uuid) {
    let ops = json!([{"op":"drawing_edit","document":doc,"edit":{
        "action":"start_sheet","source_document":source,"direction":"front"}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let view = w.view();
    let drawing = view.open_data_by_id::<DrawingModule>(data).unwrap();
    let page = &drawing.persistent.sheets()[0];
    (page.id, page.views()[0].id)
}

fn refuses_revert(w: &mut Window, key: LogKey) {
    let heads = w.project.heads();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.heads(), heads);
}

fn link(w: &mut Window, drawing: DataId, base: Uuid, explosion: Uuid) {
    let view = w.view();
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    w.manual(
        &book,
        D::EditView {
            id: base,
            change: ViewChange::SetExplosion(Some(explosion)),
        },
    );
}

#[test]
fn an_undone_merge_still_needs_the_explosion_its_drawing_will_show_on_redo() {
    let mut f = Fixture::new();
    let (source, _, _) = assembly(&mut f);
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let (_, base) = sheet(&mut w, doc, drawing, source);
    let ops = json!([{"op":"assembly_edit","document":source,"edit":{
        "action":"create_explosion","name":"Slide","instances":[Uuid::from_u128(11)],"translation_mm":[3,0,0]}}]);
    let result = w.batch(source.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let id = serde_json::from_value(result["result"]["operations"][0]["id"].clone()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let other = BranchId::new();
    w.project
        .create_branch(other, "Drawing", &modules::registry())
        .unwrap();
    w.project.switch_branch(other);
    link(&mut w, drawing, base, id);
    w.project.switch_branch(BranchId::main());
    w.project
        .merge_branch_at(other, BranchId::main(), w.project.heads())
        .unwrap();
    let shown = |w: &Window| {
        w.view()
            .open_data_by_id::<DrawingModule>(drawing)
            .unwrap()
            .persistent
            .explosion(base)
    };
    assert_eq!(shown(&w), Some(id));
    refuses_revert(&mut w, key);
    w.project.undo();
    assert_eq!(shown(&w), None);
    refuses_revert(&mut w, key);
    w.project.redo();
    assert_eq!(shown(&w), Some(id));
    w.project.undo();
    // A replacement edit on the same stack discards the merge's Redo.
    let view = w.view();
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    w.manual(
        &book,
        D::EditView {
            id: base,
            change: ViewChange::SetCenters(!book.persistent.view(base).unwrap().1.centers),
        },
    );
    w.undo_batch(key).unwrap();
}

#[test]
fn reverting_a_clear_cannot_link_a_motion_whose_placement_has_since_gone() {
    let mut f = Fixture::new();
    let (source, data, _) = assembly(&mut f);
    f.change(data, common::pulled_apart(APART, 11, [2., 0., 0.]));
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let (page, base) = sheet(&mut w, doc, drawing, source);
    link(&mut w, drawing, base, APART);
    let clear = json!([{"op":"drawing_edit","document":doc,"edit":{
        "action":"set_explosion","sheet":page,"view":base,"source_document":source,"explosion":"assembled"}}]);
    w.batch(doc.uuid(), &clear, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let placed = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    for remove in [11, 12] {
        let mut edited = Window::new(w.project.fork_replica(UserId::new()));
        edited.manual(&placed, A::RemoveInstance(Uuid::from_u128(remove)));
        if remove == 11 {
            refuses_revert(&mut edited, key);
            edited.project.undo();
            refuses_revert(&mut edited, key);
        } else {
            Window::new(edited.project.fork_replica(UserId::new()))
                .undo_batch(key)
                .unwrap();
            edited.project.undo();
            edited.undo_batch(key).unwrap();
        }
    }
    w.manual(&placed, A::RemoveExplosion(APART));
    w.project.undo();
    refuses_revert(&mut w, key);
}

#[test]
fn an_association_checks_the_saved_motion_against_the_last_assembly_in_the_batch() {
    let mut f = Fixture::new();
    let (source, data, _) = assembly(&mut f);
    f.change(data, common::pulled_apart(APART, 11, [2., 0., 0.]));
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let (page, base) = sheet(&mut w, doc, drawing, source);
    let len = w.project.log_len();
    for action in ["set_explosion", "edit_view"] {
        let associate = json!({"op":"drawing_edit","document":doc,"edit":{
            "action":action,"sheet":page,"view":base,"source_document":source,"explosion":APART}});
        let remove = |id| {
            json!({"op":"assembly_edit","document":source,
            "edit":{"action":"remove_instance","instance":Uuid::from_u128(id)}})
        };
        for preview in [true, false] {
            let ops = json!([associate, remove(11)]);
            assert_eq!(
                w.batch(doc.uuid(), &ops, preview, Uuid::new_v4()),
                Err(Error::Stale)
            );
            assert_eq!(w.project.log_len(), len);
        }
        let independent = json!([associate, remove(12)]);
        w.batch(doc.uuid(), &independent, true, Uuid::new_v4())
            .unwrap();
        assert_eq!(w.project.log_len(), len);
        let mut good = Window::new(w.project.fork_replica(UserId::new()));
        good.batch(doc.uuid(), &independent, false, Uuid::new_v4())
            .unwrap();
        assert_eq!(good.project.log_len(), len + 2);
        let view = good.view();
        assert_eq!(
            view.open_data_by_id::<DrawingModule>(drawing)
                .unwrap()
                .persistent
                .explosion(base),
            Some(APART)
        );
        assert!(view
            .open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .persistent
            .instance(Uuid::from_u128(12))
            .is_none());
        let key = good.project.log().last().unwrap().key();
        good.undo_batch(key).unwrap();
    }
}

#[test]
fn a_designer_can_make_an_explosion_depend_on_a_batch_placement_by_editing_it() {
    let mut f = Fixture::new();
    let (doc, data, part) = assembly(&mut f);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"insert","source_document":part,"translation_mm":[15,0,0],"rotation_deg":[0,0,0]}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let placed = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    let added = placed.persistent.instances().last().unwrap().id;
    let add = common::pulled_apart(APART, 10, [2., 0., 0.]);
    w.manual(&placed, add);
    let independent = w.project.fork_replica(UserId::new());
    Window::new(independent).undo_batch(key).unwrap();
    let view = w.view();
    let current = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    for follow in [false, true] {
        let mut edited = Window::new(w.project.fork_replica(UserId::new()));
        let mut steps = current.persistent.explosion(APART).unwrap().steps.clone();
        if follow {
            steps[0].along.of = Some(added);
        } else {
            steps[0].instances.insert(added);
        }
        edited.manual(
            &current,
            A::EditExplosion {
                id: APART,
                change: ExplosionChange::SetSteps(steps),
            },
        );
        refuses_revert(&mut edited, key);
        edited.project.undo();
        refuses_revert(&mut edited, key);
    }
}

fn dimension(
    w: &Window,
    doc: DocumentId,
    page: Uuid,
    target: Uuid,
    placements: &[Uuid],
) -> Box<Dimension> {
    let view = Arc::new(w.view());
    let rows = drawing_edit::candidates(&view, &w.cache, doc.uuid(), Uuid::new_v4(), 0).unwrap();
    let picks: Vec<_> = placements
        .iter()
        .map(|placement| {
            let item = rows["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["view"] == json!(target)
                    && row["selection"]["path"] == json!([placement])
                    // Pick parallel upright edges when measuring between two cubes.
                    && (placements.len() == 1 || row["bounds_mm"][0][0] == row["bounds_mm"][1][0])
                    && row["single_kinds"]
                        .as_array()
                        .is_some_and(|kinds| !kinds.is_empty())
                })
                .unwrap();
            &item["selection"]
        })
        .collect();
    let add = serde_json::from_value(json!({"action":"add_dimension","sheet":page,
        "view":target,"picks":picks}))
    .unwrap();
    let plan = drawing_edit::plan(&view, &w.cache, doc.uuid(), &add, Uuid::new_v4()).unwrap();
    let [D::AddDimension(d)] = &plan.writes[..] else {
        panic!("Expected one dimension")
    };
    d.clone()
}

#[test]
fn an_undone_dimension_on_an_existing_drawing_still_needs_the_new_placement() {
    let mut f = Fixture::new();
    let (source, data, part) = assembly(&mut f);
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let (page, base) = sheet(&mut w, doc, drawing, source);
    let ops = json!([{"op":"assembly_edit","document":source,"edit":{
        "action":"insert","source_document":part,"translation_mm":[15,0,0],"rotation_deg":[0,0,0]}}]);
    w.batch(source.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let added = view
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
        .instances()
        .last()
        .unwrap()
        .id;
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    for placement in [added, Uuid::from_u128(10)] {
        let mut edited = Window::new(w.project.fork_replica(UserId::new()));
        let d = dimension(&edited, doc, page, base, &[placement]);
        let id = d.id;
        edited.manual(&book, D::AddDimension(d));
        edited.project.undo();
        if placement == added {
            refuses_revert(&mut edited, key);
        } else {
            edited.undo_batch(key).unwrap();
        }
        edited.project.redo();
        assert!(edited
            .view()
            .open_data_by_id::<DrawingModule>(drawing)
            .unwrap()
            .persistent
            .dimension(id)
            .is_some());
    }
    // A repick can introduce the same dependency without adding a dimension.
    let original = dimension(&w, doc, page, base, &[Uuid::from_u128(10)]);
    let id = original.id;
    let replacement = dimension(&w, doc, page, base, &[added]);
    w.manual(&book, D::AddDimension(original));
    w.manual(
        &book,
        D::EditDimension {
            id,
            change: DimensionChange::SetMeasures(Box::new(replacement.measures)),
        },
    );
    w.project.undo();
    refuses_revert(&mut w, key);
}

fn moving_together() -> (Window, DocumentId, DataId, Uuid, Uuid, LogKey) {
    let mut f = Fixture::new();
    let (source, data, _) = assembly(&mut f);
    f.change(data, common::pulled_apart(APART, 12, [2., 0., 0.]));
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let (page, base) = sheet(&mut w, doc, drawing, source);
    let ops = json!([{"op":"assembly_edit","document":source,"edit":{
        "action":"edit_step","explosion":APART,"step":Uuid::from_u128(1),
        "instances":[Uuid::from_u128(10),Uuid::from_u128(12)],"translation_mm":[2,0,0]}}]);
    w.batch(source.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    (w, doc, drawing, page, base, key)
}

#[test]
fn undo_of_a_dimension_deletion_still_needs_the_parts_to_move_together() {
    let (mut w, doc, drawing, page, base, key) = moving_together();
    link(&mut w, drawing, base, APART);
    let view = w.view();
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    let d = dimension(
        &w,
        doc,
        page,
        base,
        &[Uuid::from_u128(10), Uuid::from_u128(12)],
    );
    let id = d.id;
    w.manual(&book, D::AddDimension(d));
    w.manual(&book, D::RemoveDimension(id));
    assert!(w
        .view()
        .open_data_by_id::<DrawingModule>(drawing)
        .unwrap()
        .persistent
        .dimension(id)
        .is_none());
    refuses_revert(&mut w, key);
    w.project.undo();
    assert!(w
        .view()
        .open_data_by_id::<DrawingModule>(drawing)
        .unwrap()
        .persistent
        .dimension(id)
        .is_some());
}

#[test]
fn a_merge_restores_the_dimension_and_final_pose_together_on_redo() {
    for clear in [true, false] {
        let (mut w, doc, drawing, page, base, key) = moving_together();
        link(&mut w, drawing, base, APART);
        let other = BranchId::new();
        w.project
            .create_branch(other, "Drawing", &modules::registry())
            .unwrap();
        let view = w.view();
        let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
        let d = dimension(
            &w,
            doc,
            page,
            base,
            &[Uuid::from_u128(10), Uuid::from_u128(12)],
        );
        let id = d.id;
        w.manual(&book, D::AddDimension(d));
        if clear {
            w.manual(
                &book,
                D::EditView {
                    id: base,
                    change: ViewChange::SetExplosion(None),
                },
            );
        }
        w.project.switch_branch(BranchId::main());
        w.project
            .merge_branch_at(other, BranchId::main(), w.project.heads())
            .unwrap();
        if clear {
            Window::new(w.project.fork_replica(UserId::new()))
                .undo_batch(key)
                .unwrap();
        } else {
            refuses_revert(&mut w, key);
        }
        w.project.undo();
        if clear {
            w.undo_batch(key).unwrap();
        } else {
            refuses_revert(&mut w, key);
        }
        w.project.redo();
        let view = w.view();
        let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
        assert_eq!(book.persistent.explosion(base), (!clear).then_some(APART));
        assert!(book.persistent.dimension(id).is_some());
    }
}

#[test]
fn redo_of_a_span_across_parts_that_move_together_must_not_pull_them_apart() {
    let (mut w, doc, drawing, page, base, key) = moving_together();
    let parts = [Uuid::from_u128(10), Uuid::from_u128(12)];
    let mut assembled = Window::new(w.project.fork_replica(UserId::new()));
    let plain = dimension(&assembled, doc, page, base, &parts);
    assembled.manual(
        &assembled
            .view()
            .open_data_by_id::<DrawingModule>(drawing)
            .unwrap(),
        D::AddDimension(plain),
    );
    let mut relinked = Window::new(assembled.project.fork_replica(UserId::new()));
    link(&mut relinked, drawing, base, APART);
    relinked.project.undo();
    refuses_revert(&mut relinked, key);
    assembled.project.undo();
    assembled.undo_batch(key).unwrap();
    link(&mut w, drawing, base, APART);
    let view = w.view();
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    let d = dimension(&w, doc, page, base, &parts);
    assert_eq!(d.measures.items().count(), 2);
    w.manual(&book, D::AddDimension(d));
    w.project.undo();
    refuses_revert(&mut w, key);
    // Both the dimension and the base's association can be pending.
    w.project.undo();
    refuses_revert(&mut w, key);
    w.project.redo();
    w.project.redo();
    assert!(w.undo_batch(key).is_err());
}

#[test]
fn a_dimension_on_a_side_keeps_the_source_and_explosion_it_inherits_even_on_redo() {
    let mut f = Fixture::new();
    let (source, data, part) = assembly(&mut f);
    f.change(data, common::pulled_apart(APART, 11, [2., 0., 0.]));
    let (doc, drawing) = f.document::<DrawingModule>();
    for original in [part, source] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let (page, base) = sheet(&mut w, doc, drawing, original);
        let side = json!([{"op":"drawing_edit","document":doc,"edit":{
            "action":"add_side","sheet":page,"parent":base,"side":"above"}}]);
        w.batch(doc.uuid(), &side, false, Uuid::new_v4()).unwrap();
        let mut edit = json!({"action":"edit_view","sheet":page,"view":base});
        if original == source {
            edit["explosion"] = json!(APART);
        } else {
            edit["source_document"] = json!(source);
        }
        let ops = json!([{"op":"drawing_edit","document":doc,"edit":edit}]);
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
        let key = w.project.log().last().unwrap().key();
        let view = Arc::new(w.view());
        let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
        let side = book.persistent.sheet(page).unwrap().views()[1].id;
        let d = dimension(&w, doc, page, side, &[Uuid::from_u128(11)]);
        w.manual(&book, D::AddDimension(d.clone()));
        w.project.undo();
        refuses_revert(&mut w, key);
        w.project.redo();
        assert!(w
            .view()
            .open_data_by_id::<DrawingModule>(drawing)
            .unwrap()
            .persistent
            .dimension(d.id)
            .is_some());
        refuses_revert(&mut w, key);
    }
}

pub(super) fn content(w: &Window, data: DataId, apart: Option<Uuid>) -> ViewContent {
    let view = w.view();
    let placed = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    let session = AssemblySession {
        exploded: apart.map(|explosion| Exploded {
            explosion,
            extent: Extent::APART,
        }),
        ..AssemblySession::default()
    };
    ViewContent {
        camera: SavedView {
            target: [0.; 3],
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
            distance: 25.,
            orthographic: true,
            window: None,
            face_view: false,
        },
        lens: ViewContent::default_lens(),
        frame: None,
        aim: None,
        shown: render_setup::kind_view::<AssemblyModule>(
            &w.project,
            placed.persistent,
            placed.persistent_user,
            &session,
        )
        .unwrap(),
    }
}

#[test]
fn saving_or_updating_a_named_view_protects_the_explosion_including_while_undone() {
    let mut f = Fixture::new();
    let (doc, data, _) = assembly(&mut f);
    let mut original = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"create_explosion","name":"Slide","instances":[Uuid::from_u128(11)],"translation_mm":[3,0,0]}}]);
    original
        .batch(doc.uuid(), &ops, false, Uuid::new_v4())
        .unwrap();
    let key = original.project.log().last().unwrap().key();
    let id = original
        .view()
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
        .explosions()[0]
        .id;
    let reg = modules::registry();
    for update in [false, true] {
        let mut w = Window::new(original.project.fork_replica(UserId::new()));
        let apart = content(&w, data, Some(id));
        if update {
            let plain = content(&w, data, None);
            let (view, _) =
                render_setup::save_view(&mut w.project, &reg, doc, data, plain).unwrap();
            Window::new(w.project.fork_replica(UserId::new()))
                .undo_batch(key)
                .unwrap();
            let mut restored = Window::new(w.project.fork_replica(UserId::new()));
            render_setup::change_view(
                &mut restored.project,
                &reg,
                doc,
                data,
                RenderSetupChange::Delete(view),
            )
            .unwrap();
            let snapshot = restored.view();
            let setup = render_setup::setup_id(&snapshot, doc).unwrap();
            restored.manual(
                &snapshot
                    .open_data_by_id::<RenderSetupModule>(setup)
                    .unwrap(),
                RenderSetupChange::Restore {
                    id: view,
                    field: ViewField::Content(apart.clone()),
                },
            );
            refuses_revert(&mut restored, key);
            restored.project.undo();
            refuses_revert(&mut restored, key);
            render_setup::change_view(
                &mut w.project,
                &reg,
                doc,
                data,
                RenderSetupChange::SetContent {
                    id: view,
                    content: apart,
                },
            )
            .unwrap();
        } else {
            render_setup::save_view(&mut w.project, &reg, doc, data, apart).unwrap();
        }
        refuses_revert(&mut w, key);
        w.project.undo_in(data);
        refuses_revert(&mut w, key);
    }
}

#[test]
fn history_checks_each_step_against_prior_writes_in_the_same_batch() {
    let mut f = Fixture::new();
    let (doc, data, part) = assembly(&mut f);
    f.change(data, common::pulled_apart(APART, 10, [2., 0., 0.]));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([
        {"op":"assembly_edit","document":doc,"as":"placed","edit":{
            "action":"insert","source_document":part,"translation_mm":[15,0,0],"rotation_deg":[0,0,0]}},
        {"op":"assembly_edit","document":doc,"as":"slide","edit":{
            "action":"add_step","explosion":APART,"instances":[{"ref":"placed"}],"translation_mm":[1,2,3]}},
        {"op":"assembly_edit","document":doc,"edit":{
            "action":"edit_step","explosion":APART,"step":{"ref":"slide"},
            "instances":[{"ref":"placed"}],"translation_mm":[4,5,6]}},
        {"op":"assembly_edit","document":doc,"edit":{
            "action":"remove_step","explosion":APART,"step":Uuid::from_u128(1)}}
    ]);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .persistent
    );
}

#[test]
fn a_batch_marker_cannot_authorize_an_invalid_initial_explosion_step() {
    let mut f = Fixture::new();
    let (_, data, _) = assembly(&mut f);
    let request = Uuid::new_v4();
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    let before = f.view();
    let assembly = before.open_data_by_id::<AssemblyModule>(data).unwrap();
    for (part, by, remove, valid) in [
        (10, [1., 0., 0.], None, true),
        (10, [2., 0., 0.], None, false),
        (99, [1., 0., 0.], None, false),
        (10, [1., 0., 0.], Some(10), false),
        (10, [1., 0., 0.], Some(12), true),
    ] {
        let A::AddExplosion(mut exploded) = common::pulled_apart(APART, part, by) else {
            unreachable!()
        };
        exploded.steps[0].id = desktop_mcp::policy::assembly_edit::first_explosion_step(APART);
        let mut w = Window::new(f.project().fork_replica(author));
        let mut writes = project::ChangeBuilder::from(&w.project);
        assembly.apply_persistent(A::AddExplosion(exploded), &mut writes);
        if let Some(remove) = remove {
            assembly.apply_persistent(A::RemoveInstance(Uuid::from_u128(remove)), &mut writes);
        }
        w.project
            .apply_changes(writes, &modules::registry())
            .unwrap();
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        assert_eq!(revert::committed(&w.project, request), valid);
        if valid {
            w.undo_batch(key).unwrap();
        } else {
            assert_eq!(w.undo_batch(key), Err(Error::Denied));
        }
    }
}

#[test]
fn history_retains_a_saved_step_that_moves_a_pattern_copy() {
    use assembly_module::pattern::{
        copy_id, CopyKey, InstancePattern, InstancePatternKind, PatternAxis,
    };
    use modeling_module::operation::pattern::WorldAxis;

    let mut f = Fixture::new();
    let (doc, data, _) = assembly(&mut f);
    let pattern = Uuid::from_u128(50);
    let seed = Uuid::from_u128(10);
    f.change(
        data,
        A::AddPattern(InstancePattern {
            id: pattern,
            name: "Row".into(),
            parts: vec![seed],
            kind: InstancePatternKind::Linear {
                direction: PatternAxis::world(WorldAxis::X),
                count: 2,
                spacing: 15.,
            },
            skipped: Vec::new(),
            expressions: Default::default(),
        }),
    );
    let A::AddExplosion(mut exploded) = common::pulled_apart(APART, 12, [1., 0., 0.]) else {
        unreachable!()
    };
    exploded.steps[0]
        .instances
        .insert(copy_id(pattern, &CopyKey::Index(1), seed));
    f.change(data, A::AddExplosion(exploded));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"add_step","explosion":APART,"instances":[Uuid::from_u128(11)],"translation_mm":[0,0,2]}}]);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();

    // Taking out the seed in the same entry removes the copy too.
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    let mut invalid = Window::new(f.project().fork_replica(author));
    let view = invalid.view();
    let placed = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    let mut writes = project::ChangeBuilder::from(&invalid.project);
    placed.apply_persistent(
        A::EditExplosion {
            id: APART,
            change: ExplosionChange::SetTrails(false),
        },
        &mut writes,
    );
    placed.apply_persistent(A::RemoveInstance(seed), &mut writes);
    invalid
        .project
        .apply_changes(writes, &modules::registry())
        .unwrap();
    assert!(!revert::committed(&invalid.project, request));
}

// A hole-fill pattern knows which bolt it copies. Only the built geometry
// establishes which other holes have matching dimensions and are still empty.
fn bolted_plate(f: &mut Fixture) -> (DocumentId, DataId, Uuid) {
    use assembly_fixture::{drill_at, edge_at, instance, plate, post};
    use assembly_module::{
        joint::{Joint, JointKind, Snap},
        pattern::{InstancePattern, InstancePatternKind},
    };
    use modeling_module::{
        operation::{extrude::ExtrudeExtent, hole::HoleKind},
        persistent_data::PersistentData,
        snap::SnapGeometry,
        ModelingModule,
    };

    let mut bolt = PersistentData::default();
    post(&mut bolt, 1, 0.5, 0.5);
    post(&mut bolt, 3, 0.15, -2.);
    let mut plate = plate();
    drill_at(
        &mut plate,
        3,
        &[(-10., 0.), (10., 0.)],
        HoleKind::Simple { diameter: 2. },
        ExtrudeExtent::ThroughAll,
    );
    let (doc, data) = f.document::<AssemblyModule>();
    for (id, part) in [(11, &plate), (10, &bolt)] {
        let (_, source) = f.document::<ModelingModule>();
        for step in part.steps() {
            f.step(source, step.id.as_u128(), step.operation.clone());
        }
        f.change(data, A::AddInstance(instance(id, source, 0., id == 11)));
    }
    let joint = Uuid::from_u128(30);
    let snap = |id, edge| {
        Some(Box::new(Snap::new(
            Uuid::from_u128(id),
            SnapGeometry::CircleCenter(edge),
            None,
        )))
    };
    f.change(
        data,
        A::AddJoint(Joint {
            id: joint,
            name: "Bolt".into(),
            kind: JointKind::Rigid,
            first: snap(10, edge_at(&bolt.build(), [0.5, 0.5, 0.])),
            second: snap(11, edge_at(&plate.build(), [-10., 0., 5.])),
            ..Joint::default()
        }),
    );
    f.change(
        data,
        A::AddPattern(InstancePattern {
            id: Uuid::from_u128(50),
            name: "Fill holes".into(),
            parts: vec![Uuid::from_u128(10)],
            kind: InstancePatternKind::Holes { joint: Some(joint) },
            skipped: Vec::new(),
            expressions: Default::default(),
        }),
    );
    let cache = model_cache::ModelCache::new(modules::kinds());
    let built = design_tools::assembly_edit::build(&cache, &f.view(), data).unwrap();
    assert_eq!(built.joint_errors, []);
    assert_eq!(built.pattern_errors, []);
    let [copy] = &built.copies[..] else {
        panic!("Expected one generated bolt")
    };
    (doc, data, copy.id)
}

#[test]
fn a_direct_motion_in_an_assembly_with_filled_holes_remains_editable() {
    let mut f = Fixture::new();
    let (doc, data, _) = bolted_plate(&mut f);
    f.change(data, common::pulled_apart(APART, 10, [1., 0., 0.]));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"edit_step","explosion":APART,"step":Uuid::from_u128(1),
        "instances":[Uuid::from_u128(10)],"translation_mm":[0,0,2]}}]);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
}

#[test]
fn a_hole_fill_copy_in_a_saved_motion_is_rejected_before_writing_an_unprovable_receipt() {
    let mut f = Fixture::new();
    let (doc, data, copy) = bolted_plate(&mut f);
    for direction in [false, true] {
        let A::AddExplosion(mut exploded) = common::pulled_apart(APART, 10, [1., 0., 0.]) else {
            unreachable!()
        };
        let mut second = exploded.steps[0].clone();
        second.id = Uuid::from_u128(2);
        if direction {
            second.along.of = Some(copy);
        } else {
            second.instances = [copy].into();
        }
        exploded.steps.push(second);
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        w.manual(
            &f.view().open_data_by_id::<AssemblyModule>(data).unwrap(),
            A::AddExplosion(exploded),
        );
        let heads = w.project.heads();
        let len = w.project.log_len();
        for edit in [
            json!({"action":"rename_explosion","explosion":APART,"name":"Slide"}),
            json!({"action":"set_trails","explosion":APART,"trails":false}),
            json!({"action":"add_step","explosion":APART,
                "instances":[Uuid::from_u128(10)],"translation_mm":[0,0,2]}),
            // Replace the copy itself, or edit the other step while the
            // direction still follows the copy.
            json!({"action":"edit_step","explosion":APART,"step":Uuid::from_u128(if direction {1} else {2}),
                "instances":[Uuid::from_u128(10)],"translation_mm":[0,0,2]}),
            json!({"action":"remove_step","explosion":APART,"step":Uuid::from_u128(2)}),
        ] {
            let command = serde_json::from_value(edit.clone()).unwrap();
            // The domain planner can resolve the bolt in the live assembly.
            let plan = design_tools::assembly_edit::plan(
                &w.project,
                f.registry(),
                &w.cache,
                doc.uuid(),
                &command,
                Uuid::new_v4(),
            )
            .unwrap();
            // The very same change cannot be proven from a saved log.
            let request = Uuid::new_v4();
            let author =
                revert::typed_author(w.project.uuid(), w.project.current_branch(), request);
            let mut historical = Window::new(w.project.fork_replica(author));
            let view = historical.view();
            let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
            let [tx] = &plan.writes[..] else {
                panic!("Expected one explosion edit")
            };
            historical.manual(&assembly, tx.clone());
            assert!(!revert::committed(&historical.project, request));
            let key = historical.project.log().last().unwrap().key();
            assert_eq!(historical.undo_batch(key), Err(Error::Denied));

            let ops = json!([{"op":"assembly_edit","document":doc,"edit":edit}]);
            for preview in [true, false] {
                let request = Uuid::new_v4();
                assert_eq!(
                    w.batch(doc.uuid(), &ops, preview, request),
                    Err(Error::Denied.at(0))
                );
                assert_eq!(w.project.log_len(), len);
                assert_eq!(w.project.heads(), heads);
                assert!(!revert::committed(&w.project, request));
            }
        }
    }
}

#[test]
fn an_explosion_edit_cannot_hide_a_missing_member_or_direction_in_history() {
    for direction in [false, true] {
        let mut f = Fixture::new();
        let (doc, data, _) = assembly(&mut f);
        let A::AddExplosion(mut exploded) = common::pulled_apart(APART, 10, [1., 0., 0.]) else {
            unreachable!()
        };
        let mut next = exploded.steps[0].clone();
        next.id = Uuid::from_u128(2);
        next.instances = [Uuid::from_u128(11)].into();
        let removed = Uuid::from_u128(12);
        if direction {
            exploded.steps[0].along.of = Some(removed);
        } else {
            exploded.steps[0].instances.insert(removed);
        }
        f.change(data, A::AddExplosion(exploded.clone()));
        f.change(data, A::RemoveInstance(removed));
        let mut live = Window::new(f.project().fork_replica(UserId::new()));
        let ops = json!([{"op":"assembly_edit","document":doc,"edit":{
            "action":"rename_explosion","explosion":APART,"name":"Slide"}}]);
        let heads = live.project.heads();
        assert_eq!(
            live.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
            Err(Error::Stale.at(0))
        );
        assert_eq!(live.project.heads(), heads);
        exploded.steps.push(next);
        let request = Uuid::new_v4();
        let author =
            revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
        for change in [
            ExplosionChange::SetSteps(exploded.steps),
            ExplosionChange::Rename("Slide".to_owned()),
            ExplosionChange::SetTrails(false),
        ] {
            let mut w = Window::new(f.project().fork_replica(author));
            w.manual(
                &f.view().open_data_by_id::<AssemblyModule>(data).unwrap(),
                A::EditExplosion { id: APART, change },
            );
            let key = w.project.log().last().unwrap().key();
            w.reopen();
            assert!(!revert::committed(&w.project, request));
            assert_eq!(w.undo_batch(key), Err(Error::Denied));
        }
    }
}

#[test]
fn a_batch_marker_cannot_authorize_reordering_or_rewriting_multiple_saved_steps() {
    let mut f = Fixture::new();
    let (_, data, _) = assembly(&mut f);
    let A::AddExplosion(mut exploded) = common::pulled_apart(APART, 10, [1., 0., 0.]) else {
        unreachable!()
    };
    let mut second = exploded.steps[0].clone();
    second.id = Uuid::from_u128(2);
    second.instances = [Uuid::from_u128(11)].into();
    let mut third = second.clone();
    third.id = Uuid::from_u128(3);
    exploded.steps.extend([second, third]);
    f.change(data, A::AddExplosion(exploded.clone()));
    let request = Uuid::new_v4();
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    let before = f.view();
    let assembly = before.open_data_by_id::<AssemblyModule>(data).unwrap();
    // One step at a time can move, not all of them.
    let mut reordered = exploded.steps.clone();
    reordered.reverse();
    let mut rewritten = exploded.steps.clone();
    rewritten[0].distance = 2.;
    rewritten[1].distance = 3.;
    let mut following = exploded.steps.clone();
    following[0].along.of = Some(Uuid::from_u128(12));
    let mut changed_id = exploded.steps.clone();
    changed_id[0].id = Uuid::new_v4();
    let mut missing = exploded.steps.clone();
    missing[0].instances = [Uuid::new_v4()].into();
    for steps in [reordered, rewritten, following, changed_id, missing] {
        let mut w = Window::new(f.project().fork_replica(author));
        w.manual(
            &assembly,
            A::EditExplosion {
                id: APART,
                change: ExplosionChange::SetSteps(steps),
            },
        );
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        assert!(!revert::committed(&w.project, request));
        assert_eq!(w.undo_batch(key), Err(Error::Denied));
    }
}

#[test]
fn reverting_puts_a_part_left_out_back_with_what_another_source_ended() {
    let mut f = Fixture::new();
    let (source, _, part) = assembly(&mut f);
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let (page, base) = sheet(&mut w, doc, drawing, source);
    let edit = |w: &mut Window, fields: serde_json::Value| {
        let mut edit = json!({"action":"edit_view","sheet":page,"view":base});
        let all = edit.as_object_mut().unwrap();
        all.extend(fields.as_object().unwrap().clone());
        let ops = json!([{"op":"drawing_edit","document":doc,"edit":edit}]);
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
        w.project.log().last().unwrap().key()
    };
    let shown = |w: &Window| {
        let view = w.view();
        let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
        book.persistent.left_out(base).len()
    };
    let part_out = [Uuid::from_u128(11)];
    let first = edit(&mut w, json!({"left_out":part_out}));
    assert_eq!(shown(&w), 1);
    let other = edit(&mut w, json!({"source_document":part}));
    assert_eq!(shown(&w), 0);
    refuses_revert(&mut w, first);
    w.undo_batch(other).unwrap();
    assert_eq!(shown(&w), 1, "it shows the assembly as before");
    let more = edit(&mut w, json!({"left_out":[]}));
    assert_eq!(shown(&w), 0);
    w.undo_batch(more).unwrap();
    assert_eq!(shown(&w), 1);
}
