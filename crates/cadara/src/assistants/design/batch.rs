//! Typed plans. A trial can have many intermediate views, but the project
//! receives one Changes entry with exactly the ordered writes checked here.
use super::{
    assembly_edit::Failures, document, edit, extrusion, inspect, problem, Answer, Error,
    ModelingModule,
};
use assembly_module::{build::BuiltAssembly, AssemblyModule};
use desktop_mcp::policy::{Operation, StepTarget};
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use model_io::dimension::Trust;
use modeling_module::{
    expression::ExpressionError,
    operation::{
        extrude::{ExtrudeChange, ExtrudeExtent},
        ModelingChange,
    },
    persistent_data::ModelingTransaction,
};
use project::{Change, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

pub fn expected(
    view: &ProjectView,
    operations: &[Operation],
) -> Result<Vec<(DataId, ModelingTransaction)>, Error> {
    let mut depths = BTreeMap::new();
    operations
        .iter()
        .enumerate()
        .map(|(index, op)| {
            let result = (|| {
                let Operation::ChangeExtrude {
                    document: root,
                    step: StepTarget::Id(id),
                    distance_mm,
                    ..
                } = op
                else {
                    return Err(Error::Invalid);
                };
                let data = document(view, *root)?.primary();
                let part = view
                    .open_data_by_id::<ModelingModule>(data)
                    .ok_or(Error::Invalid)?;
                let mut steps = part.persistent.steps().iter().filter(|s| s.id == *id);
                let step = steps.next().ok_or(Error::Stale)?;
                if steps.next().is_some() {
                    return Err(Error::Invalid);
                }
                let old = extrusion::literal_depth(step)
                    .ok_or_else(|| problem(untranslated("Inspect an editable literal Extrude.")))?;
                if !desktop_mcp::policy::valid_distance_mm(old.abs()) {
                    return Err(problem(untranslated(
                        "The original distance is outside the range Revert can restore.",
                    )));
                }
                let depth = distance_mm.copysign(old);
                let previous = depths.entry((data, *id)).or_insert(old);
                if depth.to_bits() == previous.to_bits() {
                    return Err(Error::Invalid);
                }
                *previous = depth;
                Ok((
                    data,
                    ModelingTransaction::Edit {
                        step_id: *id,
                        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(
                            ExtrudeExtent::Blind { depth },
                        )),
                    },
                ))
            })();
            result.map_err(|e| e.at(index))
        })
        .collect()
}

pub fn apply(
    project: &mut Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    operations: &[Operation],
    preview: bool,
) -> Answer {
    let before = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
    let writes = expected(&before, operations)?;
    let mut trial = project.fork_replica(project.user());
    let mut cb = ChangeBuilder::from(before.as_ref());
    let mut aliases = BTreeMap::new();
    let mut results = Vec::new();
    let mut ids = BTreeSet::new();
    for (index, (op, (data, tx))) in operations.iter().zip(writes).enumerate() {
        let Operation::ChangeExtrude {
            document,
            step: StepTarget::Id(step),
            distance_mm,
            output,
        } = op
        else {
            return Err(Error::Invalid);
        };
        let current = Arc::new(trial.create_view(reg).map_err(|_| Error::Failed)?);
        let adjustment = edit::ExtrudeEdit {
            batch: true,
            document: *document,
            step: *step,
            distance_mm: *distance_mm,
        };
        let result = adjustment
            .apply(&mut trial, reg, &current, cache, preview)
            .map_err(|e| e.at(index))?;
        results.push(json!({"document":document,"step":step,"distance_mm":distance_mm,"volume_mm3":result["geometry_after"]["volume_mm3"]}));
        if let Some(name) = output {
            aliases.insert(name, json!({"step":step,"document":document}));
        }
        ids.insert(step);
        cb.push(Change::new_transaction::<ModelingModule>(data, tx));
    }
    project.apply_changes(cb, reg).map_err(|_| Error::Failed)?;
    let after = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
    let actual = trial.create_view(reg).map_err(|_| Error::Failed)?;
    if !after.outdated_since(&actual).is_empty() || !actual.outdated_since(&after).is_empty() {
        return Err(Error::Failed);
    }
    let (affected, diagnostics) = dependents(cache, &before, &after)?;
    if affected.is_empty() {
        return Err(problem(untranslated("The batch made no change.")));
    }
    Ok(
        json!({"preview":preview,"aliases":aliases,"operations":results,"affected_documents":affected,"changed_ids":ids,"diagnostics":diagnostics}),
    )
}

