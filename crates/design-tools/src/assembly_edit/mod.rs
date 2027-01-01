//! An assembly dialog runs on a private replica. Only the persistent changes
//! it accepts are returned to the batch. Neither drafts nor visibility travel.
mod diagnostics;
mod explosions;
mod flexible;
mod joints;
mod overrides;
mod parameters;
mod patterns;
mod picks;
mod report;

use super::inspection::GeometryKey;
use super::wire::assembly_edit::{first_placement, Edit, Target, MAX_INLINE_PARTS};
use crate::input;
use crate::PlanError as Error;
use assembly_module::{
    assembly::{Assembly, AssemblyTransaction as Tx, Instance},
    build::{BuiltAssembly, JointError, SourceError},
    freedom::Freedom,
    joint::Snap,
    new_part_writes,
    references::insertable,
    session::{AssemblyDraft, AssemblySession, DraftItem, SessionChange},
    tool::{motion_link::LinkTeeth, numbers::moved_instance, ItemId, ItemTool, Writes},
    AssemblyModule,
};
pub use diagnostics::{is_new_part, Failures};
pub use explosions::{duplicated_explosion, suggested_explosion, validate_explosion};
use model_cache::ModelCache;
use modeling_module::{persistent_data::ModelingTransaction, placement::Placement, ModelingModule};
use module::{
    tool::{Batches, Write},
    DataSection,
};
pub use overrides::override_unit_conflict;
pub use parameters::{check_inline_budget, hosted, inline_part, number_of};
use patterns::pattern_edit;
use project::{
    Change, ChangeBuilder, DataId, DataView, DocumentId, ModuleId, ModuleRegistry, Project,
    ProjectView,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use texts::untranslated;
use uuid::Uuid;

/// The selections an edit names, with the state of the project they were picked in. A batch runs
/// its edits one after the other, so that is the one it starts from.
#[derive(Clone, Copy)]
pub struct Picked<'a> {
    pub view: &'a Arc<ProjectView>,
    pub keys: &'a BTreeMap<Uuid, GeometryKey>,
}

pub struct Plan {
    pub data: DataId,
    pub writes: Vec<Tx>,
    /// What goes with them into the parts modeled in the assembly, each in its own data.
    pub parts: Vec<(DataId, ModelingTransaction)>,
    pub id: Uuid,
    pub changed_ids: BTreeSet<Uuid>,
    pub result: Value,
    /// Set for a joint that stands where it did and not where the edit asked. Then there are no
    /// writes, and `result` says where it stands.
    pub held: Option<Held>,
}

/// A number of a joint that a limit or another joint keeps from what was asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub requested: f64,
    pub reached: f64,
}

/// The data of the new part that `writes` list in the assembly of `document`. It has to be made
/// right before them.
#[must_use]
pub fn creation(document: Uuid, writes: &[Tx]) -> Option<Change> {
    writes.iter().find_map(|tx| match tx {
        Tx::AddInlinePart(part) => Some(Change::CreateData {
            id: part.data,
            module: ModuleId::from_module::<ModelingModule>(),
            owner: Some(DocumentId::from_uuid(document)),
        }),
        _ => None,
    })
}

fn problem(message: &'static str) -> Error {
    Error::Design(message.to_owned())
}

fn target(t: &Target) -> Result<Uuid, Error> {
    t.id().ok_or(Error::Invalid)
}

fn primary(view: &ProjectView, document: Uuid) -> Result<DataId, Error> {
    view.open_document(DocumentId::from_uuid(document))
        .map(|d| d.primary())
        .ok_or(Error::Stale)
}

/// Whether `id` is a part modeled in `assembly`.
fn models(assembly: &Assembly, id: Uuid) -> bool {
    let mut parts = assembly.parts().iter();
    parts.any(|part| part.data.uuid() == id)
}

/// Why `id`, which no placement of `assembly` has, is none.
fn no_placement(assembly: &Assembly, id: Uuid) -> Error {
    if !models(assembly, id) {
        return Error::Stale;
    }
    problem(untranslated(
        "This names the part itself, not its placement. Use the instance from the result in a later batch, or name a place_inline with as.",
    ))
}

