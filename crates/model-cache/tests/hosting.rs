use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::session_data;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView, TrackedProjectView};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

/// A table placing a 1 mm high leg as instances 1, 2 and 3, the third overriding its height
/// with 5 mm.
fn table_with_a_leg() -> (Fixture, DataId, DataId) {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(
        leg,
        ModelingTransaction::SetExpression {
            step_id: EXTRUDE,
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let table = f.assembly();
    for (id, x) in [(1, 0.0), (2, 2.0), (3, 4.0)] {
        f.place(table, id, leg, x);
    }
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(3),
            change: InstanceChange::SetOverrides(ParameterOverrides::from([(
                depth.id,
                Expression::new("5 mm", Units::default()),
            )])),
        },
    );
    (f, leg, table)
}

/// The extrude of the leg, whose depth reads the parameter `depth`.
const EXTRUDE: Uuid = Uuid::from_u128(2);

/// The table and leg of [`table_with_a_leg`] with the draft typing 3 mm open.
fn table_with_a_drafted_leg() -> (Fixture, DataId, DataId) {
    let (mut f, leg, table) = table_with_a_leg();
    f.open_depth_draft(leg, EXTRUDE, 3.0);
    (f, leg, table)
}

fn hosting(cache: &Arc<ModelCache>, f: &Fixture, table: DataId, leg: DataId) -> Arc<BuiltModel> {
    hosting_on(cache, f.view(), table, leg)
}

fn hosting_on(
    cache: &Arc<ModelCache>,
    view: Arc<ProjectView>,
    table: DataId,
    leg: DataId,
) -> Arc<BuiltModel> {
    let (tracked, _) = TrackedProjectView::new(view);
    let (shown, settled) = cache
        .hosting_tracked(&tracked, table, &[Uuid::from_u128(1)], leg)
        .unwrap();
    assert!(settled, "a cache building where asked never stands in");
    Arc::clone(shown.model())
}

/// The height of each instance the model shows, `None` for one left out.
fn heights(model: &BuiltModel) -> Vec<Option<f64>> {
    model
        .occurrences
        .iter()
        .map(|o| {
            o.shown.then(|| {
                let (min, max) = o.source.shape.bounding_box().unwrap();
                (max[2] - min[2]).round()
            })
        })
        .collect()
}

#[test]
fn a_host_shows_the_draft_of_the_edited_part_and_leaves_out_the_edited_instance() {
    let (f, leg, table) = table_with_a_drafted_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    assert_eq!(
        heights(&hosting(&cache, &f, table, leg)),
        [None, Some(3.0), Some(3.0)],
        "instance 2 shows the draft, and so does instance 3, whose override the typed depth no longer reads"
    );
}

#[test]
fn export_and_the_assembly_tab_keep_the_committed_part() {
    let (f, leg, table) = table_with_a_drafted_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let _ = hosting(&cache, &f, table, leg);
    let view = f.view();
    let committed = [Some(1.0), Some(1.0), Some(5.0)];
    assert_eq!(heights(&cache.built(&view, table).unwrap()), committed);
    assert_eq!(
        heights(cache.shown(&view, table).unwrap().model()),
        committed
    );
}

#[test]
fn the_host_follows_the_draft_as_it_changes_and_closes() {
    let (mut f, leg, table) = table_with_a_drafted_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let _ = hosting(&cache, &f, table, leg);
    f.type_depth(leg, EXTRUDE, 4.0);
    assert_eq!(heights(&hosting(&cache, &f, table, leg))[1], Some(4.0));
    f.session::<ModelingModule>(leg, session_data::SessionChange::CloseDraft);
    assert_eq!(heights(&hosting(&cache, &f, table, leg))[1], Some(1.0));
}

