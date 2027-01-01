#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "dependencies/regions.rs"]
mod regions;
#[path = "dependencies/sweep.rs"]
mod sweep;

use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use common::{instance, Fixture};
use design_tools::{
    dependencies::{dependents, geometry, report, DependencyError, Report},
    PlanError,
};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    persistent_data::ModelingTransaction,
    ModelingModule,
};
use project::{Change, ChangeBuilder, DataId, Project, ProjectView};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

fn cache() -> ModelCache {
    ModelCache::new(modules::kinds())
}

fn check(cache: &ModelCache, before: &Arc<ProjectView>, after: &Arc<ProjectView>) -> Report {
    let trial = report(cache, before, after).unwrap();
    let strict = dependents(cache, before, after);
    if trial.introduced.is_empty() {
        let (affected, diagnostics) = strict.unwrap();
        assert_eq!(trial.affected, affected);
        assert_eq!(trial.diagnostics, diagnostics);
    } else {
        assert!(matches!(
            strict,
            Err(DependencyError::Plan(PlanError::Design(_)) | DependencyError::Step { .. })
        ));
    }
    trial
}

#[test]
fn the_step_and_its_placement_are_reported_without_the_formula() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    let cache = cache();
    let before = f.view();
    let cube = geometry(&cache.built(&before, part).unwrap());
    assert_eq!(cube["bodies"], 1);
    assert!((cube["volume_mm3"].as_f64().unwrap() - 1.).abs() < 1e-6);
    assert!((cube["area_mm2"].as_f64().unwrap() - 6.).abs() < 1e-6);
    let step = Uuid::from_u128(2);
    let depth = |name: &str| ModelingTransaction::SetExpression {
        step_id: step,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(name, Units::default())),
        settled: None,
    };
    f.part_change(part, depth("private_length"));
    let after = f.view();
    let trial = check(&cache, &before, &after);
    assert_eq!(trial.affected, [source, doc].into());
    assert!(trial
        .introduced
        .contains(&json!({"document":source,"kind":"step","step":step})));
    assert!(trial
        .introduced
        .contains(&json!({"document":doc,"kind":"source"})));
    // The edit is about this Part, so its step fails in the words of the model.
    let mut own = trial.diagnostics.clone();
    own.retain(|row| row["document"] == json!(source));
    let [row] = own.as_slice() else {
        panic!("one step fails: {own:?}");
    };
    let words = row["message"].as_str().expect("the model says why");
    assert!(words.contains("private_length"), "{words}");
    assert_eq!(
        *row,
        json!({"document":source,"severity":"error","step":step,"message":words})
    );
    let strict = dependents(&cache, &before, &after).unwrap_err();
    assert_eq!(strict.to_string(), words);
    // Those that only read it stay with what they are.
    let mut others = trial.diagnostics.clone();
    others.retain(|row| row["document"] != json!(source));
    assert!(!others.is_empty());
    assert!(!format!("{others:?}{:?}", trial.introduced).contains("private_length"));
    assert!(others.iter().all(|row| row.get("message").is_none()));
    f.part_change(part, depth("other_private_length"));
    let changed = check(&cache, &after, &f.view());
    assert_eq!(changed.diagnostics.len(), trial.diagnostics.len());
    assert!(changed
        .introduced
        .contains(&json!({"document":source,"kind":"step","step":step})));
    assert!(check(&cache, &after, &before).introduced.is_empty());
}

#[test]
fn a_new_missing_source_on_the_same_placement_is_a_new_failure() {
    let mut f = Fixture::new();
    let (doc, assembly) = f.document::<AssemblyModule>();
    let original = DataId::from_uuid(Uuid::new_v4());
    let replacement = DataId::from_uuid(Uuid::new_v4());
    f.place(assembly, 10, original, 0.);
    let before = f.view();
    let placement = Uuid::from_u128(10);
    f.change(assembly, AssemblyTransaction::RemoveInstance(placement));
    f.place(assembly, 10, replacement, 0.);
    let after = f.view();
    let trial = check(&cache(), &before, &after);
    assert_eq!(trial.introduced, [json!({"document":doc,"kind":"source"})]);
    assert_eq!(
        trial.diagnostics,
        [
            json!({"document":doc,"severity":"error","kind":"placement","id":placement}),
            json!({"document":doc,"severity":"error","kind":"source","id":placement}),
        ]
    );
}

#[test]
fn replacing_a_nested_failure_under_the_same_placement_keeps_the_path_private() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (_, empty) = f.document::<ModelingModule>();
    let inner = f.assembly();
    f.place(inner, 10, part, 0.);
    f.place(inner, 20, empty, 1.);
    let (parent, outer) = f.document::<AssemblyModule>();
    f.place(outer, 30, inner, 0.);
    let before = f.view();
    f.change(
        inner,
        AssemblyTransaction::RemoveInstance(Uuid::from_u128(20)),
    );
    f.place(inner, 21, empty, 1.);
    let trial = check(&cache(), &before, &f.view());
    assert!(trial
        .introduced
        .contains(&json!({"document":parent,"kind":"assembly"})));
    let parent_rows: Vec<_> = trial
        .diagnostics
        .into_iter()
        .filter(|row| row["document"] == json!(parent))
        .collect();
    assert_eq!(
        parent_rows,
        [json!({"document":parent,"severity":"error","kind":"placement","id":Uuid::from_u128(30)})]
    );
}