/// Build the committed assembly, ignoring the session of each placement.
///
/// # Errors
/// Returns an error if the requested assembly has no built result.
pub fn build(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<Arc<BuiltAssembly>, Error> {
    cache
        .committed(view, data)
        .map_err(|_| Error::Failed)?
        .output::<BuiltAssembly>()
        .ok_or(Error::Failed)
}

/// A flexible placement can have different failures from its source document.
///
/// # Errors
/// Returns the first unavailable assembly or failure reported by the visitor.
pub fn each_subassembly(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    built: &BuiltAssembly,
    mut visit: impl FnMut(Uuid, &BuiltAssembly) -> Result<(), Error>,
) -> Result<(), Error> {
    for part in built.model.occurrences.iter().filter(|o| o.copy.is_none()) {
        if view.open_data_by_id::<AssemblyModule>(part.data).is_none() {
            continue;
        }
        let inner = match built.inside(part.id) {
            Some(placed) => Arc::clone(placed),
            None => build(cache, view, part.data)?,
        };
        visit(part.id, &inner)?;
    }
    Ok(())
}

/// Prepare an edit and verify its persisted pose, using the caller's fresh ID
/// for a new instance, joint, link, exploded view or step.
///
/// # Errors
/// Rejects stale or ambiguous targets, blocked edits and new model failures.
pub fn plan(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    new_id: Uuid,
) -> Result<Plan, Error> {
    let prepared = prepare(project, reg, cache, document, edit, new_id, None)?;
    prepared.checked(reg, cache, document, edit)
}

/// Plan an assembly edit with the geometry keys the desktop bound to its selections.
///
/// # Errors
/// As for [`plan`]. A selected snap must still match exactly on its placement, which other edits
/// may have moved since it was picked.
pub fn plan_selected(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    new_id: Uuid,
    picked: Picked<'_>,
) -> Result<Plan, Error> {
    let prepared = prepare(project, reg, cache, document, edit, new_id, Some(picked))?;
    prepared.checked(reg, cache, document, edit)
}

/// The writes of one edit to the assembly itself and to the parts modeled in it.
pub type Split = (Vec<Tx>, Vec<(DataId, ModelingTransaction)>);

/// What [`plan_selected`] writes for the same input, with the data of the assembly, without
/// looking at the model it makes.
///
/// # Errors
/// As for [`plan_selected`], but for failures of the edited model.
pub fn writes(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    new_id: Uuid,
    picked: Picked<'_>,
) -> Result<(DataId, Split), Error> {
    let prepared = prepare(project, reg, cache, document, edit, new_id, Some(picked))?;
    Ok((prepared.data, (prepared.writes, prepared.parts)))
}

/// An edit with everything it writes, on the replica it was made on.
struct Prepared {
    scratch: Project,
    view: Arc<ProjectView>,
    data: DataId,
    before: Arc<BuiltAssembly>,
    previous: Failures,
    id: Uuid,
    writes: Vec<Tx>,
    parts: Vec<(DataId, ModelingTransaction)>,
}

fn prepare(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    new_id: Uuid,
    picked: Option<Picked<'_>>,
) -> Result<Prepared, Error> {
    if !edit.valid() {
        return Err(Error::Invalid);
    }
    let mut scratch = project.fork_going_on(project.user());
    let view = Arc::new(scratch.create_view(reg).map_err(|_| Error::Failed)?);
    let data = primary(&view, document)?;
    let owner = view
        .open_data_by_id::<AssemblyModule>(data)
        .ok_or_else(|| input(crate::commands::NO_ASSEMBLY))?;
    let before = build(cache, &view, data)?;
    let previous = Failures::collect(cache, &view, owner.persistent, &before)?;
    let mut dialog = Dialog {
        assembly: owner.persistent,
        session: AssemblySession::default(),
        built: &before,
        failures: &previous,
        snaps: picks::resolve(&view, cache, document, &before, edit, picked)?,
        shown: (cache, &view),
        parts: Vec::new(),
    };
    if let Edit::DriveJoint {
        check_pair: Some(pair),
        ..
    } = edit
    {
        for item in pair {
            dialog.instance(item)?;
        }
    }
    let (id, mut writes) = dialog.prepare(edit, new_id, &view, data)?;
    let parts = std::mem::take(&mut dialog.parts);
    if let Some(draft) = dialog.session.draft.take() {
        writes.extend(accepted(&mut scratch, reg, cache, &owner, draft)?);
    }
    Ok(Prepared {
        scratch,
        view,
        data,
        before,
        previous,
        id,
        writes,
        parts,
    })
}

impl Prepared {
    /// Applies the writes and checks the model they make.
    fn checked(
        mut self,
        reg: &ModuleRegistry,
        cache: &ModelCache,
        document: Uuid,
        edit: &Edit,
    ) -> Result<Plan, Error> {
        let (view, data, id) = (self.view, self.data, self.id);
        let (writes, parts) = (self.writes, self.parts);
        let owner = view
            .open_data_by_id::<AssemblyModule>(data)
            .ok_or(Error::Failed)?;
        let mut cb = ChangeBuilder::from(&owner);
        if let Some(created) = creation(document, &writes) {
            cb.push(created);
        }
        // The replica still has the dialog open that made the writes.
        owner.apply_session(SessionChange::CloseDraft, &mut cb);
        for tx in &writes {
            owner.apply_persistent(tx.clone(), &mut cb);
        }
        for (part, tx) in &parts {
            view.open_data_by_id::<ModelingModule>(*part)
                .ok_or(Error::Stale)?
                .apply_persistent(tx.clone(), &mut cb);
        }
        self.scratch
            .apply_changes(cb, reg)
            .map_err(|_| Error::Failed)?;
        let updated = Arc::new(self.scratch.create_view(reg).map_err(|_| Error::Failed)?);
        let after = build(cache, &updated, data)?;
        let assembly = updated
            .open_data_by_id::<AssemblyModule>(data)
            .ok_or(Error::Failed)?
            .persistent;
        if let Edit::SetPosition { instance, .. } | Edit::ResetPosition { instance, .. } = edit {
            let id = target(instance)?;
            let old = (&*self.before, owner.persistent.instance(id));
            let new = (&*after, assembly.instance(id));
            if let Some(failure) = flexible::position_failure(&updated, old, new) {
                return Err(failure);
            }
        }
        let failures = Failures::collect(cache, &updated, assembly, &after)?;
        failures.check(&self.previous)?;
        // A new part starts without a body.
        let made = matches!(edit, Edit::CreateInline { .. }).then(|| first_placement(id));
        validate(&self.before, &after, made)?;
        let mut changed_ids = report::changes(owner.persistent, assembly, &self.before, &after);
        // Where a changed part of the assembly itself is placed.
        let placed = assembly.instances().iter();
        let placed = placed.filter(|i| parts.iter().any(|(part, _)| *part == i.source));
        changed_ids.extend(placed.map(|i| i.id));
        let mut next = owner.persistent.clone();
        let idle = changed_ids.is_empty()
            && parts.is_empty()
            && writes.iter().all(|tx| {
                next.apply(tx.clone());
                next == *owner.persistent
            });
        let held = idle.then(|| report::held(&updated, (assembly, &*after), edit, id));
        let held = held.flatten();
        if changed_ids.is_empty() && held.is_none() && !matches!(edit, Edit::DriveJoint { .. }) {
            // One a joint took back is refused.
            return Err(if idle {
                Error::Unchanged(untranslated(
                    "Nothing changed, the assembly already is as asked.",
                ))
            } else {
                problem(untranslated(
                    "The requested edit would leave the assembly unchanged.",
                ))
            });
        }
        let mut result = report::result(
            document,
            id,
            assembly,
            &after,
            &failures,
            edit,
            &changed_ids,
        )?;
        let state = (assembly, &*after);
        if let Some((key, inputs)) = report::inputs(&updated, owner.persistent, state, edit, id) {
            result[key] = inputs;
        }
        Ok(Plan {
            data,
            writes: if held.is_some() { Vec::new() } else { writes },
            parts,
            id,
            changed_ids,
            result,
            held,
        })
    }
}

/// What Accept writes for `draft`, opened in the assembly `owner` of `scratch`.
fn accepted(
    scratch: &mut Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    owner: &DataView<'_, AssemblyModule>,
    draft: AssemblyDraft,
) -> Result<Vec<Tx>, Error> {
    let mut cb = ChangeBuilder::from(owner);
    owner.apply_session(SessionChange::OpenDraft(draft), &mut cb);
    scratch.apply_changes(cb, reg).map_err(|_| Error::Failed)?;
    let drafted = Arc::new(scratch.create_view(reg).map_err(|_| Error::Failed)?);
    // Only this build includes the dialog that the planner just opened.
    let preview = cache
        .shown(&drafted, owner.id)
        .and_then(|shown| shown.output::<BuiltAssembly>())
        .ok_or(Error::Failed)?;
    let data = drafted
        .open_data_by_id::<AssemblyModule>(owner.id)
        .ok_or(Error::Failed)?;
    let tool = ItemTool::of(&data);
    check_draft(tool, &preview)?;
    let mut writes = persistent(tool.accept(Some(&preview)));
    if let Some(open) = tool.draft() {
        writes.extend(data.persistent.kept_accepting(&open.draft.item, &preview));
    }
    Ok(writes)
}

fn check_draft(tool: ItemTool<'_>, preview: &BuiltAssembly) -> Result<(), Error> {
    if let Some(explosion) = tool.explosion() {
        validate_explosion(explosion, &preview.model)?;
    }
    let status = tool.status(preview);
    if let Some(error) = status.joint_errors.first() {
        return Err(joint_error(error));
    }
    if !status.found_by_position.is_empty() || status.axis_by_position {
        return Err(problem(untranslated(
            "This reference was found by position. Inspect and pick it again.",
        )));
    }
    if !status.instance_errors.is_empty() {
        return Err(problem(untranslated("The source cannot be placed. Check that it builds a body and that its placement is valid.")));
    }
    if !status.input_errors.is_empty() {
        return Err(problem(untranslated(
            "An expression failed on the edited item. Inspect its parameter values.",
        )));
    }
    if !status.link_errors.is_empty() || tool.link_blocker(Some(preview)).is_some() {
        return Err(problem(untranslated(
            "The motion link cannot hold. Check the selected motions, ratios and joint limits.",
        )));
    }
    if let Some(error) = status.pattern_errors.first() {
        return Err(Error::Design(error.to_string()));
    }
    if let Some(blocker) = tool.pattern_blocker(Some(preview)) {
        let message = blocker.message();
        return Err(problem(if message.is_empty() {
            untranslated("The pattern cannot place its copies. Inspect its items and its axis.")
        } else {
            message
        }));
    }
    if tool.joint_blocker(Some(preview)).is_some() {
        return Err(problem(untranslated(
            "The assembly cannot accept this edit. Check the source, values and constraints.",
        )));
    }
    Ok(())
}

fn joint_error(error: &JointError) -> Error {
    problem(match error {
        JointError::BothGrounded | JointError::CopyHeld { .. } => {
            untranslated("Both sides are held. Unground the moving placement first.")
        }
        JointError::MissingPart | JointError::Snap(_) => {
            untranslated("The joint is missing a placement or snap. Inspect and repick it.")
        }
        JointError::Limits(_) => {
            untranslated("The joint cannot solve within the specified limits.")
        }
        JointError::SamePart => untranslated("Choose two different placements."),
        _ => untranslated(
            "The joint conflicts with the mechanism. Inspect joint constraints and limits.",
        ),
    })
}

/// What `writes` change in the assembly itself.
fn persistent(writes: Writes) -> Vec<Tx> {
    let changes = writes.into_iter().filter_map(|write| match write {
        Write::Persistent(change) => Some(change),
        Write::Session(_) => None,
    });
    changes.collect()
}

fn new<T: PartialEq>(previous: &[T], next: &[T]) -> bool {
    next.iter().any(|e| !previous.contains(e))
}

fn validate(
    before: &BuiltAssembly,
    after: &BuiltAssembly,
    made: Option<Uuid>,
) -> Result<(), Error> {
    if new(&before.joint_warnings, &after.joint_warnings)
        || new(&before.pattern_warnings, &after.pattern_warnings)
    {
        return Err(problem(untranslated(
            "A snap or axis was found by position. Inspect and repick it.",
        )));
    }
    let empty = made.map(|id| (id, SourceError::Empty));
    let mut errors = after.instance_errors.iter();
    if errors.any(|error| Some(*error) != empty && !before.instance_errors.contains(error))
        || new(&before.failures, &after.failures)
    {
        return Err(problem(untranslated(
            "A placement failed after this edit. Inspect the source model and its inputs.",
        )));
    }
    if new(&before.override_failures, &after.override_failures)
        || new(&before.input_errors, &after.input_errors)
    {
        return Err(problem(untranslated(
            "An input failed after this edit. Check formulas and parameter overrides.",
        )));
    }
    if new(&before.link_errors, &after.link_errors) {
        return Err(problem(untranslated(
            "A position or link cannot hold. Inspect the motion ratios and joint limits.",
        )));
    }
    if new(&before.pattern_errors, &after.pattern_errors) {
        return Err(problem(untranslated(
            "A pattern failed after the edit. Inspect its source, axis and guiding joint.",
        )));
    }
    Ok(())
}

fn apply_session(session: &mut AssemblySession, writes: Writes) {
    for write in writes {
        let Write::Session(change) = write else {
            unreachable!("only Accept writes to the assembly")
        };
        session.apply(change);
    }
}

fn edit(
    session: &mut AssemblySession,
    assembly: &Assembly,
    built: &BuiltAssembly,
    changes: Vec<Tx>,
) {
    let tool = ItemTool::new(assembly, session);
    let writes = tool.edit(&mut Batches::<()>::default(), None, changes, Some(built));
    apply_session(session, writes);
}

struct Dialog<'a> {
    assembly: &'a Assembly,
    built: &'a BuiltAssembly,
    failures: &'a Failures,
    session: AssemblySession,
    snaps: Vec<Snap>,
    /// What the parts of the assembly build to, asked for by their data.
    shown: (&'a ModelCache, &'a Arc<ProjectView>),
    parts: Vec<(DataId, ModelingTransaction)>,
}

