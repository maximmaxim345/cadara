//! Typed plans are internal worker output. Only the exact ordered transactions
//! for the approved documents may cross into the proposal. No client-supplied
//! transaction, new data, history choice, attachment or user state is accepted.
#[path = "typed/permissions.rs"]
mod permissions;
#[path = "typed/restore.rs"]
mod restore;
pub(super) use permissions::allowed;
use permissions::check_group;

use super::super::design::batch;
use super::{changes, Error, Tool};
use assembly_module::{assembly::AssemblyTransaction as Assembly, AssemblyModule};
use desktop_mcp::policy::Operation;
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use modeling_module::{persistent_data::ModelingTransaction as Part, ModelingModule};
use project::{
    Change, ChangeBuilder, DataId, DocumentId, LogEntry, LogPayload, ModuleRegistry, Project,
    ProjectSource, ProjectView,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;

// Limit both the authored changes and the work needed to compensate them.
// A single operation may produce several field edits and solver corrections.
const MAX_WRITES: usize = 4096;

pub(super) fn operations(tool: &Tool) -> Option<(&[Operation], bool)> {
    match tool {
        Tool::Batch {
            operations,
            preview,
        } if !matches!(operations.first(), Some(Operation::ChangeExtrude { .. })) => {
            Some((operations, *preview))
        }
        _ => None,
    }
}

fn same(a: &Change, b: &Change) -> bool {
    matches!(
        (a, b),
        (Change::Transaction { .. }, Change::Transaction { .. })
    ) && (a
        .transaction::<ModelingModule>()
        .is_some_and(|t| Some(t) == b.transaction::<ModelingModule>())
        || a.transaction::<AssemblyModule>()
            .is_some_and(|t| Some(t) == b.transaction::<AssemblyModule>())
        || a.transaction::<DrawingModule>()
            .is_some_and(|t| Some(t) == b.transaction::<DrawingModule>()))
}

fn apply_exact(
    project: &mut Project,
    reg: &ModuleRegistry,
    view: &ProjectView,
    writes: &[Change],
) -> Result<(), Error> {
    if writes.is_empty() || writes.len() > MAX_WRITES {
        return Err(Error::TooLarge);
    }
    let start = project.log_len();
    let mut cb = ChangeBuilder::from(view);
    for write in writes {
        cb.push(write.clone());
    }
    project.apply_changes(cb, reg).map_err(|_| Error::Failed)?;
    let delta = &project.log()[start..];
    let actual = changes::session_changes(delta, project.user(), project.current_branch())?;
    if !project.is_same_source_as(view)
        || !matches!(delta,[_,edit] if edit.scope().is_none() && edit.past_bounds(reg).is_none())
        || actual.len() != writes.len()
        || !actual.iter().zip(writes).all(|(a, b)| same(a, b))
    {
        return Err(Error::Denied);
    }
    Ok(())
}

pub(super) fn apply(
    project: &mut Project,
    cache: &ModelCache,
    operations: &[Operation],
    preview: bool,
) -> Result<Value, Error> {
    let reg = modules::registry();
    let before = project.create_view(&reg).map_err(|_| Error::Failed)?;
    let (result, groups) = batch::plan(project, &reg, cache, operations, preview)?;
    if groups.len() != operations.len() || groups.is_empty() {
        return Err(Error::Denied);
    }
    let mut writes = Vec::new();
    for (index, (op, group)) in operations.iter().zip(groups).enumerate() {
        check_group(&before, op, &group).map_err(|e| e.at(index))?;
        if writes.len() + group.len() > MAX_WRITES {
            return Err(Error::TooLarge.at(index));
        }
        writes.extend(group);
    }
    apply_exact(project, &reg, &before, &writes)?;
    let after = project.create_view(&reg).map_err(|_| Error::Failed)?;
    // Prove the inverse actually replays before promising a reversible edit.
    let mut trial = project.fork_replica(project::UserId::new());
    reverse(
        &mut trial,
        &reg,
        &before,
        &after,
        &writes,
        &restore::Later::default(),
    )?;
    Ok(result)
}

fn targets(changes: &[Change]) -> Result<BTreeSet<DataId>, Error> {
    changes
        .iter()
        .map(|c| match c {
            Change::Transaction { id, .. } => Ok(*id),
            _ => Err(Error::Denied),
        })
        .collect()
}

fn reverse(
    project: &mut Project,
    reg: &ModuleRegistry,
    before: &ProjectView,
    after: &ProjectView,
    edits: &[Change],
    later: &restore::Later,
) -> Result<(), Error> {
    let current = project.create_view(reg).map_err(|_| Error::Failed)?;
    let ids = targets(edits)?;
    let mut undo = Vec::new();
    for id in &ids {
        let doc = before.owner_of(*id).ok_or(Error::Denied)?;
        for v in [before, after, &current] {
            if v.owner_of(*id) != Some(doc)
                || v.open_document(doc).is_none_or(|d| d.primary() != *id)
            {
                return Err(Error::Stale);
            }
        }
        if !restore::equal(*id, after, &current, later) {
            return Err(Error::Stale);
        }
        restore::append(*id, before, after, &mut undo, edits, later)?;
    }
    if undo.is_empty() {
        return Err(Error::Stale);
    }
    apply_exact(project, reg, &current, &undo)?;
    let restored = project.create_view(reg).map_err(|_| Error::Failed)?;
    if !ids
        .iter()
        .all(|id| restore::equal(*id, before, &restored, later))
    {
        return Err(Error::Stale);
    }
    Ok(())
}

pub(super) fn compensate(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    entry: &LogEntry,
) -> Result<Vec<LogEntry>, Error> {
    let LogPayload::Changes(edits) = entry.payload() else {
        return Err(Error::Denied);
    };
    let ids = targets(edits)?;
    let branch = project.current_branch();
    let key = entry.key();
    let heads = entry.seen().ok_or(Error::Stale)?;
    let seen = project.applied_changes_at(reg, branch, heads);
    let applied = project.applied_changes(reg, branch);
    if !applied.contains(&key) {
        return Err(Error::Denied);
    }
    let view = |heads: &[_]| {
        project
            .view_at_history(reg, branch, heads, project.user())
            .map_err(|_| Error::Failed)
    };
    let before = view(heads)?;
    let after = view(&[key])?;
    let mut preserve = restore::Later::default();
    // Check later and concurrent writes by causality, including a change
    // brought in by a merge and a field written back to the same value.
    for e in project
        .log()
        .iter()
        .filter(|e| e.key() != key && applied.contains(&e.key()) && !seen.contains(&e.key()))
    {
        if let LogPayload::Changes(later) = e.payload() {
            for change in later {
                match change {
                    Change::Transaction { id, .. } if ids.contains(id) => {
                        preserve.include(change, edits, &before, &after)?;
                    }
                    Change::Resolve { id: Some(id), .. }
                    | Change::MoveData { id, .. }
                    | Change::DeleteData(id)
                        if ids.contains(id) =>
                    {
                        return Err(Error::Stale)
                    }
                    _ => {}
                }
            }
        }
    }
    preserve.protect_redo(project, reg, key, &ids, &before, &after)?;
    let current = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
    let mut trial = project.fork_replica(project::UserId::new());
    let start = trial.log_len();
    reverse(&mut trial, reg, &before, &after, edits, &preserve)?;
    let restored = Arc::new(trial.create_view(reg).map_err(|_| Error::Failed)?);
    batch::dependents(cache, &current, &restored)?;
    Ok(trial.log()[start..].to_vec())
}