#[test]
fn an_open_preview_cannot_mask_a_new_failure_or_a_nested_omission() {
    use assembly_module::{
        build::{BuiltAssembly, SourceError},
        session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft, SessionChange},
    };

    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (_, empty) = f.document::<ModelingModule>();
    let (child, inner) = f.document::<AssemblyModule>();
    let (parent, outer) = f.document::<AssemblyModule>();
    f.place(inner, 10, part, 0.);
    f.place(outer, 30, inner, 0.);
    let before = f.view();
    let added = instance(20, empty, 1.);
    f.session::<AssemblyModule>(
        inner,
        SessionChange::OpenDraft(AssemblyDraft {
            draft: ItemDraft {
                item: DraftItem::Instance(added.clone()),
                origin: DraftOrigin::New(()),
                preview: true,
                history: vec![],
                redo: vec![],
            },
            parameters_only: false,
        }),
    );
    let preview = f.view();
    let cache = cache();
    let shown = cache
        .shown(&preview, inner)
        .unwrap()
        .output::<BuiltAssembly>()
        .unwrap();
    assert_eq!(shown.instance_errors, [(added.id, SourceError::Empty)]);
    let committed = cache.committed(&preview, inner).unwrap();
    let assembly = committed.output::<BuiltAssembly>().unwrap();
    assert!(assembly.instance_errors.is_empty());
    assert!(Arc::ptr_eq(
        &assembly.model,
        &cache.built(&preview, inner).unwrap()
    ));

    // Applying a trial starts a fresh session. The source view still has the
    // same empty placement open in a dialog when the two builds are compared.
    let mut scratch = f.project().fork_replica(f.project().user());
    let mut changes = ChangeBuilder::from(preview.as_ref());
    changes.push(Change::new_transaction::<AssemblyModule>(
        inner,
        AssemblyTransaction::AddInstance(added),
    ));
    scratch.apply_changes(changes, f.registry()).unwrap();
    let after = Arc::new(scratch.create_view(f.registry()).unwrap());

    let plain = check(&cache, &before, &after);
    assert!(plain
        .introduced
        .contains(&json!({"document":child,"kind":"placement"})));
    assert!(plain
        .introduced
        .contains(&json!({"document":parent,"kind":"assembly"})));
    let drafted = check(&cache, &preview, &after);
    assert_eq!(drafted.affected, plain.affected);
    assert_eq!(drafted.introduced, plain.introduced);
    assert_eq!(drafted.diagnostics, plain.diagnostics);
    assert!(check(&cache, &after, &preview).diagnostics.is_empty());
}

#[test]
fn an_override_cycle_and_the_step_it_breaks_have_one_public_cause() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let width = Parameter::new("width", "10 mm");
    let mut height = Parameter::new("height", "20 mm");
    for parameter in [&width, &height] {
        f.part_change(part, ModelingTransaction::SetParameter(parameter.clone()));
    }
    f.part_change(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("width", Units::default())),
            settled: None,
        },
    );
    let (doc, assembly) = f.document::<AssemblyModule>();
    let mut placed = instance(10, part, 0.);
    placed
        .overrides
        .insert(width.id, Expression::new("height", Units::default()));
    f.change(assembly, AssemblyTransaction::AddInstance(placed));
    let before = f.view();
    height.expression = Expression::new("width", Units::default());
    f.part_change(part, ModelingTransaction::SetParameter(height));
    let after = f.view();
    let cache = cache();
    let trial = check(&cache, &before, &after);
    assert_eq!(trial.affected, [source, doc].into());
    assert_eq!(
        trial.introduced,
        [
            json!({"document":doc,"kind":"override"}),
            json!({"document":doc,"kind":"placement"}),
            json!({"document":doc,"kind":"source"}),
        ]
    );
}