impl Dialog<'_> {
    const fn tool(&self) -> ItemTool<'_> {
        ItemTool::new(self.assembly, &self.session)
    }

    fn session(&mut self, writes: Writes) {
        apply_session(&mut self.session, writes);
    }

    fn edit(&mut self, changes: Vec<Tx>) {
        edit(&mut self.session, self.assembly, self.built, changes);
    }

    /// Plans a command on a pattern, whose draft goes on like the one of every dialog.
    fn change_pattern(
        &mut self,
        view: &ProjectView,
        edit: &Edit,
        new_id: Uuid,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        if matches!(
            edit,
            Edit::CreateLinearPattern { .. }
                | Edit::CreateCircularPattern { .. }
                | Edit::FillHoles { .. }
        ) {
            self.check_new(new_id)?;
        }
        let planned = pattern_edit(view, self.assembly, self.built, edit, new_id)?;
        let planned = planned.ok_or(Error::Invalid)?;
        self.session = planned.draft;
        let drafted = self.session.draft.is_some();
        // Accept writes a draft once its build is checked.
        let writes = if drafted { Vec::new() } else { planned.writes };
        Ok((planned.id, writes))
    }

    fn check_new(&self, id: Uuid) -> Result<(), Error> {
        if id.is_nil()
            || self.assembly.instance(id).is_some()
            || self.assembly.joint(id).is_some()
            || self.assembly.pattern(id).is_some()
            || self.assembly.motion_link(id).is_some()
            || self.assembly.explosion(id).is_some()
            || self
                .assembly
                .explosions()
                .iter()
                .any(|e| e.steps.iter().any(|s| s.id == id))
            || self.built.placement(id).is_some()
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn instance(&self, t: &Target) -> Result<&Instance, Error> {
        let id = target(t)?;
        let mut found = self.assembly.instances().iter().filter(|i| i.id == id);
        let item = found
            .next()
            .ok_or_else(|| no_placement(self.assembly, id))?;
        if found.next().is_some() {
            return Err(Error::Invalid);
        }
        Ok(item)
    }

    fn insert(
        &mut self,
        view: &ProjectView,
        data: DataId,
        new_id: Uuid,
        source_document: &Target,
        placement: Placement,
    ) -> Result<(), Error> {
        let document = target(source_document)?;
        if models(self.assembly, document) {
            return Err(problem(untranslated(
                "This names a part inside this assembly, not a document. Use place_inline with it as inline_part.",
            )));
        }
        let source = primary(view, document)?;
        self.place(view, data, new_id, source, placement)
    }

    /// The part modeled in this assembly that `id` names, one that lives in its document.
    fn inline_part(&self, view: &ProjectView, data: DataId, id: Uuid) -> Result<DataId, Error> {
        let mut parts = self.assembly.parts().iter().map(|part| part.data);
        let part = parts.find(|part| part.uuid() == id).ok_or(Error::Stale)?;
        if view.owner_of(part) != view.owner_of(data) {
            return Err(problem(untranslated(
                "This part lives in another document. Open that document to change it.",
            )));
        }
        Ok(part)
    }

    /// Adds the part `id` without a step and places it once, as New part does.
    fn new_part(
        &self,
        view: &ProjectView,
        id: Uuid,
        name: &str,
        placement: Placement,
    ) -> Result<Vec<Tx>, Error> {
        let (data, placed) = (DataId::from_uuid(id), first_placement(id));
        self.check_new(id)?;
        self.check_new(placed)?;
        if view.module_of(data).is_some() {
            return Err(Error::Invalid);
        }
        if self.assembly.parts().len() >= MAX_INLINE_PARTS {
            return Err(problem(untranslated(
                "This assembly already has 256 parts of its own, which is the limit. Create the part as a document and insert it.",
            )));
        }
        let name = name.trim().to_owned();
        Ok(new_part_writes(self.assembly, data, placed, name, placement).into())
    }

    fn place(
        &mut self,
        view: &ProjectView,
        data: DataId,
        new_id: Uuid,
        source: DataId,
        placement: Placement,
    ) -> Result<(), Error> {
        self.check_new(new_id)?;
        insertable(view, data, source).map_err(|_| {
            problem(untranslated(
                "Choose a Part or Assembly whose sources do not include this assembly.",
            ))
        })?;
        let instance = self.tool().new_instance(new_id, source, placement);
        self.session(ItemTool::open(DraftItem::Instance(instance), true, false));
        Ok(())
    }

    fn move_instance(
        &mut self,
        instance: &Target,
        translation_mm: Option<[f64; 3]>,
        rotation_deg: Option<[f64; 3]>,
    ) -> Result<Uuid, Error> {
        let item = self.instance(instance)?;
        let id = item.id;
        if self.built.freedom(id) != (Freedom::Free { root: id }) {
            return Err(problem(untranslated(
                "Move needs a free root placement. Unground it or drive its joint.",
            )));
        }
        let changes = moved_instance(
            item,
            Placement {
                translation: translation_mm.unwrap_or(item.placement.translation),
                rotation_deg: rotation_deg.unwrap_or(item.placement.rotation_deg),
            },
        );
        self.session(ItemTool::open(
            DraftItem::Instance(item.clone()),
            false,
            false,
        ));
        self.edit(changes);
        Ok(id)
    }

    fn prepare_link(
        &mut self,
        view: &ProjectView,
        edit: &Edit,
        link: &Target,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let id = target(link)?;
        let item = self.tool().link_to_edit(id).ok_or(Error::Stale)?;
        if self
            .assembly
            .motion_links()
            .iter()
            .filter(|l| l.id == id)
            .nth(1)
            .is_some()
        {
            return Err(Error::Invalid);
        }
        let writes = match edit {
            Edit::RenameLink { name, .. } => {
                persistent(self.tool().rename(view, ItemId::MotionLink(id), name))
            }
            Edit::RemoveLink { .. } => {
                persistent(self.tool().remove(ItemId::MotionLink(id), Some(self.built)))
            }
            Edit::ReverseLink { .. } => {
                self.session(ItemTool::open(DraftItem::MotionLink(item), false, false));
                self.edit(self.tool().link_reversed(Some(self.built)));
                Vec::new()
            }
            Edit::EditLink {
                side, field, per, ..
            } => {
                self.session(ItemTool::open(DraftItem::MotionLink(item), false, false));
                self.edit_link(*side, *field, *per)?;
                Vec::new()
            }
            Edit::UseTeeth { .. } | Edit::InterlockTeeth { .. } => {
                let pair = self.built.gear_pair(&item.motion).ok_or_else(|| {
                    problem(untranslated(
                        "The joints of this link turn no two gears that run with each other.",
                    ))
                })?;
                let used = LinkTeeth::of(&item.motion, self.built);
                let used = matches!(used, Some(LinkTeeth::Used(_)));
                self.session(ItemTool::open(DraftItem::MotionLink(item), false, false));
                let changes = if matches!(edit, Edit::UseTeeth { .. }) {
                    if used {
                        return Err(Error::Unchanged(untranslated(
                            "The link already turns by the teeth of its gears.",
                        )));
                    }
                    self.tool().with_teeth_used(Some(self.built))
                } else if pair.interlocked() == Some(false) {
                    self.tool().interlocked(Some(self.built))
                } else if pair.interlocked() == Some(true) {
                    return Err(Error::Unchanged(untranslated("The teeth mesh already.")));
                } else {
                    return Err(problem(untranslated(
                        "No turn of the second gear makes the teeth mesh.",
                    )));
                };
                self.edit(changes);
                Vec::new()
            }
            _ => return Err(Error::Invalid),
        };
        Ok((id, writes))
    }

    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn prepare(
        &mut self,
        edit: &Edit,
        new_id: Uuid,
        view: &ProjectView,
        data: DataId,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let mut writes = Vec::new();
        let id = match edit {
            Edit::CreateExplosion { .. }
            | Edit::AddStep { .. }
            | Edit::EditStep { .. }
            | Edit::RemoveStep { .. }
            | Edit::RenameExplosion { .. }
            | Edit::DuplicateExplosion { .. }
            | Edit::ReorderStep { .. }
            | Edit::SuggestExplosion { .. }
            | Edit::SetTrails { .. } => return self.prepare_explosion(view, edit, new_id),
            Edit::SetFlexible { .. } | Edit::SetPosition { .. } | Edit::ResetPosition { .. } => {
                return self.change_flexible(view, edit)
            }
            Edit::Insert {
                source_document,
                translation_mm,
                rotation_deg,
            } => {
                self.insert(
                    view,
                    data,
                    new_id,
                    source_document,
                    Placement {
                        translation: *translation_mm,
                        rotation_deg: *rotation_deg,
                    },
                )?;
                new_id
            }
            Edit::PlaceInline {
                inline_part,
                translation_mm,
                rotation_deg,
            } => {
                let source = self.inline_part(view, data, target(inline_part)?)?;
                let placement = Placement {
                    translation: *translation_mm,
                    rotation_deg: *rotation_deg,
                };
                self.place(view, data, new_id, source, placement)?;
                new_id
            }
            Edit::CreateInline {
                name,
                translation_mm,
                rotation_deg,
            } => {
                let placement = Placement {
                    translation: *translation_mm,
                    rotation_deg: *rotation_deg,
                };
                writes = self.new_part(view, new_id, name, placement)?;
                new_id
            }
            Edit::RenameInline { inline_part, name } => {
                let part = self.inline_part(view, data, target(inline_part)?)?;
                writes = persistent(self.tool().rename_part(part, name));
                part.uuid()
            }
            Edit::Move {
                instance,
                translation_mm,
                rotation_deg,
            } => self.move_instance(instance, *translation_mm, *rotation_deg)?,
            Edit::SetOverride {
                instance,
                parameter,
                expression,
            } => self.change_override(view, instance, *parameter, Some(expression))?,
            Edit::ResetOverride {
                instance,
                parameter,
            } => self.change_override(view, instance, *parameter, None)?,
            Edit::AddParameter { .. }
            | Edit::EditParameter { .. }
            | Edit::RenameParameter { .. }
            | Edit::RemoveParameter { .. } => {
                return self.change_parameter(view, data, edit, new_id)
            }
            Edit::SetExpression {
                item,
                field,
                expression,
            } => return self.change_expression(item, *field, Some(expression)),
            Edit::ClearExpression { item, field } => {
                return self.change_expression(item, *field, None)
            }
            Edit::CreateLinearPattern { .. }
            | Edit::CreateCircularPattern { .. }
            | Edit::FillHoles { .. }
            | Edit::EditPattern { .. }
            | Edit::ChangePatternKind { .. }
            | Edit::FlipPattern { .. }
            | Edit::RenamePattern { .. }
            | Edit::RemovePattern { .. }
            | Edit::LeaveOutCopies { .. }
            | Edit::RestoreCopies { .. }
            | Edit::TakeOutCopy { .. }
            | Edit::BreakUpPattern { .. } => return self.change_pattern(view, edit, new_id),
            Edit::RenameInstance { instance, name } => {
                let id = self.instance(instance)?.id;
                // The source keeps its name, also where this placement alone shows it.
                writes = persistent(self.tool().rename(view, ItemId::Instance(id), name));
                id
            }
            Edit::RenameJoint { joint, name } => {
                let id = self.joint_id(joint)?;
                writes = persistent(self.tool().rename(view, ItemId::Joint(id), name));
                id
            }
            Edit::Ground { instance, grounded } => {
                let item = self.instance(instance)?;
                if item.grounded != *grounded {
                    writes = self.assembly.toggle_ground(item.id, self.built);
                }
                item.id
            }
            Edit::RemoveInstance { instance } => {
                let id = self.instance(instance)?.id;
                let removed = self.tool().remove(ItemId::Instance(id), Some(self.built));
                writes = persistent(removed);
                id
            }
            Edit::RemoveJoint { joint } => {
                let id = self.joint_id(joint)?;
                let removed = self.tool().remove(ItemId::Joint(id), Some(self.built));
                writes = persistent(removed);
                id
            }
            Edit::SolveTogether { joint } => {
                let id = self.joint_id(joint)?;
                writes = self.built.solve_together(self.assembly);
                id
            }
            Edit::CreateLink { sides, reversed } => {
                self.new_link(new_id, sides, *reversed)?;
                new_id
            }
            Edit::RenameLink { link, .. }
            | Edit::ReverseLink { link }
            | Edit::EditLink { link, .. }
            | Edit::UseTeeth { link }
            | Edit::InterlockTeeth { link }
            | Edit::RemoveLink { link } => {
                return self.prepare_link(view, edit, link);
            }
            _ => self.prepare_joint(edit, new_id)?,
        };
        Ok((id, writes))
    }
}

