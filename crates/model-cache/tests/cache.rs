use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::build::SourceError;
use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft, SessionChange};
use assembly_module::AssemblyModule;
use model_cache::{ModelCache, Shown};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::session_data;
use modeling_module::ModelingModule;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{instance, max_z, min_x, Fixture};

const LEG: u128 = 1;
const TABLE: u128 = 2;

/// A table assembly placing a leg part at x 2, and an unrelated part.
fn table() -> (Fixture, [project::DataId; 3]) {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let other = f.part(0.0).1;
    let table = f.assembly();
    f.place(table, LEG, leg, 2.0);
    (f, [leg, other, table])
}

fn assembly(shown: Option<Shown>) -> Arc<assembly_module::build::BuiltAssembly> {
    match shown.as_ref().and_then(Shown::output) {
        Some(assembly) => assembly,
        None => panic!("an assembly shows as one, got {shown:?}"),
    }
}

#[test]
fn a_second_build_of_the_same_view_reuses_the_first() {
    let (f, [_, _, table]) = table();
    let (cache, view) = (ModelCache::new(modules::kinds()), f.view());
    let first = cache.built(&view, table).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.built(&view, table).unwrap()));
}

#[test]
fn builds_running_at_once_share_one_build() {
    let (f, [_, _, table]) = table();
    let (cache, view) = (ModelCache::new(modules::kinds()), f.view());
    let start = std::sync::Barrier::new(4);
    let built: Vec<_> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    cache.built(&view, table).unwrap()
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(built.iter().all(|b| Arc::ptr_eq(b, &built[0])));
}

#[test]
fn a_build_of_another_view_never_waits() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let small = f.view();
    for i in 1..40u32 {
        f.cube(part, f64::from(i) * 0.5, u128::from(i) * 2 + 1);
    }
    let (cache, large) = (ModelCache::new(modules::kinds()), f.view());
    let large_done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = cache.built(&large, part);
            large_done.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let _ = cache.built(&small, part);
        assert!(!large_done.load(std::sync::atomic::Ordering::SeqCst));
    });
}

#[test]
fn editing_a_placed_part_rebuilds_its_assemblies_only() {
    let (mut f, [leg, other, table]) = table();
    let cache = ModelCache::new(modules::kinds());
    let before = cache.built(&f.view(), table).unwrap();
    f.cube(other, 4.0, 3);
    let unrelated = cache.built(&f.view(), table).unwrap();
    assert!(Arc::ptr_eq(&before, &unrelated));
    f.cube(leg, -4.0, 3);
    let edited = cache.built(&f.view(), table).unwrap();
    assert!((min_x(&edited.shape) - -2.0).abs() < 1e-6);
}

#[test]
fn editing_a_part_inside_a_sub_assembly_rebuilds_the_outer_one() {
    let (mut f, [leg, _, table]) = table();
    let room = f.assembly();
    f.place(room, TABLE, table, 3.0);
    let cache = ModelCache::new(modules::kinds());
    let before = cache.built(&f.view(), room).unwrap();
    assert!((min_x(&before.shape) - 5.0).abs() < 1e-6);
    f.cube(leg, -4.0, 3);
    let edited = cache.built(&f.view(), room).unwrap();
    assert!((min_x(&edited.shape) - 1.0).abs() < 1e-6);
}

#[test]
fn a_kept_build_makes_no_names_of_the_parts_it_places() {
    let (mut f, [leg, _, table]) = table();
    let room = f.assembly();
    f.place(room, LEG, leg, 0.0);
    f.place(room, TABLE, table, 3.0);
    let cache = ModelCache::new(modules::kinds());
    let shown = cache.shown(&f.view(), room).unwrap();
    let [_, nested] = &shown.model().occurrences[..] else {
        panic!("the room places a leg and a table");
    };
    assert!(!nested.source.occurrences.is_empty());
    for placing in [shown.model(), &nested.source] {
        assert!(!placing.names.are_made());
    }
}

#[test]
fn undoing_an_edit_finds_the_builds_from_before_it() {
    let (mut f, [leg, _, table]) = table();
    let cache = ModelCache::new(modules::kinds());
    let before = f.view();
    let built = cache.built(&before, table).unwrap();
    f.cube(leg, -4.0, 3);
    let edited = cache.built(&f.view(), table).unwrap();
    assert!(!Arc::ptr_eq(&built, &edited));
    assert!(Arc::ptr_eq(&built, &cache.built(&before, table).unwrap()));
}

#[test]
fn only_the_builds_used_last_are_kept() {
    let (mut f, [leg, _, _]) = table();
    let cache = ModelCache::new(modules::kinds());
    let mut builds = Vec::new();
    for edit in 0..10u8 {
        let view = f.view();
        builds.push((cache.built(&view, leg).unwrap(), view));
        f.cube(leg, f64::from(edit), 10 * (u128::from(edit) + 1));
    }
    let found = |(built, view): &(Arc<BuiltModel>, Arc<project::ProjectView>)| {
        Arc::ptr_eq(built, &cache.built(view, leg).unwrap())
    };
    assert!(found(&builds[8]));
    assert!(!found(&builds[0]));
}

