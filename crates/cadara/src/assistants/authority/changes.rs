//! Check the small delta of a typed tool. No client can submit a log or
//! choose an author, branch, transaction, attachment or merge target.

use super::super::design::extrusion;
use annotations::{AnnotationsChange, AnnotationsModule};
use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use desktop_mcp::policy::{DocumentKind, Error, Tool};
use drawing_module::DrawingModule;
use modeling_module::{
    expression::LengthUnit,
    operation::{
        extrude::{ExtrudeChange, ExtrudeExtent},
        ModelingChange, ModelingOperation,
    },
    persistent_data::ModelingTransaction,
    ModelingModule,
};
use project::{
    BranchId, Change, DocumentId, LogEntry, LogPayload, ModuleId, ModuleRegistry, Project,
    ProjectSource, ProjectView, UserId,
};
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) fn validate(
    entries: &[LogEntry],
    (author, branch): (UserId, BranchId),
    tool: &Tool,
    length: LengthUnit,
    result: &Value,
    before: &ProjectView,
    proposal: &Project,
) -> Result<(), Error> {
    if !proposal.is_same_source_as(before)
        || proposal.current_branch() != branch
        || proposal.user() != author
    {
        return Err(Error::Denied);
    }
    let changes = session_changes(entries, author, branch)?;
    let allowed = match tool {
        Tool::Batch { operations, .. } => {
            let expected = super::super::design::batch::expected(before, operations)?;
            matches!(entries,[_,edit] if edit.scope().is_none())
                && expected.len() == changes.len()
                && changes.iter().zip(&expected).all(|(c, (data, tx))| {
                    matches!(c, Change::Transaction { .. })
                        && c.transaction::<ModelingModule>() == Some((*data, tx))
                })
        }
        Tool::ChangeExtrude {
            document,
            step,
            distance_mm,
        } => distance_edit(
            &changes,
            entries,
            *document,
            *step,
            *distance_mm,
            before,
            proposal,
        )?,
        Tool::ChangeParameter {
            document,
            parameter,
            value,
            unit,
        } => {
            let (id, expected) = super::super::design::edit::parameter_edits(
                before, *document, *parameter, *value, unit,
            )?;
            matches!(entries, [_, edit] if edit.scope()==Some(id))
                && expected.len() == changes.len()
                && changes.iter().zip(&expected).all(|(c, tx)| {
                    matches!(c, Change::Transaction { .. })
                        && c.transaction::<ModelingModule>() == Some((id, tx))
                })
        }
        Tool::StartThread {
            document,
            text,
            placement,
        } => {
            let document = DocumentId::from_uuid(*document);
            let doc = before.open_document(document).ok_or(Error::Denied)?;
            thread_edit(
                &changes,
                before,
                document,
                doc.primary(),
                *placement,
                author,
                text,
            )?
        }
        Tool::Reply {
            document,
            thread,
            text,
        } => {
            let [change @ Change::Transaction { .. }] = changes.as_slice() else {
                return Err(Error::Denied);
            };
            let document = DocumentId::from_uuid(*document);
            let open = annotations::annotations(before, document)
                .and_then(|a| a.thread(*thread))
                .is_some_and(|t| t.is_shown() && !t.is_resolved());
            open && change
                .transaction::<AnnotationsModule>()
                .is_some_and(|(id, answer)| {
                    Some(id) == annotations::annotations_id(before, document)
                        && answers(answer, author, *thread, text)
                })
        }
        Tool::CreateDocument { name, .. } | Tool::CreateBox { name, .. } => {
            matches!(entries,[_,edit] if edit.scope().is_none())
                && new_document(&changes, name, before, tool, length, result)
        }
        _ => false,
    };
    allowed.then_some(()).ok_or(Error::Denied)
}

/// Whether `change` adds exactly the comment `text` of `author` to `thread`.
pub(super) fn answers(
    change: &AnnotationsChange,
    author: UserId,
    thread: Uuid,
    text: &str,
) -> bool {
    matches!(change, AnnotationsChange::Answer { thread: to, comment }
        if *to == thread && comment.by == author && comment.text == text)
}

pub(super) fn session_changes(
    entries: &[LogEntry],
    author: UserId,
    branch: BranchId,
) -> Result<Vec<&Change>, Error> {
    let Some((start, edits)) = entries.split_first() else {
        return Err(Error::Failed);
    };
    if !matches!(start.payload(), LogPayload::NewSession { user, branch: on, .. } if *user == author && *on == branch)
    {
        return Err(Error::Denied);
    }
    let mut changes = Vec::new();
    for edit in edits {
        let LogPayload::Changes(batch) = edit.payload() else {
            return Err(Error::Denied);
        };
        if edit.key().session != start.key().session
            || batch.is_empty()
            || edit.scope() == Some(project::FORKS_SCOPE)
        {
            return Err(Error::Denied);
        }
        changes.extend(batch);
    }
    Ok(changes)
}