/// Sample each value independently, always starting with the same project.
/// No draft, change or solved position survives a sample.
///
/// # Errors
/// Returns the index of the first invalid pose or failed solve.
pub fn sample(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    motion: &super::wire::assembly_edit::Sample,
) -> Result<Value, Error> {
    if !motion.valid() {
        return Err(Error::Invalid);
    }
    let mut samples = Vec::new();
    for (index, value) in motion.values.iter().enumerate() {
        let edit = Edit::DriveJoint {
            joint: Target::Id(motion.joint),
            field: motion.field,
            value: *value,
            check_pair: motion.check_pair.map(|pair| pair.map(Target::Id)),
        };
        let pose = plan(project, reg, cache, document, &edit, Uuid::nil()).map_err(|error| {
            Error::Sample {
                index,
                source: Box::new(error),
            }
        })?;
        samples.push(pose.result);
    }
    Ok(serde_json::json!({"document":document,"samples":samples,"continuous":false}))
}

/// Page through direct placements, joints, links, overrides, exploded views, parameters,
/// patterns with their copies, the joints inside flexible placements and the parts modeled in the
/// assembly.
///
/// # Errors
/// Rejects a missing document, a non-assembly or a failed build.
pub fn inspect(
    project: &Project,
    reg: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    offset: usize,
) -> Result<Value, Error> {
    let scratch = project.fork_going_on(project.user());
    let view = Arc::new(scratch.create_view(reg).map_err(|_| Error::Failed)?);
    let data = primary(&view, document)?;
    let owner = view
        .open_data_by_id::<AssemblyModule>(data)
        .ok_or_else(|| input(crate::commands::NO_ASSEMBLY))?;
    let built = build(cache, &view, data)?;
    let failures = Failures::collect(cache, &view, owner.persistent, &built)?;
    Ok(report::page(
        &view,
        owner.persistent,
        &built,
        &failures,
        offset,
    ))
}
