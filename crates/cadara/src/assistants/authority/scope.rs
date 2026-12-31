//! Evidence lives with one grant. Never trust a client to name a subshape,
//! to supply a file hash, or to choose the branch used for a build.
#[path = "scope/drawing.rs"]
mod drawing;
#[path = "scope/geometry.rs"]
mod geometry;
use super::super::design::{extrusion, inspection::GeometryKey};
use super::revert;
use super::{Error, Grant, Tool};
use desktop_mcp::policy::{
    render::{Images, Render},
    Operation, Selection, SelectionKind, StepTarget, PAGE_SIZE,
};
pub(super) use drawing::drawing_page;
pub(super) use geometry::Geometry;
use modeling_module::{operation::ModelingOperation, ModelingModule};
use project::{AttachmentId, DocumentId, LogKey, ModuleRegistry, Project, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use texts::untranslated;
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

pub(super) fn branch_files(
    host: &Project,
    reg: &ModuleRegistry,
    branch: project::BranchId,
) -> Result<(BTreeSet<LogKey>, BTreeSet<AttachmentId>), Error> {
    let applied = host.applied_changes(reg, branch);
    let view = host
        .create_view_at(reg, branch, u64::MAX)
        .map_err(|_| Error::Failed)?;
    let files = files(host, &view, &applied);
    Ok((applied, files))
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

/// The reference images `request` would draw whose eye the person closed, on `branch` or on the one
/// the window shows. The copy an assistant works on has an identity of its own, so it knows neither.
/// Each branch replays the log, so one is read only while it can say something new.
fn hidden_images(
    host: &Project,
    reg: &ModuleRegistry,
    branch: project::BranchId,
    request: &Render,
) -> Result<BTreeSet<Uuid>, Error> {
    let mut hidden = BTreeSet::new();
    if request.images == Images::None {
        return Ok(hidden);
    }
    let mut branches = vec![branch, host.current_branch()];
    branches.dedup();
    for branch in branches {
        let view = host
            .create_view_at(reg, branch, u64::MAX)
            .map_err(|_| Error::Failed)?;
        let part = design_tools::edited(&view, request.document, request.inline_part)
            .and_then(|data| view.open_data_by_id::<ModelingModule>(data));
        let steps = part.iter().flat_map(|part| part.persistent.steps());
        let images = steps.filter(|s| matches!(s.operation, ModelingOperation::ReferenceImage(_)));
        let (closed, open): (Vec<_>, Vec<_>) = images.map(|step| step.id).partition(|step| {
            let shown = part
                .as_ref()
                .and_then(|part| part.persistent_user.step_visibility.get(step));
            shown == Some(&false)
        });
        hidden.extend(closed);
        if open.is_empty() {
            break;
        }
    }
    Ok(hidden)
}

/// Tells a render which reference images the person hides.
pub(super) fn hide_images(
    host: &Project,
    reg: &ModuleRegistry,
    branch: project::BranchId,
    tool: &mut Tool,
) -> Result<(), Error> {
    if let Tool::Render(request) = tool {
        request.hidden_images = hidden_images(host, reg, branch, request)?;
    }
    Ok(())
}

/// Refuses the picture of `tool` when the person hid an image while it was made.
pub(super) fn still_shown(
    host: &Project,
    reg: &ModuleRegistry,
    branch: project::BranchId,
    tool: &Tool,
) -> Result<(), Error> {
    let Tool::Render(request) = tool else {
        return Ok(());
    };
    let hidden = hidden_images(host, reg, branch, request)?;
    if hidden.is_subset(&request.hidden_images) {
        return Ok(());
    }
    Err(Error::Outdated(
        untranslated("The person hid a reference image meanwhile. Render again.").into(),
    ))
}

pub(super) fn available(host: &Project, ids: &BTreeSet<AttachmentId>) -> BTreeSet<AttachmentId> {
    ids.iter()
        .copied()
        .filter(|id| !host.is_unlogged(*id) && host.attachment(*id).is_some())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Evidence {
    Geometry(Box<GeometryKey>),
    Drawing { sheet: Uuid, view: Uuid },
    Step { document: Uuid, step: Uuid },
}

fn mixed() -> Error {
    Error::input(untranslated(
        "change_extrude goes in a batch of its own, without other operations.",
    ))
}

fn name_taken() -> Error {
    Error::input(design_tools::commands::NAME_TAKEN)
}

fn step_pick(snapshot: Uuid, document: Uuid, step: Uuid) -> Selection {
    Selection {
        snapshot,
        document,
        kind: SelectionKind::Step,
        // A derived ID still needs the exact tuple issued below.
        id: Uuid::new_v5(
            &Uuid::new_v5(&snapshot, document.as_bytes()),
            step.as_bytes(),
        ),
        path: Vec::new(),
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

/// The most picks of one snapshot.
const MAX_PICKS: usize = 4096;

#[derive(Default)]
pub(super) struct Scope {
    snapshot: Option<Uuid>,
    picks: HashMap<Uuid, (Selection, Evidence)>,
    // The bytes the evidence of geometry picks takes.
    retained: usize,
    drawings: drawing::Pages,
    /// Whether an answer found no room for its picks. The caller was told that the next page
    /// without a snapshot ends all of them.
    full: bool,
}

impl Scope {
    fn evidence(&self, pick: &Selection) -> Result<&Evidence, Error> {
        self.picks
            .get(&pick.id)
            .filter(|(stored, _)| stored == pick && self.snapshot == Some(pick.snapshot))
            .map(|(_, evidence)| evidence)
            .ok_or(Error::Stale)
    }

    #[allow(clippy::too_many_lines)]
    pub fn bind(&self, operations: &mut [Operation]) -> Result<BTreeMap<Uuid, GeometryKey>, Error> {
        let mut keys = BTreeMap::new();
        let legacy = matches!(operations.first(), Some(Operation::ChangeExtrude { .. }));
        let mut names = BTreeSet::new();
        let mut aliases = Aliases::default();
        let mut changed = BTreeSet::new();
        for (index, op) in operations.iter_mut().enumerate() {
            if matches!(op, Operation::ChangeExtrude { .. }) != legacy {
                return Err(mixed().at(index));
            }
            let Operation::ChangeExtrude {
                document,
                step,
                output,
                ..
            } = op
            else {
                let output = match op {
                    Operation::DrawingEdit {
                        document,
                        edit,
                        output,
                    } => {
                        for pick in edit.selections() {
                            if pick.document != *document
                                || !matches!(
                                    self.evidence(pick).map_err(|e| e.at(index))?,
                                    Evidence::Drawing { .. }
                                )
                            {
                                return Err(Error::Stale.at(index));
                            }
                        }
                        output
                    }
                    Operation::PartEdit {
                        document,
                        edit,
                        output,
                        ..
                    } => {
                        self.bind_geometry(*document, edit.selections(), &mut keys)
                            .map_err(|e| e.at(index))?;
                        output
                    }
                    Operation::AssemblyEdit {
                        document,
                        edit,
                        output,
                    } => {
                        self.bind_geometry(*document, edit.selections(), &mut keys)
                            .map_err(|e| e.at(index))?;
                        output
                    }
                    Operation::SketchEdit {
                        document,
                        edit,
                        output,
                        ..
                    } => {
                        self.bind_geometry(*document, edit.selections(), &mut keys)
                            .map_err(|e| e.at(index))?;
                        output
                    }
                    Operation::ChangeExtrude { .. } => unreachable!(),
                };
                if output.as_ref().is_some_and(|s| !names.insert(s.clone())) {
                    return Err(name_taken().at(index));
                }
                continue;
            };
            let id = match step {
                StepTarget::Id(id) => *id,
                StepTarget::Pick(pick) => {
                    let Evidence::Step {
                        document: root,
                        step,
                    } = self.evidence(pick).map_err(|e| e.at(index))?
                    else {
                        return Err(Error::Denied.at(index));
                    };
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
                    .ok_or_else(|| Error::input(design_tools::commands::NAME_UNKNOWN).at(index))?,
            };
            *step = StepTarget::Id(id);
            changed.insert((*document, id));
            if let Some(name) = output {
                if aliases.0.contains_key(name) {
                    return Err(name_taken().at(index));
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
        Ok(keys)
    }

    // Check every use, even when another operation already requested this ID.
    // Scope::evidence compares the entire issued selection and live snapshot.
    fn bind_geometry<'a>(
        &self,
        document: Uuid,
        selections: impl IntoIterator<Item = &'a Selection>,
        keys: &mut BTreeMap<Uuid, GeometryKey>,
    ) -> Result<(), Error> {
        for pick in selections {
            if pick.document != document {
                return Err(Error::Stale);
            }
            let Evidence::Geometry(key) = self.evidence(pick)? else {
                return Err(Error::Denied);
            };
            keys.entry(pick.id).or_insert_with(|| key.as_ref().clone());
        }
        Ok(())
    }

    /// The snapshot a page belongs to. Every page of the current one may be
    /// read in any order, since the first page of any query is open as well.
    pub fn token(&mut self, requested: Option<Uuid>) -> Result<Uuid, Error> {
        if requested.is_none() && self.full {
            *self = Self::default();
        }
        if requested.is_some() && self.snapshot != requested {
            return Err(Error::Outdated(untranslated("This snapshot is not the current one. It ends when the design changes, also with your own write. Call again without snapshot and offset and use the new selections.").to_owned()));
        }
        Ok(*self.snapshot.get_or_insert_with(Uuid::new_v4))
    }

    /// The page a paged read goes on with, or a new one.
    pub fn page(&mut self, tool: &Tool) -> Result<(Option<Uuid>, Option<Geometry>), Error> {
        Ok(match tool {
            Tool::Snapshot { snapshot, .. } | Tool::DrawingItems { snapshot, .. } => {
                (Some(self.token(*snapshot)?), None)
            }
            Tool::Geometry { snapshot, .. } => {
                let (token, query) = self.geometry(*snapshot, tool)?;
                (Some(token), Some(query))
            }
            _ => (None, None),
        })
    }

    /// Refuses more picks until the caller lets go of those it has.
    fn no_room(&mut self) -> Error {
        self.full = true;
        Error::Outdated(untranslated("The selections of this snapshot take all the room there is for one branch. Call again without snapshot and offset to begin a new snapshot. That ends the selections read so far, also those of a staged batch, so use them first. Pages of the new snapshot can be read in any order, and a filter reads fewer rows.").to_owned())
    }

    pub fn publish(
        &mut self,
        mut picks: Vec<(Selection, Evidence)>,
        tool: &Tool,
        result: &mut Value,
    ) -> Result<(), Error> {
        // Another call began a new snapshot meanwhile.
        if picks.iter().any(|(p, _)| Some(p.snapshot) != self.snapshot) {
            return Err(Error::Stale);
        }
        let retained = match tool {
            Tool::Geometry { .. } => self.publish_geometry(tool, result, &mut picks)?,
            _ => self.retained,
        };
        if self.picks.len()
            + picks
                .iter()
                .filter(|(p, _)| !self.picks.contains_key(&p.id))
                .count()
            > MAX_PICKS
        {
            return Err(self.no_room());
        }
        match tool {
            Tool::Snapshot { .. } | Tool::Geometry { .. } => {}
            Tool::DrawingItems {
                document, offset, ..
            } => self.publish_drawing(*document, *offset, result, &picks)?,
            _ => return Err(Error::Invalid),
        }
        self.retained = retained;
        for pair in picks {
            self.picks.entry(pair.0.id).or_insert(pair);
        }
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
            let pick = step_pick(token, *document, step.id);
            items.push(json!({"step":step.id,"selection":pick,"distance_mm":depth.abs()}));
            picks.push((pick, key));
        }
    }
    Ok(
        json!({"items":items,"next_offset":next,"committed":lookup.map(|id|revert::committed(project,id))}),
    )
}

/// A kept answer must not offer a revision that later changes used up.
pub(super) fn forget_revision(answer: &mut Value) {
    if let Some(fields) = answer.as_object_mut() {
        fields.remove("revision");
    }
}

impl Grant {
    pub(super) fn invalidate(&mut self) {
        self.read = None;
        self.export = None;
        self.reserved.clear();
        self.version = self.version.wrapping_add(1);
        self.scope = Scope::default();
        self.job = None;
        self.finished = None;
        if let Some(Receipt { call, value, .. }) = &mut self.last {
            forget_revision(value);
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
            Tool::CreateDocument { .. } | Tool::CreateBox { .. } => {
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