#[test]
fn session_changes_of_a_part_keep_its_instances() {
    let (mut f, [leg, _, table]) = table();
    let cache = ModelCache::new(modules::kinds());
    let before = cache.built(&f.view(), table).unwrap();
    f.session::<ModelingModule>(
        leg,
        session_data::SessionChange::SetStepVisibility(Uuid::from_u128(1), Some(false)),
    );
    assert!(Arc::ptr_eq(
        &before,
        &cache.built(&f.view(), table).unwrap()
    ));
}

/// Opens an edit draft of the extrude of `part`, returning the change that types its depth.
fn draft_extrude(
    f: &mut Fixture,
    part: project::DataId,
) -> impl Fn(f64) -> session_data::SessionChange {
    let extrude = f
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps()[1]
        .clone();
    let step_id = extrude.id;
    f.session::<ModelingModule>(
        part,
        session_data::SessionChange::OpenDraft(session_data::Draft {
            item: extrude,
            origin: session_data::DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
    );
    move |depth| {
        session_data::SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth,
            })),
        })
    }
}

/// Types depths 3 and 2 into a new extrude draft of the leg as two undo steps, building each.
fn type_three_then_two() -> (Fixture, project::DataId, ModelCache, Shown) {
    let (mut f, [leg, _, _]) = table();
    let depth = draft_extrude(&mut f, leg);
    let cache = ModelCache::new(modules::kinds());
    f.session::<ModelingModule>(leg, session_data::SessionChange::CheckpointDraft);
    f.session::<ModelingModule>(leg, depth(3.0));
    let three = cache.shown(&f.view(), leg).unwrap();
    f.session::<ModelingModule>(leg, session_data::SessionChange::CheckpointDraft);
    f.session::<ModelingModule>(leg, depth(2.0));
    let _ = cache.shown(&f.view(), leg);
    (f, leg, cache, three)
}

#[test]
fn undo_inside_a_draft_reuses_the_build_it_returns_to() {
    let (mut f, leg, cache, three) = type_three_then_two();
    f.session::<ModelingModule>(leg, session_data::SessionChange::UndoDraft);
    assert!(Arc::ptr_eq(
        three.model(),
        cache.shown(&f.view(), leg).unwrap().model()
    ));
}

#[test]
fn undo_inside_a_draft_to_a_state_never_built_builds_it() {
    let (mut f, leg, cache, _) = type_three_then_two();
    f.session::<ModelingModule>(leg, session_data::SessionChange::UndoDraft);
    f.session::<ModelingModule>(leg, session_data::SessionChange::UndoDraft);
    let opened = cache.shown(&f.view(), leg).unwrap();
    let added = &opened.model().preview.as_ref().unwrap().added;
    assert!((max_z(&added[0]) - 1.0).abs() < 1e-6);
}

fn before_draft(
    cache: &Arc<ModelCache>,
    view: &Arc<project::ProjectView>,
    part: project::DataId,
) -> Arc<BuiltModel> {
    let (tracked, _) = project::TrackedProjectView::new(Arc::clone(view));
    cache.before_draft_tracked(&tracked, part).unwrap()
}

#[test]
fn the_build_before_a_draft_leaves_out_the_draft_and_the_steps_after_it() {
    let (mut f, [leg, _, _]) = table();
    f.cube(leg, 4.0, 3);
    let _ = draft_extrude(&mut f, leg);
    let before = before_draft(&Arc::new(ModelCache::new(modules::kinds())), &f.view(), leg);
    assert_eq!(before.shape.faces().count(), 0);
}