#[test]
fn an_unused_override_still_blocks_a_cycle_in_a_source_parameter() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let width = Parameter::new("width", "10 mm");
    let mut height = Parameter::new("height", "20 mm");
    for parameter in [&width, &height] {
        f.part_change(part, ModelingTransaction::SetParameter(parameter.clone()));
    }
    let (doc, assembly) = f.document::<AssemblyModule>();
    let mut placed = instance(10, part, 0.);
    placed
        .overrides
        .insert(width.id, Expression::new("height", Units::default()));
    f.change(assembly, AssemblyTransaction::AddInstance(placed));
    let before = f.view();
    height.expression = Expression::new("width", Units::default());
    f.part_change(part, ModelingTransaction::SetParameter(height));
    let after = f.view();
    let cache = cache();
    let trial = check(&cache, &before, &after);
    assert_eq!(trial.affected, [source, doc].into());
    assert_eq!(
        trial.introduced,
        [json!({"document":doc,"kind":"override"})]
    );
    let diagnostics =
        [json!({"document":doc,"severity":"error","kind":"override","id":Uuid::from_u128(10)})];
    assert_eq!(trial.diagnostics, diagnostics);
    assert!(matches!(
        dependents(&cache, &before, &after),
        Err(DependencyError::Plan(PlanError::Design(message))) if message.starts_with("A placement override became invalid.")
            && message.contains(&doc.uuid().to_string())
    ));
    assert!(check(&cache, &after, &before).introduced.is_empty());

    // A real resize succeeds even while the placement's unused formula still
    // cycles. The read-only trial names that placement without its formula.
    let depth = Parameter::new("depth", "3 mm");
    let depth_id = depth.id;
    f.part_change(part, ModelingTransaction::SetParameter(depth));
    f.part_change(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let resized = f.view();
    let model = cache.built(&resized, part).unwrap();
    assert!((model.shape.volume() - 3.).abs() < 1e-6);
    let unchanged = report(&cache, &after, &resized).unwrap();
    assert!(unchanged.introduced.is_empty());
    assert_eq!(unchanged.diagnostics, diagnostics);
    assert!(dependents(&cache, &after, &resized).unwrap().1.is_empty());

    let result = design_tools::validation::check(
        f.project(),
        f.registry(),
        &cache,
        source.uuid(),
        Some(depth_id),
    )
    .unwrap();
    for (index, volume) in [2.7, 3.3].into_iter().enumerate() {
        let sample = &result["trials"][index];
        assert!((sample["geometry"]["volume_mm3"].as_f64().unwrap() - volume).abs() < 1e-6);
        assert_eq!(sample["introduced"], json!([]));
        assert_eq!(sample["diagnostics"], json!(unchanged.diagnostics));
        assert_eq!(sample["status"], "warning");
    }
}

#[test]
fn only_the_improvement_from_a_lost_to_a_repaired_dimension_is_accepted() {
    let reg = modules::registry();
    let plate = Project::from_bytes(
        include_bytes!("../../cadara/tests/data/assistant-drawing/plate"),
        &reg,
    )
    .unwrap();
    let history = plate.history(&reg).unwrap();
    let at = |position| {
        let key = history.entry(position).unwrap().key;
        let copy = plate
            .read_only_at(&reg, Some(key), project::UserStateAt::Present)
            .unwrap();
        Arc::new(copy.create_view(&reg).unwrap())
    };
    let (sure, lost, repaired) = (at(11), at(12), at(13));
    let cache = cache();
    for (before, after) in [(&sure, &repaired), (&repaired, &lost)] {
        let trial = check(&cache, before, after);
        assert!(trial
            .introduced
            .iter()
            .any(|issue| issue["kind"] == "uncertain_dimension"));
    }
    let improved = check(&cache, &lost, &repaired);
    assert!(improved.introduced.is_empty());
    assert!(improved
        .diagnostics
        .iter()
        .any(|issue| issue["trust"] == "repaired"));
}

#[test]
fn a_change_without_a_document_never_returns_a_report() {
    let mut project = Project::new();
    let reg = modules::registry();
    let before = Arc::new(project.create_view(&reg).unwrap());
    let mut changes = ChangeBuilder::from(before.as_ref());
    before.create_data::<ModelingModule>(&mut changes);
    project.apply_changes(changes, &reg).unwrap();
    let after = Arc::new(project.create_view(&reg).unwrap());
    let cache = cache();
    assert_eq!(
        report(&cache, &before, &after).unwrap_err(),
        DependencyError::MissingOwner
    );
    assert_eq!(
        dependents(&cache, &before, &after).unwrap_err(),
        DependencyError::MissingOwner
    );
}

#[test]
fn neither_mode_truncates_a_large_repair_or_accepts_an_unreported_regression() {
    let mut f = Fixture::new();
    let assembly = f.assembly();
    let before = f.view();
    let missing = DataId::from_uuid(Uuid::new_v4());
    let with_missing = |count| {
        let mut project = f.project().fork_replica(f.project().user());
        let mut changes = ChangeBuilder::from(before.as_ref());
        for id in 1..=count {
            let tx = AssemblyTransaction::AddInstance(instance(id, missing, 0.));
            changes.push(Change::new_transaction::<AssemblyModule>(assembly, tx));
        }
        project.apply_changes(changes, f.registry()).unwrap();
        Arc::new(project.create_view(f.registry()).unwrap())
    };
    // Two issues per placement, one for the placement and one for its missing source.
    let (limit, over, initial) = (with_missing(128), with_missing(129), with_missing(130));
    let cache = cache();
    let partial = check(&cache, &initial, &limit);
    assert_eq!(partial.diagnostics.len(), 256);
    assert!(partial.introduced.is_empty());
    let too_large =
        |error: DependencyError| matches!(error, DependencyError::Plan(e) if e.is_too_large());
    assert!(too_large(report(&cache, &initial, &over).unwrap_err()));
    assert!(too_large(dependents(&cache, &initial, &over).unwrap_err()));
    assert!(too_large(report(&cache, &before, &over).unwrap_err()));
    assert!(matches!(
        dependents(&cache, &before, &over),
        Err(DependencyError::Plan(PlanError::Design(_)))
    ));
}