#[test]
fn a_host_built_before_the_draft_opens_follows_the_draft_from_then_on() {
    let (mut f, leg, table) = table_with_a_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let other = |f: &Fixture| heights(&hosting(&cache, f, table, leg));
    assert_eq!(other(&f), [None, Some(1.0), Some(5.0)]);
    f.open_depth_draft(leg, EXTRUDE, 3.0);
    assert_eq!(other(&f), [None, Some(3.0), Some(3.0)], "the draft opened");
    f.type_depth(leg, EXTRUDE, 4.0);
    assert_eq!(other(&f)[1], Some(4.0), "the draft changed");
    f.session::<ModelingModule>(leg, session_data::SessionChange::UndoDraft);
    assert_eq!(other(&f)[1], Some(3.0), "an undo inside the draft");
    f.session::<ModelingModule>(leg, session_data::SessionChange::CloseDraft);
    assert_eq!(other(&f)[1], Some(1.0), "the draft cancelled");
    f.open_depth_draft(leg, EXTRUDE, 6.0);
    assert_eq!(other(&f)[1], Some(6.0), "a second draft");
    let drafted = f.view();
    f.session::<ModelingModule>(leg, session_data::SessionChange::CloseDraft);
    f.modeling(
        leg,
        ModelingTransaction::SetExpression {
            step_id: EXTRUDE,
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("6 mm", Units::default())),
            settled: None,
        },
    );
    assert_eq!(other(&f)[1], Some(6.0), "the draft accepted");
    let accepted = f.view();
    f.open_depth_draft(leg, EXTRUDE, 2.0);
    assert_eq!(other(&f)[1], Some(2.0), "a draft after the accept");
    assert_eq!(
        heights(&hosting_on(&cache, drafted, table, leg))[1],
        Some(6.0),
        "back before the accept, the second draft open"
    );
    assert_eq!(
        heights(&hosting_on(&cache, accepted, table, leg))[1],
        Some(6.0),
        "back to the accept, no draft open"
    );
}

#[test]
fn releasing_a_host_drops_its_build_and_the_drafted_part_it_placed() {
    let (f, leg, table) = table_with_a_drafted_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let built = hosting(&cache, &f, table, leg);
    let drafted = Arc::downgrade(&built.occurrences[1].source);
    let host = Arc::downgrade(&built);
    drop(built);
    assert!(host.upgrade().is_some(), "the cache keeps the host");
    cache.release_hosting(table, &[Uuid::from_u128(1)], table);
    assert!(host.upgrade().is_none(), "the host's build is gone");
    assert!(drafted.upgrade().is_none(), "the drafted leg is gone");
    assert!(
        cache.built(&f.view(), leg).is_ok(),
        "the leg itself still builds"
    );
}

/// Types `expression` into the depth of the leg's extrude in its open draft.
fn type_depth_expression(f: &mut Fixture, leg: DataId, expression: &str) {
    f.session::<ModelingModule>(leg, session_data::SessionChange::CheckpointDraft);
    f.session::<ModelingModule>(
        leg,
        session_data::SessionChange::EditDraft(ModelingTransaction::SetExpression {
            step_id: EXTRUDE,
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new(expression, Units::default())),
            settled: None,
        }),
    );
}

/// The height of the leg edited in place at instance `id` of the table.
fn placed_height(
    cache: &Arc<ModelCache>,
    f: &Fixture,
    table: DataId,
    leg: DataId,
    id: u128,
) -> f64 {
    let (tracked, _) = TrackedProjectView::new(f.view());
    let placed = model_cache::Placed {
        host: table,
        instance: Uuid::from_u128(id),
    };
    let (shown, settled) = cache.placed_tracked(&tracked, leg, placed).unwrap();
    assert!(settled, "a cache building where asked never stands in");
    let model = shown.model();
    // An open draft's step shows as its preview, outside the shape.
    let shape = model
        .preview
        .as_ref()
        .and_then(|preview| preview.added.first())
        .unwrap_or(&model.shape);
    let (min, max) = shape.bounding_box().unwrap();
    (max[2] - min[2]).round()
}

#[test]
fn instances_with_overrides_show_the_draft_with_their_own_values() {
    let (mut f, leg, table) = table_with_a_leg();
    f.open_depth_draft(leg, EXTRUDE, 1.0);
    type_depth_expression(&mut f, leg, "depth * 2");
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    assert_eq!(
        heights(&hosting(&cache, &f, table, leg)),
        [None, Some(2.0), Some(10.0)],
        "instance 3 doubles its own 5 mm"
    );
    type_depth_expression(&mut f, leg, "depth * 3");
    assert_eq!(
        heights(&hosting(&cache, &f, table, leg)),
        [None, Some(3.0), Some(15.0)],
        "both follow the draft as it changes"
    );
}

#[test]
fn the_instance_edited_in_place_builds_with_its_overrides() {
    let (mut f, leg, table) = table_with_a_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    assert_eq!(placed_height(&cache, &f, table, leg, 3), 5.0);
    assert_eq!(placed_height(&cache, &f, table, leg, 1), 1.0);
    f.open_depth_draft(leg, EXTRUDE, 1.0);
    type_depth_expression(&mut f, leg, "depth * 2");
    assert_eq!(
        placed_height(&cache, &f, table, leg, 3),
        10.0,
        "the draft shows with the instance's values"
    );
    assert_eq!(placed_height(&cache, &f, table, leg, 1), 2.0);
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(3),
            change: InstanceChange::SetOverrides(ParameterOverrides::new()),
        },
    );
    assert_eq!(
        placed_height(&cache, &f, table, leg, 3),
        2.0,
        "a reset override shows the part's own values"
    );
}

