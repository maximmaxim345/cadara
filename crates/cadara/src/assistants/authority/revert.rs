//! One compensating session. History identity survives a save, unlike a grant or an undo stack.
use super::super::design::{batch, extrusion};
use super::{changes, Error, Models, Target};
use design_tools::BranchLibrary;
use desktop_mcp::policy::{Operation, StepTarget};
use model_cache::{Halt, ModelCache, PartStep};
use modeling_module::{
    operation::{extrude::ExtrudeChange, ModelingChange},
    persistent_data::{ModelingTransaction, Step},
    ModelingModule,
};
use project::{
    BranchId, Change, DataId, EntryKind, LogEntry, LogKey, LogPayload, ModuleRegistry, Project,
    ProjectSource, ProjectView, UserId,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::{
    mpsc::{channel, Receiver, TryRecvError},
    Arc,
};
use uuid::Uuid;

// A new assistant session for each batch. The request names a past change
// even after reopening. This marker grants no access and never selects a branch.
const BATCH: [u8; 4] = *b"MCB1";
// Distinguish the richer inverse even for a plan that only sets an extent.
const TYPED: [u8; 4] = *b"MCT1";
pub fn typed_author(project: Uuid, branch: BranchId, request: Uuid) -> UserId {
    let mut bytes = author(project, branch, request).uuid().into_bytes();
    bytes[..4].copy_from_slice(&TYPED);
    UserId::from_uuid(Uuid::from_bytes(bytes))
}
pub fn author(project: Uuid, branch: BranchId, request: Uuid) -> UserId {
    let namespace = Uuid::new_v5(&project, branch.uuid().as_bytes());
    let mut bytes = Uuid::new_v5(&namespace, request.as_bytes()).into_bytes();
    bytes[..4].copy_from_slice(&BATCH);
    UserId::from_uuid(Uuid::from_bytes(bytes))
}

pub fn is_batch(user: UserId) -> bool {
    user.uuid().get_version_num() == 5
        && [BATCH, TYPED]
            .iter()
            .any(|tag| user.uuid().as_bytes().starts_with(tag))
}

/// Whether Revert of the batch at `key` changes anything. A batch that writes only the material
/// library may leave nothing to take back, as what it added stays.
pub fn takes_back(project: &Project, reg: &ModuleRegistry, branch: BranchId, key: LogKey) -> bool {
    let entry = project.log().iter().find(|entry| entry.key() == key);
    let Some((entry, LogPayload::Changes(changes))) = entry.map(|entry| (entry, entry.payload()))
    else {
        return false;
    };
    let library = BranchLibrary::of(project);
    changes.iter().any(|change| library.write(change).is_none())
        || around(project, reg, branch, entry).is_ok_and(|(before, after)| {
            library
                .undo(&before, &after)
                .is_some_and(|undo| !undo.is_empty())
        })
}

/// The project right before and right after `entry`, without what happened beside it.
pub(super) fn around(
    project: &Project,
    reg: &ModuleRegistry,
    branch: BranchId,
    entry: &LogEntry,
) -> Result<(ProjectView, ProjectView), Error> {
    let view = |heads: &[_]| {
        project
            .view_at_history(reg, branch, heads, project.user())
            .map_err(|_| Error::Failed)
    };
    Ok((
        view(entry.seen().ok_or(Error::Stale)?)?,
        view(&[entry.key()])?,
    ))
}

pub fn committed(project: &Project, request: Uuid) -> bool {
    committed_on(project, project.current_branch(), request)
}

pub(super) fn committed_on(project: &Project, on: BranchId, request: Uuid) -> bool {
    let authors = [
        author(project.uuid(), on, request),
        typed_author(project.uuid(), on, request),
    ];
    project.log().iter().any(|entry| {
        matches!(entry.payload(),LogPayload::NewSession{user:by,branch,..}
            if authors.contains(by) && *branch==on)
            && batch_entry(project, entry).is_some()
    })
}

fn batch_entry<'a>(project: &'a Project, start: &LogEntry) -> Option<&'a LogEntry> {
    let mut entries = project
        .log()
        .iter()
        .filter(|e| e.key().session == start.key().session && e.key() != start.key());
    let edit = entries.next()?;
    if entries.next().is_some() || edit.scope().is_some() {
        return None;
    }
    let LogPayload::Changes(changes) = edit.payload() else {
        return None;
    };
    let LogPayload::NewSession { user, branch, .. } = start.payload() else {
        return None;
    };
    if user.uuid().as_bytes().starts_with(&TYPED) {
        return (super::typed::allowed(BranchLibrary::of(project), changes)
            && super::typed::allowed_steps(project, *branch, edit, changes))
        .then_some(edit);
    }
    if changes.is_empty() || changes.len() > desktop_mcp::policy::MAX_OPERATIONS {
        return None;
    }
    for change in changes {
        let (
            _,
            ModelingTransaction::Edit {
                change:
                    ModelingChange::Extrude(ExtrudeChange::SetExtent(
                        modeling_module::operation::extrude::ExtrudeExtent::Blind { depth },
                    )),
                ..
            },
        ) = change.transaction::<ModelingModule>()?
        else {
            return None;
        };
        if !matches!(change, Change::Transaction { .. })
            || !desktop_mcp::policy::valid_distance_mm(depth.abs())
        {
            return None;
        }
    }
    Some(edit)
}

