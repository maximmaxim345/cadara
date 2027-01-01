//! Resolve names and rebuild in order on a private copy. The caller checks and
//! delivers the exact groups together, without replaying the editing commands.
use super::super::{
    assembly_edit, authors::is_batch, drawing_edit, inspection::GeometryKey, part_edit, sketch_edit,
};
use super::{
    dependents_by, edited, inspect, problem, unproven, AssemblyModule, Change, ChangeBuilder,
    DrawingModule, Error, ModelCache, ModelingModule, ModuleRegistry, Operation, Project,
    ProjectView,
};
use assembly_module::host_of;
use design_tools::{
    commands::{assembly_edit::Edit as AssemblyEdit, part_edit::Edit, Place},
    BranchLibrary, LibraryWrite, PlanError,
};
use materials::{LibraryChange, Material};
use modeling_module::persistent_data::ModelingTransaction;
use project::DataId;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

struct Step {
    writes: Vec<Change>,
    id: Uuid,
    changed: BTreeSet<Uuid>,
    result: Value,
    /// What to say when nothing else of the batch changes anything: the joint stays where it is.
    held: Option<Error>,
}

struct Trial<'a> {
    /// The project the batch is for, with what its writer may do. `project` may do everything.
    asked: &'a Project,
    original: Arc<ProjectView>,
    project: Project,
    registry: &'a ModuleRegistry,
    cache: &'a ModelCache,
    keys: &'a BTreeMap<Uuid, GeometryKey>,
    aliases: BTreeMap<String, (Place, Uuid)>,
    /// The Parts and Assemblies edited so far.
    edited: BTreeSet<DataId>,
    /// The steps made, per Part, each with its operation.
    made: BTreeMap<DataId, BTreeMap<Uuid, usize>>,
    /// The materials given to bodies that were there before.
    kept: BTreeSet<Uuid>,
    /// The last operation that changed each item.
    authors: BTreeMap<Uuid, usize>,
}

pub fn seed(project: &Project, index: usize) -> Result<Uuid, Error> {
    let ordinal = u32::try_from(index).map_err(|_| Error::TooLarge)?;
    Ok(Uuid::new_v5(&project.user().uuid(), &ordinal.to_be_bytes()))
}

/// The place of a name every later operation can use, wherever it works.
const ANYWHERE: Place = (Uuid::nil(), None);

/// Where later operations can use the name of the output.
pub const fn scope(op: &Operation) -> Place {
    let shared = matches!(op, Operation::PartEdit { edit, .. } if edit.writes_library());
    if shared {
        ANYWHERE
    } else {
        op.place()
    }
}

pub fn resolve(
    aliases: &BTreeMap<String, (Place, Uuid)>,
    op: &mut Operation,
) -> Result<(Place, Option<String>), Error> {
    let find = |alias: &str, place: Place| {
        aliases
            .get(alias)
            .filter(|(at, _)| *at == place || *at == ANYWHERE)
            .map(|(_, id)| *id)
    };
    // A part modeled in an Assembly goes by a name of that Assembly, its steps by names of the part.
    let around = (op.place().0, None);
    if !op.resolve_part(|alias| find(alias, around)) {
        return Err(Error::input(design_tools::commands::PART_UNKNOWN));
    }
    let place = op.place();
    let name = match &*op {
        Operation::PartEdit { output, .. }
        | Operation::SketchEdit { output, .. }
        | Operation::AssemblyEdit { output, .. }
        | Operation::DrawingEdit { output, .. } => output.clone(),
        Operation::ChangeExtrude { .. } => return Err(Error::Invalid),
    };
    if name
        .as_ref()
        .is_some_and(|alias| aliases.contains_key(alias))
    {
        return Err(Error::input(design_tools::commands::NAME_TAKEN));
    }
    let resolve = |alias: &str| find(alias, place);
    let resolved = match op {
        Operation::SketchEdit { edit, .. } => edit.resolve(resolve),
        Operation::PartEdit { edit, .. } => edit.resolve(resolve),
        Operation::AssemblyEdit { edit, .. } => edit.resolve(resolve),
        Operation::DrawingEdit { edit, .. } => edit.resolve(resolve),
        Operation::ChangeExtrude { .. } => false,
    };
    if !resolved {
        return Err(Error::input(design_tools::commands::NAME_UNKNOWN));
    }
    Ok((place, name))
}

/// Whether an edit of a Part names faces, edges or regions of its model.
fn takes_picks(op: &Operation) -> bool {
    match op {
        Operation::PartEdit { edit, .. } => !edit.selections().is_empty(),
        Operation::SketchEdit { edit, .. } => !edit.selections().is_empty(),
        _ => false,
    }
}

