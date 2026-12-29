//! One compensating session. History identity survives a save, unlike a grant or an undo stack.
use super::super::design::{batch, extrusion};
use super::{changes, Error, Target};
use desktop_mcp::policy::{Operation, StepTarget};
use model_cache::{Halt, ModelCache, PartStep};
use modeling_module::{
    operation::{extrude::ExtrudeChange, ModelingChange},
    persistent_data::{ModelingTransaction, Step},
    ModelingModule,
};
use project::{
    BranchId, Change, DataId, LogEntry, LogKey, LogPayload, ModuleRegistry, Project, ProjectSource,
    ProjectView, UserId,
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
pub fn author(project: Uuid, branch: BranchId, request: Uuid) -> UserId {
    let namespace = Uuid::new_v5(&project, branch.uuid().as_bytes());
    let mut bytes = Uuid::new_v5(&namespace, request.as_bytes()).into_bytes();
    bytes[..4].copy_from_slice(&BATCH);
    UserId::from_uuid(Uuid::from_bytes(bytes))
}

pub fn is_batch(user: UserId) -> bool {
    user.uuid().get_version_num() == 5 && user.uuid().as_bytes().starts_with(&BATCH)
}

pub fn committed(project: &Project, request: Uuid) -> bool {
    let user = author(project.uuid(), project.current_branch(), request);
    project.log().iter().any(|entry| {
        matches!(entry.payload(),LogPayload::NewSession{user:by,branch,..}
            if *by==user && *branch==project.current_branch())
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
}

impl Revert {
    pub fn start(
        target: Target,
        host: &Project,
        source: &ModelCache,
        mut cache: Arc<ModelCache>,
        key: LogKey,
    ) -> Result<Self, Error> {
        let halts = source.halt_snapshot();
        Arc::get_mut(&mut cache)
            .ok_or(Error::Failed)?
            .inherit_halts(&halts);
        let files = host.missing_attachments();
        let project = host.fork_replica(UserId::new());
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
    for e in project
        .log()
        .iter()
        .filter(|e| e.key() != key && !seen.contains(&e.key()) && applied.contains(&e.key()))
    {
        if let LogPayload::Changes(later) = e.payload() {
            for c in later {
                if let Some((
                    data,
                    ModelingTransaction::Edit {
                        step_id,
                        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(_)),
                    },
                )) = c.transaction::<ModelingModule>()
                {
                    if targets.contains(&(data, *step_id)) {
                        return Err(Error::Stale);
                    }
                }
            }
        }
    }
    Ok(())
}