fn step(view: &ProjectView, data: DataId, id: Uuid) -> Result<&Step, Error> {
    view.open_data_by_id::<ModelingModule>(data)
        .and_then(|part| part.persistent.steps().iter().find(|step| step.id == id))
        .ok_or(Error::Stale)
}

fn inverse(project: &Project, reg: &ModuleRegistry, key: LogKey) -> Result<Vec<Operation>, Error> {
    let branch = project.current_branch();
    let entry = project
        .log()
        .iter()
        .find(|e| e.key() == key)
        .ok_or(Error::Stale)?;
    let LogPayload::Changes(edits) = entry.payload() else {
        return Err(Error::Denied);
    };
    let start = project
        .log()
        .iter()
        .find(|e| e.key().session == key.session)
        .ok_or(Error::Denied)?;
    if !matches!(start.payload(),LogPayload::NewSession{user,branch:on,..} if is_batch(*user) && *on==branch)
        || batch_entry(project, start).map(LogEntry::key) != Some(key)
        || !project.applied_changes(reg, branch).contains(&key)
    {
        return Err(Error::Denied);
    }
    let view = |heads: &[LogKey]| {
        project
            .view_at_history(reg, branch, heads, project.user())
            .map_err(|_| Error::Failed)
    };
    let heads = entry.seen().ok_or(Error::Stale)?;
    let seen = project.applied_changes_at(reg, branch, heads);
    let before = view(heads)?;
    let after = view(&[key])?;
    let current = project.create_view(reg).map_err(|_| Error::Failed)?;
    let mut targets = BTreeSet::new();
    let mut operations = Vec::new();
    for edit in edits {
        let Some((
            data,
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Extrude(ExtrudeChange::SetExtent(_)),
            },
        )) = edit.transaction::<ModelingModule>()
        else {
            return Err(Error::Denied);
        };
        if !matches!(edit, Change::Transaction { .. }) {
            return Err(Error::Denied);
        }
        if !targets.insert((data, *step_id)) {
            continue;
        }
        let document = before.owner_of(data).ok_or(Error::Denied)?;
        let original = step(&before, data, *step_id)?;
        let written = step(&after, data, *step_id)?;
        if original == written {
            targets.remove(&(data, *step_id));
            continue;
        }
        let mut expected = written.clone();
        let now = step(&current, data, *step_id)?;
        expected.name.clone_from(&now.name);
        if current.owner_of(data) != Some(document)
            || current
                .open_document(document)
                .is_none_or(|d| d.primary() != data)
            || &expected != now
        {
            return Err(Error::Stale);
        }
        let depth = extrusion::literal_depth(original).ok_or(Error::Stale)?;
        operations.push(Operation::ChangeExtrude {
            document: document.uuid(),
            step: StepTarget::Id(*step_id),
            distance_mm: depth.abs(),
            output: None,
        });
    }
    // A later edit can restore the same number. Do not silently overwrite
    // such a deliberate choice or offer a second compensation.
    check_later(project, reg, key, &seen, &targets)?;
    if operations.is_empty() {
        return Err(Error::Stale);
    }
    Ok(operations)
}

pub fn proposal(
    mut project: Project,
    key: LogKey,
    cache: &ModelCache,
) -> Result<Vec<LogEntry>, Error> {
    let reg = modules::registry();
    let typed = project.log().iter().find(|entry| {
        let LogPayload::NewSession { user, branch, .. } = entry.payload() else {
            return false;
        };
        entry.key().session == key.session
            && is_batch(*user)
            && user.uuid().as_bytes().starts_with(&TYPED)
            && *branch == project.current_branch()
    });
    if let Some(start) = typed {
        let entry = batch_entry(&project, start)
            .filter(|e| e.key() == key)
            .ok_or(Error::Denied)?;
        return super::typed::compensate(&project, &reg, cache, entry);
    }
    let operations = inverse(&project, &reg, key)?;
    let start = project.log_len();
    batch::apply(&mut project, &reg, cache, &operations, false)?;
    Ok(project.log()[start..].to_vec())
}

/// The user can leave History while the private rebuild runs. Accept it only
/// if the live project is still the exact one used to prepare the inverse.
pub struct Revert {
    pub target: Target,
    heads: Vec<LogKey>,
    halts: HashMap<PartStep, Halt>,
    files: BTreeSet<project::AttachmentId>,
    receiver: Receiver<Result<Vec<LogEntry>, Error>>,
    _models: Models,
}