/// The step `id` and every step `writes` create, as a move of several bodies adds one for each.
fn steps_changed(writes: &[ModelingTransaction], id: Uuid) -> BTreeSet<Uuid> {
    let added = writes.iter().filter_map(|tx| match tx {
        ModelingTransaction::Create(created) => Some(created.id),
        _ => None,
    });
    added.chain([id]).collect()
}

impl Trial<'_> {
    // A later operation may hide a broken feature. Check its first
    // rebuild while the inputs and the affected body are still available.
    fn check_feature(&self, op: &Operation, id: Uuid) -> Result<(), Error> {
        let Operation::PartEdit { edit, .. } = op else {
            return Ok(());
        };
        let count = edit.pattern_count();
        let selected = matches!(
            edit,
            Edit::Extrude {
                regions: Some(_),
                ..
            } | Edit::Revolve {
                regions: Some(_),
                ..
            }
        );
        if count.is_none() && !selected && !matches!(edit, Edit::Sweep { .. }) {
            return Ok(());
        }
        let view = Arc::new(
            self.project
                .create_view(self.registry)
                .map_err(|_| Error::Failed)?,
        );
        let (doc, inline_part) = op.place();
        let data = edited(&view, doc, inline_part)?;
        let model = inspect::build(self.cache, &view, data)?;
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or(Error::Invalid)?
            .persistent;
        let checked = match count {
            Some(count) => part_edit::check_result(&model, id, count)
                .and_then(|()| part_edit::check_source_regions(part, &model, id)),
            None if selected => part_edit::check_profile_result(&view, data, &model, id),
            None => part_edit::check_sweep_result(&model, id),
        };
        checked.map_err(|error| match error {
            PlanError::Failed | PlanError::Design(_) => {
                part_edit::complaint(&view, data, &model, id)
                    .map_or_else(|| error.into(), Error::Design)
            }
            error => error.into(),
        })
    }

    /// Keeps which operation made or changed a step.
    fn record(&mut self, index: usize, next: &Step) {
        for write in &next.writes {
            if let Some((data, ModelingTransaction::Create(made))) =
                write.transaction::<ModelingModule>()
            {
                self.made.entry(data).or_default().insert(made.id, index);
            }
        }
        self.authors
            .extend(next.changed.iter().map(|id| (*id, index)));
    }

    /// The new steps that leave their Part as it was in `after`, in the order they were made.
    fn without_effect(&self, after: &Arc<ProjectView>) -> Result<Vec<Value>, Error> {
        let mut rows = Vec::new();
        for (data, made) in &self.made {
            let document = after.owner_of(*data).ok_or(Error::Denied)?;
            let steps = made.keys().copied().collect();
            for (step, message) in part_edit::without_effect(self.cache, after, *data, &steps)? {
                let mut row = json!({"document":document,"step":step,"operation":made[&step],"message":message});
                if host_of(after, *data).is_some() {
                    row["inline_part"] = json!(data.uuid());
                }
                rows.push((made[&step], row));
            }
        }
        rows.sort_by_key(|(index, _)| *index);
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    }

    /// Refuses picks in the Part `data`, modeled in the Assembly `host` if it is, once an earlier
    /// operation edited either.
    ///
    /// An edit and its inverse can restore the original content hash. A pick still belongs to the
    /// revision before both edits.
    fn check_picks(&self, data: DataId, host: Option<DataId>) -> Result<(), Error> {
        let why = if self.edited.contains(&data) {
            untranslated("An earlier operation of this batch already changed the Part, so its picks no longer count. Put the operation with the picks first, or send it in a batch of its own after a new look with geometry.")
        } else if host.is_some_and(|host| self.edited.contains(&host)) {
            untranslated("An earlier operation of this batch edits the assembly, whose parameters this part can read. Picks in the part are out of date then. Run the assembly edit first, read the picks again after the assembly edit, and use them in a new batch.")
        } else {
            return Ok(());
        };
        Err(Error::Outdated(why.to_owned()))
    }

    /// Plans one command on the materials all documents share, which names the part at `place`.
    fn plan_library(
        &mut self,
        view: &ProjectView,
        (doc, inline_part): Place,
        edit: &Edit,
        seed: Uuid,
    ) -> Result<Step, Error> {
        let part = edited(view, doc, inline_part)?;
        if view.open_data_by_id::<ModelingModule>(part).is_none() {
            return Err(no_part());
        }
        let library = BranchLibrary::of(&self.project);
        let plan = part_edit::plan_library(view, library, edit, seed)?;
        let parts = plan.writes.iter();
        let parts = parts.filter_map(Change::transaction::<ModelingModule>);
        self.edited.extend(parts.map(|(part, _)| part));
        Ok(Step {
            writes: plan.writes,
            id: plan.id,
            changed: BTreeSet::from([plan.id]),
            result: plan.result,
            held: None,
        })
    }

    /// Plans one edit of the assembly of `doc`.
    fn plan_assembly(&mut self, doc: Uuid, edit: &AssemblyEdit, seed: Uuid) -> Result<Step, Error> {
        let plan = if edit.selections().is_empty() {
            assembly_edit::plan(&self.project, self.registry, self.cache, doc, edit, seed)?
        } else {
            assembly_edit::plan_selected(
                &self.project,
                self.registry,
                self.cache,
                doc,
                edit,
                seed,
                assembly_edit::Picked {
                    view: &self.original,
                    keys: self.keys,
                },
            )?
        };
        let held = plan.held.map(held);
        if held.is_none() {
            self.edited.insert(plan.data);
        }
        let own = |tx| Change::new_transaction::<AssemblyModule>(plan.data, tx);
        let inside = |(part, tx)| Change::new_transaction::<ModelingModule>(part, tx);
        let created = assembly_edit::creation(doc, &plan.writes).into_iter();
        let parts = plan.parts.into_iter().map(inside);
        let writes = created.chain(plan.writes.into_iter().map(own));
        Ok(Step {
            writes: writes.chain(parts).collect(),
            id: plan.id,
            changed: plan.changed_ids,
            result: plan.result,
            held,
        })
    }

    /// Plans one edit of the Part `data`, or of one of its sketches.
    fn plan_part(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        op: &Operation,
        seed: Uuid,
    ) -> Result<(Vec<ModelingTransaction>, Uuid, Value), Error> {
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or_else(no_part)?
            .persistent;
        let planned = match op {
            Operation::SketchEdit { edit, .. } => {
                sketch_edit::plan_in(view, self.cache, data, edit, seed, self.keys)
            }
            Operation::PartEdit { edit, .. } => {
                part_edit::plan_in(view, self.cache, data, edit, seed, self.keys)
            }
            _ => return Err(Error::Invalid),
        };
        let planned = planned?;
        if let Operation::SketchEdit { edit, .. } = op {
            let original = self.original.open_data_by_id::<ModelingModule>(data);
            unproven::check(original.map(|p| p.persistent), part, edit, &planned.0)?;
        }
        Ok(planned)
    }

    /// Adds the material the bodies get to the library again when only a merge brought it, as the
    /// Material dialog does. One that this batch or an earlier one put there needs no second time.
    fn keep_material(&mut self, view: &ProjectView, op: &Operation) -> Vec<Change> {
        let library = BranchLibrary::of(&self.project);
        let mut cb = ChangeBuilder::from(view);
        if let Operation::PartEdit {
            edit: Edit::SetMaterial { material, .. },
            ..
        } = op
        {
            let before = library.read(&self.original).unwrap_or_default();
            // One no command could write, as a damaged file can hold, is left as it is.
            let whole = |m: &&Material| LibraryChange::Add((*m).clone()).check().is_ok();
            let mut listed = before.listed().filter(whole).map(|m| m.id);
            let material = material.id().filter(|id| listed.any(|other| other == *id));
            if let Some(material) = material.filter(|id| self.kept.insert(*id)) {
                let adds = |change: &Change| {
                    matches!(library.write(change),
                        Some(LibraryWrite::Change(LibraryChange::Add(m))) if m.id == material)
                };
                // Nobody undoes a batch, and Revert leaves the materials it added.
                if !self.asked.keeps_with(library.id(), is_batch, adds) {
                    materials::plan_keep(self.asked, view, library.id(), material, &mut cb);
                }
            }
        }
        cb.changes().cloned().collect()
    }

    fn step(
        &mut self,
        mut op: Operation,
        index: usize,
        check: &mut impl FnMut(&ProjectView, &Operation, Uuid, &[Change]) -> Result<(), Error>,
    ) -> Result<Step, Error> {
        let (place, name) = resolve(&self.aliases, &mut op)?;
        let (doc, inline_part) = place;
        let current = Arc::new(
            self.project
                .create_view(self.registry)
                .map_err(|_| Error::Failed)?,
        );
        let seed = seed(&self.project, index)?;
        // An earlier edit made this state, and nobody sees it.
        let between = (index > 0 && edits_part(&op)).then(|| self.cache.between());
        let next = match &op {
            Operation::PartEdit { edit, .. } if edit.writes_library() => {
                self.plan_library(&current, place, edit, seed)?
            }
            Operation::PartEdit { .. } | Operation::SketchEdit { .. } => {
                let data = edited(&current, doc, inline_part)?;
                let host = host_of(&current, data);
                if takes_picks(&op) {
                    self.check_picks(data, host.map(|(host, _)| host))?;
                }
                let plan = || self.plan_part(&current, data, &op, seed);
                let (writes, id, mut result) = self.cache.trying(data, plan)?;
                if !writes.is_empty() {
                    self.edited.insert(data);
                }
                if let Some((_, assembly)) = host {
                    // Every one of them shows the part as it is now, with its own overrides.
                    let placed = assembly.instances().iter();
                    let placed = placed.filter(|item| item.source == data).count();
                    result["placements"] = json!(placed);
                }
                // A setting of the Part has no item of its own.
                let id = if id.is_nil() { doc } else { id };
                let changed = steps_changed(&writes, id);
                let kept = self.keep_material(&current, &op);
                let part = writes.into_iter();
                let part = part.map(|tx| Change::new_transaction::<ModelingModule>(data, tx));
                Step {
                    // The first one names the entry in History.
                    writes: part.chain(kept).collect(),
                    id,
                    changed,
                    result,
                    held: None,
                }
            }
            Operation::AssemblyEdit { edit, .. } => self.plan_assembly(doc, edit, seed)?,
            Operation::DrawingEdit { edit, .. } => {
                if !edit.selections().is_empty() {
                    drawing_edit::validate_picks(&self.original, self.cache, doc, edit)?;
                }
                let plan = drawing_edit::plan(&current, self.cache, doc, edit, seed)?;
                Step {
                    writes: plan
                        .writes
                        .into_iter()
                        .map(|tx| Change::new_transaction::<DrawingModule>(plan.data, tx))
                        .collect(),
                    id: plan.id,
                    changed: plan.changed_ids.into_iter().collect(),
                    result: plan.result,
                    held: None,
                }
            }
            Operation::ChangeExtrude { .. } => return Err(Error::Invalid),
        };
        if next.writes.is_empty() {
            return match (next.held.clone(), name) {
                (Some(_), None) => Ok(next),
                // It gives a later operation nothing to refer to.
                (Some(held), Some(_)) => Err(held),
                (None, _) => Err(unchanged()),
            };
        }
        // Check the concrete targets while the same intermediate view is live.
        check(&current, &op, next.id, &next.writes)?;
        drop(between);
        self.apply(&current, &next.writes)?;
        self.check_feature(&op, next.id)?;
        self.record(index, &next);
        if let Some(name) = name {
            self.aliases.insert(name, (scope(&op), next.id));
        }
        Ok(next)
    }

    fn apply(&mut self, view: &ProjectView, writes: &[Change]) -> Result<(), Error> {
        let mut cb = ChangeBuilder::from(view);
        for write in writes {
            cb.push(write.clone());
        }
        self.project
            .apply_changes(cb, self.registry)
            .map_err(|_| Error::Failed)
    }
}