// Changing a blind extent never runs the sketch solver. Only one scoped
// transaction is needed, and no follow-up edits are authorized.
fn distance_edit(
    changes: &[&Change],
    entries: &[LogEntry],
    document: Uuid,
    step: Uuid,
    distance_mm: f64,
    before: &ProjectView,
    proposal: &Project,
) -> Result<bool, Error> {
    let [change @ Change::Transaction { id, .. }] = changes else {
        return Err(Error::Denied);
    };
    let document = DocumentId::from_uuid(document);
    let data = before
        .open_document(document)
        .ok_or(Error::Denied)?
        .primary();
    if data != *id || !matches!(entries, [_, edit] if edit.scope() == Some(data)) {
        return Err(Error::Denied);
    }
    let part = before
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Denied)?
        .persistent;
    let original = part
        .steps()
        .iter()
        .find(|s| s.id == step)
        .ok_or(Error::Denied)?;
    let depth = extrusion::new_depth(original, distance_mm).ok_or(Error::Denied)?;
    let extent = ExtrudeExtent::Blind { depth };
    let expected = ModelingTransaction::Edit {
        step_id: step,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent.clone())),
    };
    if change.transaction::<ModelingModule>() != Some((data, &expected)) {
        return Err(Error::Denied);
    }
    // Also check the replayed step. An ignored edit or a change that
    // silently alters the profile or mode must not be reported as applied.
    let mut wanted = original.clone();
    let ModelingOperation::Extrude(extrude) = &mut wanted.operation else {
        return Err(Error::Denied);
    };
    extrude.extent = extent;
    let after = proposal
        .create_view(&modules::registry())
        .map_err(|_| Error::Failed)?;
    Ok(after
        .open_document(document)
        .is_some_and(|doc| doc.primary() == data)
        && after
            .open_data_by_id::<ModelingModule>(data)
            .and_then(|part| part.persistent.steps().iter().find(|s| s.id == step))
            == Some(&wanted))
}

fn new_document(
    changes: &[&Change],
    name: &str,
    before: &ProjectView,
    tool: &Tool,
    length: LengthUnit,
    result: &Value,
) -> bool {
    let [Change::CreateDocument { id, path, primary }, Change::CreateData {
        id: data,
        module,
        owner: Some(owner),
    }, rest @ ..] = changes
    else {
        return false;
    };
    if id != owner
        || primary != data
        || path.as_str().strip_prefix('/') != Some(name)
        || before.path_taken(path)
        || before.open_document(*id).is_some()
        || before.module_of(*data).is_some()
        || !rest.iter().all(|c| matches!(c, Change::Transaction { .. }))
    {
        return false;
    }
    let steps = match tool {
        Tool::CreateDocument { kind, .. } if *result == json!({"document":id}) => match kind {
            DocumentKind::Drawing => {
                return *module == ModuleId::from_module::<DrawingModule>() && rest.is_empty()
            }
            DocumentKind::Assembly => {
                let expected = AssemblyTransaction::start_in(length);
                return *module == ModuleId::from_module::<AssemblyModule>()
                    && rest
                        .iter()
                        .map(|c| c.transaction::<AssemblyModule>())
                        .eq(expected.iter().map(|tx| Some((*data, tx))));
            }
            DocumentKind::Part => Vec::new(),
        },
        Tool::CreateBox {
            width_mm,
            depth_mm,
            height_mm,
            ..
        } => super::super::design::edit::box_steps(id.uuid(), [*width_mm, *depth_mm, *height_mm]),
        _ => return false,
    };
    let start = ModelingTransaction::start_in(length);
    let expected = start.iter().chain(&steps);
    *module == ModuleId::from_module::<ModelingModule>()
        && rest
            .iter()
            .map(|c| c.transaction::<ModelingModule>())
            .eq(expected.map(|tx| Some((*data, tx))))
}

/// Check the entire delivery on a disposable replica before touching the
/// host. Unlike `merge_remote`, `receive` keeps the host's undo sessions. Never
/// expose a peer's deferred arrivals in the middle of a local commit.
pub(super) fn receive(
    host: &mut Project,
    entries: &[LogEntry],
    reg: &ModuleRegistry,
    live: impl FnOnce() -> bool,
) -> Result<(), Error> {
    receive_checked(host, entries, reg, live, |_| Ok(()))
}

pub(super) fn receive_checked<T>(
    host: &mut Project,
    entries: &[LogEntry],
    reg: &ModuleRegistry,
    live: impl FnOnce() -> bool,
    check: impl FnOnce(&Project) -> Result<T, Error>,
) -> Result<T, Error> {
    if host.waiting().next().is_some() {
        return Err(Error::Busy);
    }
    let mut trial = host.fork_going_on(host.user());
    if trial.receive(entries, reg).exposed != entries.len() {
        return Err(Error::Failed);
    }
    let checked = check(&trial)?;
    let deferred = host.defers_arrivals();
    if !live() {
        return Err(Error::Denied);
    }
    host.defer_arrivals(false);
    let received = host.receive(entries, reg);
    host.defer_arrivals(deferred);
    debug_assert_eq!(received.exposed, entries.len());
    Ok(checked)
}

fn thread_edit(
    changes: &[&Change],
    before: &ProjectView,
    document: DocumentId,
    primary: project::DataId,
    placement: Option<Uuid>,
    author: UserId,
    text: &str,
) -> Result<bool, Error> {
    let annotation = match changes {
        [Change::EnsureData {
            id,
            module,
            owner: Some(owner),
            purpose,
        }, change]
            if *module == project::fixed::ANNOTATIONS_MODULE
                && *owner == document
                && purpose == project::fixed::ANNOTATIONS =>
        {
            (*id, *change)
        }
        [change] => (
            annotations::annotations_id(before, document).ok_or(Error::Denied)?,
            *change,
        ),
        _ => return Err(Error::Denied),
    };
    let target = placement.map_or(annotations::Target::Whole, annotations::Target::Placement);
    Ok(matches!(annotation.1, Change::Transaction { .. })
        && matches!(annotation.1.transaction::<AnnotationsModule>(), Some((data, AnnotationsChange::AddThread { pin, comment, .. }))
                    if data == annotation.0 && pin.data == primary && pin.on == target && comment.by == author && comment.text == text))
}