fn issues(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<(Vec<Value>, Failures), Error> {
    let mut failures = Failures::default();
    let mut issues = Vec::new();
    if let Some(drawing) = view.open_data_by_id::<DrawingModule>(data) {
        let drawing = drawing.persistent;
        for sheet in drawing.sheets() {
            for item in sheet.views() {
                let Some((source, seen)) = drawing.seen(item.id) else {
                    issues.push(json!({"severity":"error","kind":"missing_view","view":item.id}));
                    continue;
                };
                let Ok(model) = inspect::build(cache, view, source) else {
                    issues.push(json!({"severity":"error","kind":"missing_source","view":item.id}));
                    continue;
                };
                let mut looking = model_io::dimension::Looking {
                    frame: drawing_workspace::lines::frame_of(seen),
                    seen,
                    factor: drawing.scale_of(item.id).unwrap_or(sheet.scale).factor(),
                    middle: [0.; 2],
                    apart: BTreeMap::new(),
                };
                if let Some(id) = drawing.explosion(item.id) {
                    let explosion = view
                        .open_data_by_id::<AssemblyModule>(source)
                        .and_then(|a| a.persistent.explosion(id));
                    if let Some(explosion) = explosion {
                        let places = model
                            .occurrences
                            .iter()
                            .map(|p| (p.id, p.placement))
                            .collect();
                        looking.apart = explosion.shifts(
                            &places,
                            assembly_module::explosion::Extent::APART,
                            &|part| assembly_module::tool::explode::middle_in(&model, part),
                        );
                    } else {
                        issues.push(
                            json!({"severity":"error","kind":"missing_explosion","view":item.id}),
                        );
                    }
                }
                for dimension in sheet.dimensions().iter().filter(|d| d.view == item.id) {
                    let writing = model_io::dimension::Writing {
                        unit: drawing.length(),
                        decimals: dimension.decimals,
                    };
                    let trust = match looking.measure(&model, &dimension.measures, writing).trust {
                        Trust::Sure => continue,
                        Trust::Repaired => "repaired",
                        Trust::Lost(_) => "lost",
                    };
                    issues.push(json!({"severity":"error","kind":"uncertain_dimension","dimension":dimension.id,"trust":trust}));
                }
            }
        }
        return Ok((issues, failures));
    }
    let built = inspect::build(cache, view, data)?;
    for error in &built.errors {
        issues.push(json!({"severity":"error","step":error.step,"private":error}));
    }
    for warning in &built.warnings {
        issues.push(json!({"severity":"warning","step":warning.step}));
    }
    if let Some(owner) = view.open_data_by_id::<AssemblyModule>(data) {
        let assembly = cache
            .shown(view, data)
            .and_then(|s| s.output::<BuiltAssembly>())
            .ok_or(Error::Failed)?;
        failures = Failures::collect(cache, view, owner.persistent, &assembly)?;
        for (mut issue, reason) in inspect::assembly_issues(&assembly, &failures) {
            issue["private"] = reason;
            issues.push(issue);
        }
        // Keep failure evidence for exact comparison only. Its source ids
        // and messages may name inputs that cannot be disclosed.
        for failure in &assembly.failures {
            issues.push(
                json!({"severity":"error","kind":"source","id":failure.instance,"private":failure}),
            );
        }
        for (instance, step) in &assembly.override_failures {
            issues.push(json!({"severity":"error","kind":"override","id":instance,"private":step}));
        }
        for (id, snap) in &assembly.joint_warnings {
            issues.push(json!({"severity":"warning","kind":"joint_snap","id":id,"snap":snap}));
        }
        for id in &assembly.pattern_warnings {
            issues.push(json!({"severity":"warning","kind":"pattern_axis","id":id}));
        }
    }
    Ok((issues, failures))
}

#[derive(PartialEq, Eq)]
enum OverrideFailure {
    Expression(ExpressionError),
    TooLarge,
}

// A source edit can invalidate a placement formula even if no modeling step
// reads it. Compare each effective override with its own prior failure, keeping
// parameter names and source identifiers out of the response.
fn invalid_overrides(
    view: &ProjectView,
    data: DataId,
) -> BTreeMap<(Uuid, DataId, Uuid), OverrideFailure> {
    let mut failures = BTreeMap::new();
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return failures;
    };
    for item in assembly.persistent.instances() {
        if item.overrides.is_empty() {
            continue;
        }
        let Some(source) = view.open_data_by_id::<ModelingModule>(item.source) else {
            continue;
        };
        let part = source.persistent;
        let effective = part.effective_overrides(&item.overrides);
        if effective.is_empty() {
            continue;
        }
        let outer = model_cache::outer_parameters(view, item.source);
        let placed = part.overridden(&effective);
        let reads = placed.parameter_reads(&outer, None);
        for set in placed
            .parameters()
            .iter()
            .filter(|p| effective.contains_key(&p.id))
        {
            let key = (item.id, item.source, set.id);
            if let Err(error) = part.check_override(set.id, &set.expression, &effective, &outer) {
                failures.insert(key, OverrideFailure::Expression(error));
            } else if let Some(unit) = reads.unit_in_place(Some(&set.name), set, reads.scope()) {
                match set.expression.evaluate(unit, reads.scope()) {
                    Err(error) => {
                        failures.insert(key, OverrideFailure::Expression(error));
                    }
                    Ok(value) if unit.size_refusal(value).is_some() => {
                        failures.insert(key, OverrideFailure::TooLarge);
                    }
                    Ok(_) => {}
                }
            }
        }
    }
    failures
}