#[test]
fn an_instance_without_overrides_shares_the_part_s_own_build() {
    let (mut f, leg, table) = table_with_a_leg();
    f.open_depth_draft(leg, EXTRUDE, 3.0);
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let (tracked, _) = TrackedProjectView::new(f.view());
    let placed = model_cache::Placed {
        host: table,
        instance: Uuid::from_u128(2),
    };
    let (in_place, _) = cache.placed_tracked(&tracked, leg, placed).unwrap();
    let (own, _) = cache.shown_tracked(&tracked, leg).unwrap();
    assert!(Arc::ptr_eq(in_place.model(), own.model()));
}

#[test]
fn the_host_says_where_it_placed_the_edited_instance() {
    let (f, leg, table) = table_with_a_drafted_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    assert!(cache
        .hosted_placement(table, &[Uuid::from_u128(2)], leg)
        .is_none());
    let (tracked, _) = TrackedProjectView::new(f.view());
    let _ = cache.hosting_tracked(&tracked, table, &[Uuid::from_u128(2)], leg);
    let placement = cache
        .hosted_placement(table, &[Uuid::from_u128(2)], leg)
        .expect("the host built");
    assert!((placement.translation.vector.x - 2.0).abs() < 1e-9);
}

#[test]
fn releasing_a_host_drops_the_part_built_with_the_instance_s_overrides() {
    let (f, leg, table) = table_with_a_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let (tracked, _) = TrackedProjectView::new(f.view());
    let placed = model_cache::Placed {
        host: table,
        instance: Uuid::from_u128(3),
    };
    let (shown, _) = cache.placed_tracked(&tracked, leg, placed).unwrap();
    let kept = Arc::downgrade(shown.model());
    drop(shown);
    assert!(kept.upgrade().is_some(), "the cache keeps the build");
    cache.release_hosting(table, &[Uuid::from_u128(3)], table);
    assert!(kept.upgrade().is_none(), "releasing the host drops it");
}

/// The height of `model`, the open draft's preview where it has one.
fn height(model: &BuiltModel) -> f64 {
    let shape = model
        .preview
        .as_ref()
        .and_then(|preview| preview.added.first())
        .unwrap_or(&model.shape);
    let (min, max) = shape.bounding_box().unwrap();
    (max[2] - min[2]).round()
}

#[test]
fn the_host_lists_the_builds_to_the_end_it_ran_with_the_draft() {
    let (mut f, leg, table) = table_with_a_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let _ = hosting(&cache, &f, table, leg);
    assert!(
        cache
            .hosted_runs(table, &[Uuid::from_u128(1)], leg)
            .is_empty(),
        "without a draft nothing builds with it"
    );
    f.open_depth_draft(leg, EXTRUDE, 1.0);
    type_depth_expression(&mut f, leg, "depth * 2");
    let _ = hosting(&cache, &f, table, leg);
    let mut runs: Vec<(Option<Uuid>, f64)> = cache
        .hosted_runs(table, &[Uuid::from_u128(1)], leg)
        .into_iter()
        .map(|run| (run.overrides, height(&run.value.unwrap())))
        .collect();
    runs.sort_by_key(|run| run.0);
    let view = f.view();
    let overrides = view
        .open_data_by_id::<assembly_module::AssemblyModule>(table)
        .unwrap()
        .persistent
        .instance(Uuid::from_u128(3))
        .unwrap()
        .overrides
        .clone();
    let id = model_cache::override_id(&view, leg, &overrides);
    assert!(id.is_some(), "instance 3 overrides the depth");
    assert_eq!(runs, [(None, 2.0), (id, 10.0)]);
}

#[test]
fn the_part_s_own_values_build_with_its_draft_only_while_one_is_open() {
    let (mut f, leg, _) = table_with_a_leg();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    assert!(cache.drafted_ready(&f.view(), leg).is_none());
    f.open_depth_draft(leg, EXTRUDE, 1.0);
    type_depth_expression(&mut f, leg, "depth * 4");
    let drafted = cache
        .drafted_ready(&f.view(), leg)
        .expect("a draft is open");
    assert_eq!(height(&drafted), 4.0);
}