impl Revert {
    pub fn start(
        target: Target,
        host: &Project,
        source: &Arc<ModelCache>,
        mut cache: Arc<ModelCache>,
        key: LogKey,
    ) -> Result<Self, Error> {
        let halts = source.halt_snapshot();
        let project = host.fork_replica(UserId::new());
        let shown = project.create_view(&modules::registry()).ok();
        let begun = shown.map(|shown| source.begun_of(&shown, project.current_branch()));
        let models = Models::new(source, begun.as_ref());
        let own = Arc::get_mut(&mut cache).ok_or(Error::Failed)?;
        own.inherit_halts(&halts);
        own.build_on(&models.shelf);
        let files = host.missing_attachments();
        let (send, receiver) = channel();
        workspace_kit::background::spawn_kernel_work(move || {
            let _ = send.send(proposal(project, key, &cache));
        });
        Ok(Self {
            target,
            heads: host.heads(),
            halts,
            files,
            receiver,
            _models: models,
        })
    }

    pub fn poll(&self) -> Option<Result<Vec<LogEntry>, Error>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => Some(Err(Error::Failed)),
            Err(TryRecvError::Empty) => None,
        }
    }

    pub fn finish(
        &self,
        host: &mut Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
        entries: &[LogEntry],
        live: impl FnOnce() -> bool,
    ) -> Result<(), Error> {
        if !self.target.matches(host, cache)
            || host.current_branch() != self.target.branch
            || host.heads() != self.heads
            || cache.halt_snapshot() != self.halts
            || host.missing_attachments() != self.files
        {
            return Err(Error::Stale);
        }
        changes::receive(host, entries, reg, live)
    }
}

fn check_later(
    project: &Project,
    reg: &ModuleRegistry,
    key: LogKey,
    seen: &BTreeSet<LogKey>,
    targets: &BTreeSet<(DataId, Uuid)>,
) -> Result<(), Error> {
    let branch = project.current_branch();
    let applied = project.applied_changes(reg, branch);
    let check = |change: &Change| {
        if let Some((
            data,
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Extrude(ExtrudeChange::SetExtent(_)),
            },
        )) = change.transaction::<ModelingModule>()
        {
            if targets.contains(&(data, *step_id)) {
                return Err(Error::Stale);
            }
        }
        Ok(())
    };
    for e in project
        .log()
        .iter()
        .filter(|e| e.key() != key && !seen.contains(&e.key()) && applied.contains(&e.key()))
    {
        if let LogPayload::Changes(later) = e.payload() {
            later.iter().try_for_each(check)?;
        }
    }
    check_history(project, reg, key, false, |_, _, group| {
        group.iter().copied().try_for_each(check)
    })
}

// A direct inverse can also hide an edit that is currently undone. History
// identifies the exact edit reached by each Undo. A new edit or merge
// clears Redo only in its own session and scope.
pub(super) fn check_history(
    project: &Project,
    reg: &ModuleRegistry,
    batch: LogKey,
    include_active: bool,
    mut check: impl FnMut(bool, &project::EntryDescription, &[&Change]) -> Result<(), Error>,
) -> Result<(), Error> {
    if !include_active
        && !project
            .log()
            .iter()
            .any(|e| e.key() > batch && matches!(e.payload(), LogPayload::Undo))
    {
        return Ok(());
    }
    let history = project.history(reg).map_err(|_| Error::Failed)?;
    // A merge has just one Undo and one Redo on this branch. Its source
    // edits may predate the batch, and no intermediate state is exposed.
    let mut visit = |position, redo| {
        let group = history
            .changes(position)
            .iter()
            .chain(
                history
                    .brought(position)
                    .iter()
                    .flat_map(|&i| history.changes(i)),
            )
            .collect::<Vec<_>>();
        check(redo, &history.entries()[position], &group)
    };
    let mut cleared = BTreeSet::new();
    let mut pending = BTreeSet::new();
    for entry in history.entries().iter().rev().take_while(|e| e.key > batch) {
        if entry.branch != Some(project.current_branch()) {
            continue;
        }
        let stack = (entry.key.session, entry.scope);
        match entry.kind {
            EntryKind::Edit { .. } | EntryKind::Merge { .. } => {
                cleared.insert(stack);
            }
            EntryKind::Undo { target: Some(i) } if !cleared.contains(&stack) => {
                let edit = &history.entries()[i];
                if edit.key <= batch {
                    continue;
                }
                match edit.kind {
                    EntryKind::Edit { undone: true, .. } => {
                        pending.insert(i);
                    }
                    EntryKind::Merge {
                        into, undone: true, ..
                    } if into == project.current_branch() => {
                        pending.insert(i);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if !include_active {
        return pending.into_iter().try_for_each(|i| visit(i, true));
    }
    // Redo reinstates its edit at the original position. A later edit
    // on a different stack can hide its target without clearing Redo.
    for (i, entry) in history.entries().iter().enumerate() {
        if entry.key <= batch || entry.branch != Some(project.current_branch()) {
            continue;
        }
        match entry.kind {
            EntryKind::Edit { undone: false, .. } => visit(i, false)?,
            EntryKind::Merge {
                into,
                undone: false,
                ..
            } if into == project.current_branch() => visit(i, false)?,
            _ if pending.contains(&i) => visit(i, true)?,
            _ => {}
        }
    }
    Ok(())
}