fn no_part() -> Error {
    Error::input(design_tools::commands::NO_PART)
}

const fn unchanged() -> Error {
    Error::Unchanged(untranslated(
        "Nothing changed, the design already is as asked.",
    ))
}

/// Why an edit that leaves a joint where it was changes nothing.
fn held(at: assembly_edit::Held) -> Error {
    Error::Design(format!(
        "{} {}. {} {}.",
        untranslated("Nothing changed. A limit or another joint holds this joint at"),
        at.reached,
        untranslated("The edit asked for"),
        at.requested,
    ))
}

const fn edits_part(op: &Operation) -> bool {
    matches!(
        op,
        Operation::PartEdit { .. } | Operation::SketchEdit { .. }
    )
}

/// The row of an operation without a write. The others of its batch go on.
fn untouched(op: &Operation, why: &str) -> Value {
    let (document, inline_part) = op.place();
    let mut row = json!({"document":document,"unchanged":true,"message":why});
    if let Some(part) = inline_part {
        row["inline_part"] = json!(part);
    }
    row
}

/// What the project was before `groups`, with the parts they make as they start: without a step.
/// So a new part compares like one that was there.
fn with_new_parts(
    project: &Project,
    registry: &ModuleRegistry,
    original: &Arc<ProjectView>,
    groups: &[Vec<Change>],
) -> Result<Arc<ProjectView>, Error> {
    let made = |change: &&Change| matches!(change, Change::CreateData { .. });
    let mut made = groups.iter().flatten().filter(made).peekable();
    if made.peek().is_none() {
        return Ok(original.clone());
    }
    let mut cb = ChangeBuilder::from(original.as_ref());
    for change in made {
        cb.push(change.clone());
    }
    let mut start = project.fork_going_on(project.user());
    start
        .apply_changes(cb, registry)
        .map_err(|_| Error::Failed)?;
    let view = start.create_view(registry).map_err(|_| Error::Failed)?;
    Ok(Arc::new(view))
}