#[test]
fn the_build_before_a_new_last_step_is_the_built_entry() {
    let (mut f, [leg, _, _]) = table();
    let mut step = f
        .view()
        .open_data_by_id::<ModelingModule>(leg)
        .unwrap()
        .persistent
        .steps()[1]
        .clone();
    step.id = Uuid::from_u128(99);
    f.session::<ModelingModule>(
        leg,
        session_data::SessionChange::OpenDraft(session_data::Draft {
            item: step,
            origin: session_data::DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
    );
    let (cache, view) = (Arc::new(ModelCache::new(modules::kinds())), f.view());
    let built = cache.built(&view, leg).unwrap();
    assert!(Arc::ptr_eq(&built, &before_draft(&cache, &view, leg)));
}

#[test]
fn editing_a_draft_keeps_the_build_before_it() {
    let (mut f, [leg, _, _]) = table();
    let depth = draft_extrude(&mut f, leg);
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let opened = before_draft(&cache, &f.view(), leg);
    f.session::<ModelingModule>(leg, depth(3.0));
    assert!(Arc::ptr_eq(&opened, &before_draft(&cache, &f.view(), leg)));
}

#[test]
fn shown_without_a_draft_is_the_built_entry() {
    let (f, [_, _, table]) = table();
    let (cache, view) = (ModelCache::new(modules::kinds()), f.view());
    let built = cache.built(&view, table).unwrap();
    let shown = cache.shown(&view, table).unwrap();
    assert!(Arc::ptr_eq(&built, shown.model()));
}

#[test]
fn shown_includes_the_open_draft_and_built_leaves_it_out() {
    let (mut f, [leg, _, table]) = table();
    f.session::<AssemblyModule>(
        table,
        SessionChange::OpenDraft(AssemblyDraft {
            draft: ItemDraft {
                item: DraftItem::Instance(instance(TABLE, leg, 5.0)),
                origin: DraftOrigin::New(()),
                preview: true,
                history: vec![],
                redo: vec![],
            },
            parameters_only: false,
        }),
    );
    let (cache, view) = (ModelCache::new(modules::kinds()), f.view());
    assert_eq!(
        cache.shown(&view, table).unwrap().model().occurrences.len(),
        2
    );
    assert_eq!(cache.built(&view, table).unwrap().occurrences.len(), 1);
}

#[test]
fn undo_inside_an_assembly_draft_reuses_the_build_it_returns_to() {
    let (mut f, [leg, _, table]) = table();
    let place = |x| {
        SessionChange::EditDraft(AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(TABLE),
            change: InstanceChange::SetPlacement(instance(TABLE, leg, x).placement),
        })
    };
    f.session::<AssemblyModule>(
        table,
        SessionChange::OpenDraft(AssemblyDraft {
            draft: ItemDraft {
                item: DraftItem::Instance(instance(TABLE, leg, 5.0)),
                origin: DraftOrigin::New(()),
                preview: true,
                history: vec![],
                redo: vec![],
            },
            parameters_only: false,
        }),
    );
    f.session::<AssemblyModule>(table, SessionChange::CheckpointDraft);
    f.session::<AssemblyModule>(table, place(7.0));
    let cache = ModelCache::new(modules::kinds());
    let typed = assembly(cache.shown(&f.view(), table));
    f.session::<AssemblyModule>(table, SessionChange::CheckpointDraft);
    f.session::<AssemblyModule>(table, place(9.0));
    f.session::<AssemblyModule>(table, SessionChange::UndoDraft);
    assert!(Arc::ptr_eq(
        &typed,
        &assembly(cache.shown(&f.view(), table))
    ));
}

#[test]
fn a_loop_fails_at_the_instance_closing_it_whichever_builds_first() {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let (drawer, table) = (f.assembly(), f.assembly());
    f.place(table, 10, leg, 0.0);
    f.place(table, 11, drawer, 0.0);
    f.place(drawer, 20, leg, 0.0);
    f.place(drawer, 21, table, 0.0);
    let (cache, view) = (ModelCache::new(modules::kinds()), f.view());
    for (built, closing) in [(table, 11), (drawer, 21)] {
        let shown = assembly(cache.shown(&view, built));
        assert_eq!(
            shown.instance_errors,
            [(Uuid::from_u128(closing), SourceError::Loop)]
        );
        assert_eq!(shown.model.occurrences.len(), 1);
    }
}

#[test]
fn a_part_inside_another_assembly_is_not_insertable() {
    let mut f = Fixture::new();
    let (table_document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(table_document);
    let chair = f.assembly();
    f.place(table, 10, leg, 0.0);
    f.place(chair, 20, leg, 0.0);
    let (cache, view) = (ModelCache::new(modules::kinds()), f.view());
    assert!(assembly(cache.shown(&view, table))
        .instance_errors
        .is_empty());
    assert_eq!(
        assembly(cache.shown(&view, chair)).instance_errors,
        [(Uuid::from_u128(20), SourceError::NotInsertable)]
    );
}

#[test]
fn a_tracked_view_of_a_cached_model_records_the_parts_it_places() {
    let (mut f, [leg, other, table]) = table();
    let (cache, before) = (Arc::new(ModelCache::new(modules::kinds())), f.view());
    let _ = cache.shown(&before, table);
    let (tracked, recorder) = project::TrackedProjectView::new(Arc::clone(&before));
    let _ = cache.shown_tracked(&tracked, table);
    let validator = recorder.freeze();
    f.cube(other, 4.0, 3);
    let unrelated = f.view();
    assert!(validator.is_cache_valid(&before, &unrelated));
    f.cube(leg, -4.0, 3);
    assert!(!validator.is_cache_valid(&unrelated, &f.view()));
}

#[test]
fn a_tracked_view_without_the_data_sees_it_appear() {
    let mut f = Fixture::new();
    let before = f.view();
    let (_, part) = f.part(0.0);
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let (tracked, recorder) = project::TrackedProjectView::new(Arc::clone(&before));
    assert!(cache.shown_tracked(&tracked, part).is_none());
    assert!(!recorder.freeze().is_cache_valid(&before, &f.view()));
}
