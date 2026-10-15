use assembly_module::build::SourceError;
use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, SessionChange};
use assembly_module::AssemblyModule;
use model_cache::{ModelCache, Shown};
use modeling_module::operation::insert::{Insert, InsertError, InsertTarget, Placement};
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data;
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{instance, min_x, Fixture};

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
    match shown {
        Some(Shown::Assembly(assembly)) => assembly,
        other => panic!("an assembly shows as one, got {other:?}"),
    }
}

#[test]
fn a_second_build_of_the_same_view_reuses_the_first() {
    let (f, [_, _, table]) = table();
    let (cache, view) = (ModelCache::new(), f.view());
    let first = cache.built(&view, table).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.built(&view, table).unwrap()));
}

#[test]
fn editing_a_placed_part_rebuilds_its_assemblies_only() {
    let (mut f, [leg, other, table]) = table();
    let cache = ModelCache::new();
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
    let cache = ModelCache::new();
    let before = cache.built(&f.view(), room).unwrap();
    assert!((min_x(&before.shape) - 5.0).abs() < 1e-6);
    f.cube(leg, -4.0, 3);
    let edited = cache.built(&f.view(), room).unwrap();
    assert!((min_x(&edited.shape) - 1.0).abs() < 1e-6);
}

#[test]
fn session_changes_of_a_part_keep_its_instances() {
    let (mut f, [leg, _, table]) = table();
    let cache = ModelCache::new();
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

#[test]
fn shown_without_a_draft_is_the_built_entry() {
    let (f, [_, _, table]) = table();
    let (cache, view) = (ModelCache::new(), f.view());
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
            item: DraftItem::Instance(instance(TABLE, leg, 5.0)),
            origin: DraftOrigin::New,
            preview: true,
            history: vec![],
            redo: vec![],
        }),
    );
    let (cache, view) = (ModelCache::new(), f.view());
    assert_eq!(
        cache.shown(&view, table).unwrap().model().occurrences.len(),
        2
    );
    assert_eq!(cache.built(&view, table).unwrap().occurrences.len(), 1);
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
    let (cache, view) = (ModelCache::new(), f.view());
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
fn old_insert_steps_build_their_source_through_the_cache() {
    let mut f = Fixture::new();
    let (leg_document, _) = f.part(0.0);
    let (_, part) = f.part(5.0);
    f.step(
        part,
        3,
        ModelingOperation::Insert(Insert {
            source: leg_document,
            placement: Placement::default(),
            grounded: false,
            target: InsertTarget::Whole,
        }),
    );
    let built = ModelCache::new().built(&f.view(), part).unwrap();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.occurrences.len(), 1);
}

#[test]
fn a_part_inside_another_assembly_is_not_insertable() {
    let mut f = Fixture::new();
    let (table_document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(table_document);
    let chair = f.assembly();
    f.place(table, 10, leg, 0.0);
    f.place(chair, 20, leg, 0.0);
    let (cache, view) = (ModelCache::new(), f.view());
    assert!(assembly(cache.shown(&view, table))
        .instance_errors
        .is_empty());
    assert_eq!(
        assembly(cache.shown(&view, chair)).instance_errors,
        [(Uuid::from_u128(20), SourceError::NotInsertable)]
    );
}

#[test]
fn old_insert_steps_inserting_each_other_fail_as_a_cycle() {
    let mut f = Fixture::new();
    let (first_document, first) = f.part(0.0);
    let (second_document, second) = f.part(5.0);
    for (part, source) in [(first, second_document), (second, first_document)] {
        f.step(
            part,
            3,
            ModelingOperation::Insert(Insert {
                source,
                placement: Placement::default(),
                grounded: false,
                target: InsertTarget::Whole,
            }),
        );
    }
    let built = ModelCache::new().built(&f.view(), first).unwrap();
    assert!(built
        .errors
        .iter()
        .any(|e| e.error == WalkError::Insert(InsertError::Cycle)));
}

#[test]
fn a_tracked_view_of_a_cached_model_records_the_parts_it_places() {
    let (mut f, [leg, other, table]) = table();
    let (cache, before) = (ModelCache::new(), f.view());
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