pub fn plan_checked(
    project: &Project,
    registry: &ModuleRegistry,
    cache: &ModelCache,
    operations: &[Operation],
    preview: bool,
    keys: &BTreeMap<Uuid, GeometryKey>,
    mut check: impl FnMut(&ProjectView, &Operation, Uuid, &[Change]) -> Result<(), Error>,
) -> Result<(Value, Vec<Vec<Change>>), Error> {
    let original = Arc::new(project.create_view(registry).map_err(|_| Error::Failed)?);
    let mut trial = Trial {
        asked: project,
        original: original.clone(),
        project: project.fork_going_on(project.user()),
        registry,
        cache,
        keys,
        aliases: BTreeMap::new(),
        edited: BTreeSet::new(),
        made: BTreeMap::new(),
        kept: BTreeSet::new(),
        authors: BTreeMap::new(),
    };
    let mut changed = BTreeSet::new();
    let mut results = Vec::new();
    let mut groups = Vec::new();
    // The first operation that asked for what the design already is, and the first joint that stays
    // short of what was asked. That one did not get its way, so it speaks for a batch without effect.
    let (mut idle, mut short) = (None, None);
    let mut combined = ChangeBuilder::from(original.as_ref());
    for (index, op) in operations.iter().enumerate() {
        // Nobody sees the Part between two edits of it, so it needs no triangles.
        let between = (index + 1 < operations.len() && edits_part(op)).then(|| cache.between());
        let next = match trial.step(op.clone(), index, &mut check) {
            Err(Error::Unchanged(why)) if !op.names_output() => {
                check(&original, op, Uuid::nil(), &[]).map_err(|e| e.at(index))?;
                idle.get_or_insert_with(|| Error::Unchanged(why).at(index));
                groups.push(Vec::new());
                results.push(untouched(op, why));
                continue;
            }
            next => next.map_err(|e| e.at(index))?,
        };
        drop(between);
        if let Some(held) = next.held {
            check(&original, op, Uuid::nil(), &[]).map_err(|e| e.at(index))?;
            short.get_or_insert_with(|| held.at(index));
        }
        for write in &next.writes {
            combined.push(write.clone());
        }
        groups.push(next.writes);
        changed.extend(next.changed);
        results.push(next.result);
    }
    if let Some(why) = short.or(idle).filter(|_| groups.iter().all(Vec::is_empty)) {
        return Err(why);
    }
    let mut replay = project.fork_going_on(project.user());
    replay
        .apply_changes(combined, registry)
        .map_err(|_| Error::Failed)?;
    let after = Arc::new(replay.create_view(registry).map_err(|_| Error::Failed)?);
    let staged = trial
        .project
        .create_view(registry)
        .map_err(|_| Error::Failed)?;
    if !after.outdated_since(&staged).is_empty() || !staged.outdated_since(&after).is_empty() {
        return Err(Error::Failed);
    }
    let no_effect = trial.without_effect(&after)?;
    let start = with_new_parts(project, registry, &original, &groups)?;
    let (affected, diagnostics) = dependents_by(cache, &start, &after, &trial.authors)?;
    let library = BranchLibrary::of(project);
    if affected.is_empty() && library.read(&original) == library.read(&after) {
        return Err(problem(untranslated("The batch made no change.")));
    }
    let aliases = trial
        .aliases
        .into_iter()
        .map(|(name, (place, id))| {
            let mut item = json!({"id":id});
            if place != ANYWHERE {
                item["document"] = json!(place.0);
            }
            if let Some(part) = place.1 {
                item["inline_part"] = json!(part);
            }
            (name, item)
        })
        .collect::<BTreeMap<_, _>>();
    let mut report = json!({"preview":preview,"aliases":aliases,"operations":results,"affected_documents":affected,"changed_ids":changed,"diagnostics":diagnostics});
    if !no_effect.is_empty() {
        report["no_effect"] = no_effect.into();
    }
    Ok((report, groups))
}