pub fn dependents(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
) -> Result<(BTreeSet<project::DocumentId>, Vec<Value>), Error> {
    let failed = || {
        problem(untranslated(
            "A dependent model failed to rebuild. Inspect its inputs.",
        ))
    };
    let mut affected = BTreeSet::new();
    let mut diagnostics = Vec::new();
    for data in after.outdated_since(before) {
        let owner = after.owner_of(data).ok_or(Error::Denied)?;
        affected.insert(owner);
        let (mut baseline, previous) = issues(cache, before, data)?;
        let (current, failures) = issues(cache, after, data)?;
        failures.check(&previous).map_err(|_| failed())?;
        let invalid = invalid_overrides(after, data);
        if !invalid.is_empty() {
            let old = invalid_overrides(before, data);
            if invalid
                .iter()
                .any(|(key, error)| old.get(key) != Some(error))
            {
                return Err(problem(untranslated(
                    "A placement override became invalid. Check its source parameters, units and circular references.",
                )));
            }
        }
        for mut issue in current {
            // A repaired dimension still exports with a warning. Losing it
            // omits it entirely. Allow the improvement in the other direction.
            if let Some(index) = baseline.iter().position(|old| {
                *old == issue
                    || (old["trust"] == "lost"
                        && issue["trust"] == "repaired"
                        && old["dimension"] == issue["dimension"])
            }) {
                baseline.swap_remove(index);
            } else if issue["severity"] == "error" {
                return Err(failed());
            }
            if diagnostics.len() >= 256 {
                return Err(Error::TooLarge);
            }
            issue
                .as_object_mut()
                .ok_or(Error::Failed)?
                .remove("private");
            issue["document"] = json!(owner);
            diagnostics.push(issue);
        }
    }
    Ok((affected, diagnostics))
}

mod planner;
pub use planner::{plan_checked, resolve, seed};
