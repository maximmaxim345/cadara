//! Typed plans. A trial can have many intermediate views, but the project
//! receives one Changes entry with exactly the ordered writes checked here.
use super::{
    document, edit, extrusion, inspect, problem, Answer, AssemblyModule, DrawingModule, Error,
    ModelingModule,
};
use design_tools::commands::Exposure;
use design_tools::dependencies::{self, DependencyError};
use desktop_mcp::policy::{Operation, StepTarget};
use model_cache::ModelCache;
use modeling_module::{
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

/// Who may use the command of `op`. The authority asks here, where its tests
/// can reserve one.
pub const fn exposure(op: &Operation) -> Exposure {
    op.exposure()
}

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
                    .ok_or_else(|| Error::input(design_tools::commands::NO_PART))?;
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
                    return Err(Error::input(untranslated(
                        "The Extrude already has this distance.",
                    )));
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
    let authors = operations
        .iter()
        .enumerate()
        .filter_map(|(index, op)| match op {
            Operation::ChangeExtrude {
                step: StepTarget::Id(step),
                ..
            } => Some((*step, index)),
            _ => None,
        });
    let (affected, diagnostics) = dependents_by(cache, &before, &after, &authors.collect())?;
    if affected.is_empty() {
        return Err(problem(untranslated("The batch made no change.")));
    }
    Ok(
        json!({"preview":preview,"aliases":aliases,"operations":results,"affected_documents":affected,"changed_ids":ids,"diagnostics":diagnostics}),
    )
}

/// The documents a change reaches and what their builds say. A step that fails now is reported
/// under its name.
pub fn dependents(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
) -> Result<(BTreeSet<project::DocumentId>, Vec<Value>), Error> {
    dependents_by(cache, before, after, &BTreeMap::new())
}

/// Like [`dependents`], with a step that fails now at the operation of `authors` that changed it.
fn dependents_by(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
    authors: &BTreeMap<Uuid, usize>,
) -> Result<(BTreeSet<project::DocumentId>, Vec<Value>), Error> {
    dependencies::dependents(cache, before, after).map_err(|error| match error {
        DependencyError::MissingOwner => Error::Denied,
        DependencyError::Plan(error) => error.into(),
        DependencyError::Step {
            data,
            step,
            message,
        } => match authors.get(&step) {
            Some(index) => Error::Design(message).at(*index),
            None => Error::Design(match after.open_data_by_id::<ModelingModule>(data) {
                Some(part) => super::part_edit::named(part.persistent, step, &message),
                None => message,
            }),
        },
    })
}

mod planner;
mod unproven;
pub use planner::{plan_checked, resolve, scope, seed};
