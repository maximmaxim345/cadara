//! Typed plans are internal worker output. Only the exact ordered transactions
//! for the approved documents may cross into the proposal. No client-supplied
//! transaction, history choice, attachment or user state is accepted. New data
//! is only a part a command makes in an Assembly.
#[path = "typed/aliases.rs"]
mod aliases;
#[path = "typed/permissions.rs"]
mod permissions;
#[path = "typed/reads.rs"]
mod reads;
#[path = "typed/restore.rs"]
mod restore;
pub(super) use permissions::{allowed, allowed_steps};
use permissions::{check_group, Before};

use super::super::design::batch;
use super::{changes, Error, GeometryKey, Tool, Uuid};
use assembly_module::{assembly::AssemblyTransaction as Assembly, AssemblyModule};
use design_tools::{assembly_edit::Picked, commands::Exposure, dependencies, BranchLibrary};
use desktop_mcp::policy::{Limit, Operation};
use drawing_module::DrawingModule;
use materials::MaterialsModule;
use model_cache::ModelCache;
use modeling_module::{
    expression::{Parameter, ParameterOverrides},
    persistent_data::ModelingTransaction as Part,
    ModelingModule,
};
use project::{
    ApplyError, Change, ChangeBuilder, DataId, DocumentId, LogEntry, LogPayload, ModuleRegistry,
    Project, ProjectSource, ProjectView, UserId, WriteRefusal,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;

// Limit both the authored changes and the work needed to compensate them.
// A single operation may produce several field edits and solver corrections.
const MAX_WRITES: usize = 4096;

// An instance ID is local to its Assembly. After removal, another Part
// could be placed under that same ID.
#[derive(Clone, Copy)]
struct PlacedSource {
    assembly: DataId,
    instance: Uuid,
    source: DataId,
}

impl PlacedSource {
    fn overrides(self, view: &ProjectView) -> Option<&ParameterOverrides> {
        view.open_data_by_id::<AssemblyModule>(self.assembly)?
            .persistent
            .instance(self.instance)
            .filter(|item| item.source == self.source)
            .map(|item| &item.overrides)
    }
}

pub(super) fn operations(tool: &Tool) -> Option<(&[Operation], bool)> {
    match tool {
        Tool::Batch {
            operations,
            preview,
            ..
        } if !matches!(operations.first(), Some(Operation::ChangeExtrude { .. })) => {
            Some((operations, *preview))
        }
        _ => None,
    }
}

fn same(a: &Change, b: &Change) -> bool {
    if let (
        Change::CreateData { id, module, owner },
        Change::CreateData {
            id: other,
            module: of,
            owner: with,
        },
    ) = (a, b)
    {
        return (id, module, owner) == (other, of, with);
    }
    if let (Change::DeleteData(id), Change::DeleteData(other)) = (a, b) {
        return id == other;
    }
    if let (
        Change::EnsureData {
            id,
            module,
            owner,
            purpose,
        },
        Change::EnsureData {
            id: other,
            module: of,
            owner: with,
            purpose: serving,
        },
    ) = (a, b)
    {
        return (id, module, owner, purpose) == (other, of, with, serving);
    }
    matches!(
        (a, b),
        (Change::Transaction { .. }, Change::Transaction { .. })
    ) && (a
        .transaction::<ModelingModule>()
        .is_some_and(|t| Some(t) == b.transaction::<ModelingModule>())
        || a.transaction::<AssemblyModule>()
            .is_some_and(|t| Some(t) == b.transaction::<AssemblyModule>())
        || a.transaction::<DrawingModule>()
            .is_some_and(|t| Some(t) == b.transaction::<DrawingModule>())
        || a.transaction::<MaterialsModule>()
            .is_some_and(|t| Some(t) == b.transaction::<MaterialsModule>()))
}

/// How many changes one edit may write.
fn check_writes(count: usize) -> Result<(), Error> {
    if count > MAX_WRITES {
        let what = untranslated("Changes one edit writes");
        return Err(Limit::new(what, MAX_WRITES as u64, count as u64).into());
    }
    Ok(())
}

fn apply_exact(
    project: &mut Project,
    reg: &ModuleRegistry,
    view: &ProjectView,
    writes: &[Change],
) -> Result<(), Error> {
    if writes.is_empty() {
        return Err(Error::TooLarge);
    }
    check_writes(writes.len())?;
    let start = project.log_len();
    let mut cb = ChangeBuilder::from(view);
    for write in writes {
        cb.push(write.clone());
    }
    project
        .apply_changes(cb, reg)
        .map_err(|error| match error {
            // The material library, for whom only looks or edits as a guest.
            ApplyError::Refused(WriteRefusal::SharedByBranches) => Error::ReadOnly,
            _ => Error::Failed,
        })?;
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

/// A replica of `project` for `user`, which may do what `project` may. A fork may write
/// everything, and a plan leaves out what its writer may not do.
fn replica_for(project: &Project, user: UserId) -> Project {
    let mut replica = project.fork_going_on(user);
    replica.set_access(project.access());
    if project.writes_material_library() {
        replica.allow_material_library();
    }
    replica
}

pub(super) fn apply(
    project: &mut Project,
    cache: &ModelCache,
    operations: &[Operation],
    preview: bool,
    planner: UserId,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<Value, Error> {
    // Schema and discovery leave these out. A caller can still name one.
    for (index, op) in operations.iter().enumerate() {
        if let Exposure::Reserved(reason) = batch::exposure(op) {
            return Err(Error::Design(reason.into()).at(index));
        }
    }
    let reg = modules::registry();
    let before = Arc::new(project.create_view(&reg).map_err(|_| Error::Failed)?);
    let picked = Picked {
        view: &before,
        keys,
    };
    // Capture the domain writes before they enter the combined plan. A solver
    // may move other placements, but only those exact corrections may travel.
    let mut writes = Vec::new();
    let mut ends = Vec::new();
    // New items are named after the planner, so a write names those of its
    // preview alike and takes the models built for that.
    let replica = replica_for(project, planner);
    let mut aliases = aliases::Aliases::default();
    // The groups that passed, for the plans the check makes itself.
    let mut checked = project.fork_going_on(project.user());
    let (result, groups) = batch::plan_checked(
        &replica,
        &reg,
        cache,
        operations,
        preview,
        keys,
        |view, op, output, group| {
            let index = ends.len();
            let requested = operations.get(index).ok_or(Error::Denied)?;
            // It asked for what the design already is and makes nothing. One that makes something
            // has an output, and a plan of it without writes is refused below.
            if group.is_empty() && output.is_nil() {
                ends.push(writes.len());
                return Ok(());
            }
            let seed = batch::seed(&replica, index)?;
            let before = Before {
                project: &checked,
                view,
                cache,
                picked,
            };
            check_group(&before, op, seed, group)?;
            aliases.check(requested, op, seed, output)?;
            check_writes(writes.len() + group.len())?;
            let now = checked.create_view(&reg).map_err(|_| Error::Failed)?;
            let mut cb = ChangeBuilder::from(&now);
            for write in group {
                cb.push(write.clone());
            }
            checked.apply_changes(cb, &reg).map_err(|_| Error::Failed)?;
            writes.extend_from_slice(group);
            ends.push(writes.len());
            Ok(())
        },
    )?;
    if ends.len() != operations.len() || groups.len() != operations.len() || groups.is_empty() {
        return Err(Error::Denied);
    }
    let mut start = 0;
    for (index, (end, group)) in ends.into_iter().zip(groups).enumerate() {
        let expected = &writes[start..end];
        if expected.len() != group.len() || !expected.iter().zip(&group).all(|(a, b)| same(a, b)) {
            return Err(Error::Denied.at(index));
        }
        start = end;
    }
    permissions::check_replacements(&before, BranchLibrary::of(project), &writes)?;
    apply_exact(project, &reg, &before, &writes)?;
    let after = project.create_view(&reg).map_err(|_| Error::Failed)?;
    permissions::check_final(&after, cache, &writes, &BTreeSet::new())?;
    // Prove the inverse actually replays before promising a reversible edit. This one starts over,
    // so it would also notice a kept replay that differs from the log.
    let mut trial = project.fork_replica(UserId::new());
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

/// The parts `changes` make in their Assemblies, which are gone again without them.
fn created(changes: &[Change]) -> BTreeSet<DataId> {
    let made = changes.iter().filter_map(|change| match change {
        Change::CreateData { id, .. } => Some(*id),
        _ => None,
    });
    made.collect()
}

/// The data of documents `changes` write, without the parts they make.
fn targets(library: BranchLibrary, changes: &[Change]) -> Result<BTreeSet<DataId>, Error> {
    let created = created(changes);
    let mut targets = BTreeSet::new();
    for change in changes {
        match change {
            _ if library.write(change).is_some() => {}
            Change::CreateData { .. } => {}
            Change::Transaction { id, .. } => {
                if !created.contains(id) {
                    targets.insert(*id);
                }
            }
            _ => return Err(Error::Denied),
        }
    }
    Ok(targets)
}

/// Checks that the part `id` a batch made is still where it was put and as it was left, so taking
/// it away loses nothing of the designer.
fn untouched(
    id: DataId,
    after: &ProjectView,
    current: &ProjectView,
    later: &restore::Later,
) -> Result<(), Error> {
    let doc = after.owner_of(id).ok_or(Error::Denied)?;
    let host = after.open_document(doc).ok_or(Error::Denied)?.primary();
    let kept = current.owner_of(id) == Some(doc) && permissions::is_inline(current, host, id);
    if !kept || !restore::equal(id, after, current, later) {
        return Err(Error::Stale);
    }
    Ok(())
}

/// Whether the part `id` hides a parameter of its Assembly in `restored` that it hides neither
/// `current`ly nor `before` the batch.
fn hides_again(
    id: DataId,
    before: &ProjectView,
    current: &ProjectView,
    restored: &ProjectView,
) -> bool {
    let parts = [before, current, restored].map(|view| {
        let part = view.open_data_by_id::<ModelingModule>(id)?;
        Some((part.persistent, model_cache::outer_parameters(view, id)))
    });
    let [Some((was, around)), Some((now, _)), Some((next, outer))] = parts else {
        return false;
    };
    let has = |rows: &[Parameter], name: &str| rows.iter().any(|p| p.name == name);
    outer.iter().any(|p| {
        has(next.parameters(), &p.name)
            && !has(now.parameters(), &p.name)
            && !(has(was.parameters(), &p.name) && has(&around, &p.name))
    })
}

fn reverse(
    project: &mut Project,
    reg: &ModuleRegistry,
    before: &ProjectView,
    after: &ProjectView,
    edits: &[Change],
    later: &restore::Later,
) -> Result<Vec<Change>, Error> {
    let current = project.create_view(reg).map_err(|_| Error::Failed)?;
    let library = BranchLibrary::of(project);
    let ids = targets(library, edits)?;
    // The caller checked that nothing wrote the same since.
    let undo = library.undo(before, after).ok_or(Error::Stale)?;
    let write = |change| Change::new_transaction::<MaterialsModule>(library.id(), change);
    let mut undo: Vec<Change> = undo.into_iter().map(write).collect();
    for id in &ids {
        let views = [before, after, &current];
        // A part whose document was deleted on another branch has none. Only a deleted material
        // comes off its bodies.
        let loose = permissions::only_materials(*id, edits)
            && views.iter().all(|v| v.owner_of(*id).is_none());
        for v in views.into_iter().filter(|_| !loose) {
            let doc = before.owner_of(*id).ok_or(Error::Denied)?;
            let primary = v.open_document(doc).ok_or(Error::Stale)?.primary();
            let inline = permissions::is_inline(v, primary, *id);
            if v.owner_of(*id) != Some(doc) || (primary != *id && !inline) {
                return Err(Error::Stale);
            }
        }
        if !restore::equal(*id, after, &current, later) {
            return Err(Error::Stale);
        }
        restore::append(*id, before, after, &mut undo, edits, later)?;
    }
    // The Assembly lets go of a part before the part goes.
    let created = created(edits);
    for id in &created {
        untouched(*id, after, &current, later)?;
        undo.push(Change::DeleteData(*id));
    }
    // An added material stays, as a body may have it by now.
    if undo.is_empty() {
        return Ok(undo);
    }
    apply_exact(project, reg, &current, &undo)?;
    let restored = project.create_view(reg).map_err(|_| Error::Failed)?;
    if !ids
        .iter()
        .all(|id| restore::equal(*id, before, &restored, later))
    {
        return Err(Error::Stale);
    }
    // Nothing may be left that places or shows what is gone.
    if created.iter().any(|id| restored.module_of(*id).is_some())
        || !restored.readers(created.into_iter().collect()).is_empty()
    {
        return Err(Error::Stale);
    }
    // A name this gives back to a part may be one of the Assembly around it by now.
    if ids
        .iter()
        .any(|id| hides_again(*id, before, &current, &restored))
    {
        return Err(Error::Stale);
    }
    // A formula of the designer may have come to read a parameter this one takes away, or a name
    // it gives back may be one of theirs by now.
    if !reads::kept(before, &current, &restored) {
        return Err(Error::Stale);
    }
    Ok(undo)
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
    let library = BranchLibrary::of(project);
    let ids = targets(library, edits)?;
    let branch = project.current_branch();
    let key = entry.key();
    let heads = entry.seen().ok_or(Error::Stale)?;
    let seen = project.applied_changes_at(reg, branch, heads);
    let applied = project.applied_changes(reg, branch);
    if !applied.contains(&key) {
        return Err(Error::Denied);
    }
    let (before, after) = super::revert::around(project, reg, branch, entry)?;
    let mut preserve = restore::Later::for_batch(project, &before, edits);
    preserve.keep_library(library, library.undo(&before, &after).ok_or(Error::Stale)?);
    // Check later and concurrent writes by causality, including a change
    // brought in by a merge and a field written back to the same value.
    for e in project
        .log()
        .iter()
        .filter(|e| e.key() != key && applied.contains(&e.key()) && !seen.contains(&e.key()))
    {
        if let LogPayload::Changes(later) = e.payload() {
            for change in later {
                preserve.protect_links(change)?;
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
    let current = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
    preserve.protect_history(project, reg, key, &ids, (&before, &after), &current)?;
    let mut trial = project.fork_going_on(UserId::new());
    let start = trial.log_len();
    let undo = reverse(&mut trial, reg, &before, &after, edits, &preserve)?;
    if undo.is_empty() {
        return Err(Error::Stale);
    }
    let restored = Arc::new(trial.create_view(reg).map_err(|_| Error::Failed)?);
    permissions::check_restored_budget(&before, &current, &restored, &preserve.pending_overrides)?;
    permissions::check_final(&restored, cache, &undo, &preserve.pending_removals)?;
    if let Err(error) = batch::dependents(cache, &current, &restored) {
        // What failed before the batch, such as the placement of a part without a body, may fail
        // again.
        let start = Arc::new(before);
        dependencies::reverted(cache, &start, &current, &restored).map_err(|_| error)?;
    }
    Ok(trial.log()[start..].to_vec())
}
