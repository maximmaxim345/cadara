//! Evidence lives with one grant. Never trust a client to name a subshape,
//! to supply a file hash, or to choose the branch used for a build.
use super::super::design::extrusion;
use super::revert;
use super::{Error, Grant, Tool};
use desktop_mcp::policy::{Operation, Selection, SelectionKind, StepTarget, PAGE_SIZE};
use modeling_module::{operation::ModelingOperation, ModelingModule};
use project::{AttachmentId, DocumentId, LogKey, ModuleRegistry, Project, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

// Applied edits alone miss an edit followed by Undo between checks.
// Both are new rows in History, even when the effective model is identical.
pub(super) fn history_changed(host: &Project, since: usize, branch: project::BranchId) -> bool {
    let sessions = host
        .log()
        .iter()
        .filter_map(|entry| match entry.payload() {
            project::LogPayload::NewSession { branch: on, .. } if *on == branch => {
                Some(entry.key().session)
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    host.log()[since..]
        .iter()
        .any(|e| e.changes_the_design() && sessions.contains(&e.key().session))
}

pub(super) fn files(
    host: &Project,
    view: &ProjectView,
    applied: &BTreeSet<LogKey>,
) -> BTreeSet<AttachmentId> {
    let mut ids = BTreeSet::new();
    for doc in view.documents() {
        for data in doc.data() {
            if let Some(part) = doc.open_data_by_id::<ModelingModule>(*data) {
                for step in part.persistent.steps() {
                    match &step.operation {
                        ModelingOperation::Import(file) => {
                            ids.insert(file.attachment);
                            ids.extend(file.names);
                        }
                        ModelingOperation::ReferenceImage(image) => {
                            ids.insert(image.image);
                        }
                        ModelingOperation::Sketch(sketch) => ids.extend(sketch.font_files()),
                        _ => {}
                    }
                }
            }
            if let Some(a) = doc.open_data_by_id::<assembly_module::AssemblyModule>(*data) {
                ids.extend(a.persistent.files().iter().map(|f| f.attachment));
            }
        }
    }
    host.log()
        .iter()
        .filter(|e| applied.contains(&e.key()))
        .flat_map(project::LogEntry::attachments)
        .filter(|id| ids.contains(id))
        .collect()
}

pub(super) fn available(host: &Project, ids: &BTreeSet<AttachmentId>) -> BTreeSet<AttachmentId> {
    ids.iter()
        .copied()
        .filter(|id| !host.is_unlogged(*id) && host.attachment(*id).is_some())
        .collect()
}

#[derive(Clone, Debug)]
pub(super) enum Evidence {
    Step { document: Uuid, step: Uuid },
}

impl Evidence {
    fn pick(&self, snapshot: Uuid) -> Selection {
        match self {
            Self::Step { document, step } => Selection {
                snapshot,
                document: *document,
                kind: SelectionKind::Step,
                // Repeating a page cannot consume another slot. A derived
                // id is never sufficient without the issued tuple below.
                id: Uuid::new_v5(
                    &Uuid::new_v5(&snapshot, document.as_bytes()),
                    step.as_bytes(),
                ),
                path: Vec::new(),
            },
        }
    }
}

struct Output {
    kind: SelectionKind,
    document: Uuid,
    id: Uuid,
}

#[derive(Default)]
struct Aliases(BTreeMap<String, Vec<Output>>);

impl Aliases {
    // Operations with multiple outputs must resolve to one of the
    // requested kind in the expected owner, never the first by position.
    fn resolve(&self, name: &str, document: Uuid, kind: SelectionKind) -> Option<Uuid> {
        let mut matches = self
            .0
            .get(name)?
            .iter()
            .filter(|o| o.kind == kind && o.document == document);
        let id = matches.next()?.id;
        matches.next().is_none().then_some(id)
    }
}

#[derive(Default)]
pub(super) struct Scope {
    snapshot: Option<Uuid>,
    continuations: BTreeSet<(Uuid, Option<Uuid>, usize)>,
    picks: HashMap<Uuid, (Selection, Evidence)>,
}

impl Scope {
    pub fn bind(&self, operations: &mut [Operation]) -> Result<(), Error> {
        let mut aliases = Aliases::default();
        let mut changed = BTreeSet::new();
        for (index, op) in operations.iter_mut().enumerate() {
            let Operation::ChangeExtrude {
                document,
                step,
                output,
                ..
            } = op;
            let id = match step {
                StepTarget::Id(id) => *id,
                StepTarget::Pick(pick) => {
                    let (
                        _,
                        Evidence::Step {
                            document: root,
                            step,
                        },
                    ) = self
                        .picks
                        .get(&pick.id)
                        .filter(|(stored, _)| {
                            stored == pick && self.snapshot == Some(pick.snapshot)
                        })
                        .ok_or_else(|| Error::Stale.at(index))?;
                    if changed.contains(&(*root, *step)) {
                        return Err(Error::Stale.at(index));
                    }
                    if root != document {
                        return Err(Error::Denied.at(index));
                    }
                    *step
                }
                StepTarget::Named { alias } => aliases
                    .resolve(alias, *document, SelectionKind::Step)
                    .ok_or_else(|| Error::Invalid.at(index))?,
            };
            *step = StepTarget::Id(id);
            changed.insert((*document, id));
            if let Some(name) = output {
                if aliases.0.contains_key(name) {
                    return Err(Error::Invalid.at(index));
                }
                aliases.0.insert(
                    name.clone(),
                    vec![Output {
                        kind: SelectionKind::Step,
                        document: *document,
                        id,
                    }],
                );
            }
        }
        Ok(())
    }

    pub fn snapshot(
        &mut self,
        requested: Option<Uuid>,
        document: Uuid,
        lookup: Option<Uuid>,
        offset: usize,
    ) -> Result<Uuid, Error> {
        if offset > 0 && !self.continuations.contains(&(document, lookup, offset)) {
            return Err(Error::Stale);
        }
        if requested.is_some() && self.snapshot != requested {
            return Err(Error::Stale);
        }
        Ok(*self.snapshot.get_or_insert_with(Uuid::new_v4))
    }

    pub fn publish(
        &mut self,
        picks: Vec<(Selection, Evidence)>,
        tool: &Tool,
        more: bool,
    ) -> Result<(), Error> {
        let Tool::Snapshot {
            document,
            lookup,
            offset,
            ..
        } = tool
        else {
            return Err(Error::Invalid);
        };
        if self.picks.len()
            + picks
                .iter()
                .filter(|(p, _)| !self.picks.contains_key(&p.id))
                .count()
            > 4096
        {
            return Err(Error::TooLarge);
        }
        if more {
            if self.continuations.len() >= 4096 {
                return Err(Error::TooLarge);
            }
            self.continuations
                .insert((*document, *lookup, offset + PAGE_SIZE));
        }
        self.picks
            .extend(picks.into_iter().map(|pair| (pair.0.id, pair)));
        Ok(())
    }
}

pub(super) fn page(
    project: &Project,
    reg: &ModuleRegistry,
    tool: &Tool,
    token: Uuid,
    picks: &mut Vec<(Selection, Evidence)>,
) -> Result<Value, Error> {
    let Tool::Snapshot {
        document,
        offset,
        lookup,
        ..
    } = tool
    else {
        return Err(Error::Invalid);
    };
    let view = project.create_view(reg).map_err(|_| Error::Failed)?;
    let doc = view
        .open_document(DocumentId::from_uuid(*document))
        .ok_or(Error::Denied)?;
    let mut items = Vec::new();
    let mut next = None;
    if let Some(part) = doc.open_data_by_id::<ModelingModule>(doc.primary()) {
        for (step, depth) in part
            .persistent
            .steps()
            .iter()
            .filter_map(|s| Some((s, extrusion::literal_depth(s)?)))
            .skip(*offset)
            .take(PAGE_SIZE + 1)
        {
            if items.len() == PAGE_SIZE {
                next = Some(offset + PAGE_SIZE);
                break;
            }
            let key = Evidence::Step {
                document: *document,
                step: step.id,
            };
            let pick = key.pick(token);
            items.push(json!({"step":step.id,"selection":pick,"distance_mm":depth.abs()}));
            picks.push((pick, key));
        }
    }
    Ok(
        json!({"items":items,"next_offset":next,"committed":lookup.map(|id|revert::committed(project,id))}),
    )
}

impl Grant {
    pub(super) fn invalidate(&mut self) {
        self.read = None;
        self.reserved.clear();
        self.version = self.version.wrapping_add(1);
        self.scope = Scope::default();
        self.job = None;
        if let Some(Receipt { call, value, .. }) = &mut self.last {
            if matches!(call.tool(), Tool::Batch { .. } | Tool::FinalizeBatch { .. }) {
                value["result"] = json!({"committed":true});
                if let Some(fields) = value.as_object_mut() {
                    fields.remove("branch_name");
                }
            }
        }
    }
}

pub(super) struct Receipt {
    pub call: super::Call,
    pub value: Value,
    pub key: LogKey,
    pub files: BTreeSet<AttachmentId>,
}

impl Receipt {
    pub fn retry(
        &self,
        call: &super::Call,
        grant: &Grant,
        host: &Project,
        reg: &ModuleRegistry,
    ) -> Result<Value, Error> {
        if call != &self.call {
            return Err(Error::Reused);
        }
        let id = match call.tool() {
            Tool::Batch { .. } | Tool::FinalizeBatch { .. } => return Ok(self.value.clone()),
            Tool::ChangeExtrude { document, .. }
            | Tool::ChangeParameter { document, .. }
            | Tool::StartThread { document, .. }
            | Tool::Reply { document, .. } => *document,
            Tool::CreateBox { .. } => {
                serde_json::from_value(self.value["result"]["document"].clone())
                    .map_err(|_| Error::Denied)?
            }
            _ => return Err(Error::Denied),
        };
        let view = host
            .create_view_at(reg, grant.target.branch, u64::MAX)
            .map_err(|_| Error::Denied)?;
        if !self.files.is_subset(&grant.available)
            || !grant.applied.contains(&self.key)
            || view.open_document(DocumentId::from_uuid(id)).is_none()
        {
            return Err(Error::Denied);
        }
        Ok(self.value.clone())
    }
}
