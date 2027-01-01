//! Reapply independent transactions to both snapshots. The written snapshot
//! must still reproduce the live data, and the original must reproduce the
//! compensation. Never infer independence just from the final values.
use super::super::PlacedSource;
use super::{
    data, Assembly, AssemblyModule, Change, DataId, Drawing, DrawingModule, Error, ModelingModule,
    PersistentData, ProjectView, Transaction, A, D, P,
};
use annotations::{AnnotationsChange, AnnotationsModule, Pin, Target as PinTarget};
use assembly_module::explosion::{ExplodeStep, ExplosionChange};
use assembly_module::joint::{JointChange, Snap};
use assembly_module::pattern::{InstancePatternChange, InstancePatternKind};
use assembly_module::view_state::AssemblyViewState;
use design_tools::{assembly_edit::hosted, BranchLibrary, LibraryWrite};
use drawing_module::{Dimension, DimensionChange, NoteChange, PartsTableChange, Shows, ViewChange};
use materials::LibraryChange;
use modeling_module::body::BodyId;
use modeling_module::expression::{Parameter, ParameterOverrides, Values};
use modeling_module::operation::{
    extrude::{ExtrudeChange, ExtrudeExtent, RegionSelection},
    pattern::AxisRef,
    revolve::RevolveChange,
    sweep::{PathCurve, SweepChange},
    ModelingChange, ModelingOperation,
};
use modeling_module::persistent_data::{BodyEntry, Step};
use modeling_module::topo::name::TopoName;
use module::{DataSection, Module};
use project::{LogKey, ModuleRegistry, Project};
use render_setup::{RenderSetupChange, RenderSetupModule, ViewField};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[path = "links.rs"]
mod links;
#[path = "parameters.rs"]
mod parameters;
#[path = "picks.rs"]
mod picks;

type Stack = (project::SessionId, Option<DataId>);

#[derive(Default)]
pub(in super::super) struct Later {
    active: BTreeMap<DataId, Vec<Change>>,
    redo: BTreeMap<DataId, Vec<Change>>,
    pub(in super::super) pending_removals: BTreeSet<(DataId, Uuid)>,
    pub(in super::super) pending_overrides: Vec<(PlacedSource, ParameterOverrides)>,
    added_steps: BTreeSet<(DataId, Uuid)>,
    added_placements: BTreeSet<Uuid>,
    changed_motion: BTreeSet<(DataId, Uuid)>,
    added_explosions: BTreeSet<(DataId, Uuid)>,
    render_sources: BTreeMap<DataId, DataId>,
    /// The parts the batch made in its Assemblies.
    created: BTreeSet<DataId>,
    created_placements: BTreeSet<Uuid>,
    /// What the batch changed in the material library, as the changes that take it back.
    library: Option<(BranchLibrary, Vec<LibraryChange>)>,
}

impl Later {
    pub(in super::super) fn for_batch(
        project: &Project,
        before: &ProjectView,
        edits: &[Change],
    ) -> Self {
        let mut later = Self {
            created: super::super::created(edits),
            ..Self::default()
        };
        for (data, tx) in edits
            .iter()
            .filter_map(Change::transaction::<ModelingModule>)
        {
            if let P::Create(c) = tx {
                later.added_steps.insert((data, c.id));
            }
        }
        for (data, tx) in edits
            .iter()
            .filter_map(Change::transaction::<AssemblyModule>)
        {
            match tx {
                A::AddInstance(i) => {
                    later.added_placements.insert(i.id);
                    if later.created.contains(&i.source) {
                        later.created_placements.insert(i.id);
                    }
                }
                A::EditExplosion {
                    id,
                    change: ExplosionChange::SetSteps(_),
                } => {
                    later.changed_motion.insert((data, *id));
                }
                A::AddExplosion(e) => {
                    later.added_explosions.insert((data, e.id));
                    if let Some(doc) = before.owner_of(data) {
                        // The first named view can create its setup after this batch.
                        let setup = render_setup::setup_id(before, doc).unwrap_or_else(|| {
                            project.fixed_id(Some(doc), project::fixed::RENDER_SETUP)
                        });
                        later.render_sources.insert(setup, data);
                    }
                }
                _ => {}
            }
        }
        later
    }

    pub(in super::super) fn keep_library(
        &mut self,
        library: BranchLibrary,
        undo: Vec<LibraryChange>,
    ) {
        self.library = (!undo.is_empty()).then_some((library, undo));
    }

    // Someone who set the same field of a material since, or deleted it or
    // brought it back, keeps what they chose.
    fn protect_library(&self, change: &Change) -> Result<(), Error> {
        let Some((library, undo)) = &self.library else {
            return Ok(());
        };
        let competes = match (library.write(change), change) {
            (Some(LibraryWrite::Change(later)), _) => undo.iter().any(|u| u.competes_with(later)),
            (
                None,
                Change::Resolve { id: Some(id), .. }
                | Change::MoveData { id, .. }
                | Change::DeleteData(id),
            ) => *id == library.id(),
            _ => false,
        };
        if competes {
            return Err(Error::Stale);
        }
        Ok(())
    }

    // A part the batch made goes with it, so it keeps whatever was built on it since: what was
    // modeled in it, another placement, a view in a Drawing or a comment, also one that only a
    // Redo would bring back.
    fn protect_created(&self, change: &Change) -> Result<(), Error> {
        if self.created.is_empty() {
            return Ok(());
        }
        let new = |id: &DataId| self.created.contains(id);
        let shown = |view: &drawing_module::View| match &view.shows {
            Shows::Model { source, .. } => new(source),
            _ => false,
        };
        let written = match change {
            Change::Transaction { id, .. }
            | Change::Resolve { id: Some(id), .. }
            | Change::CreateData { id, .. }
            | Change::EnsureData { id, .. }
            | Change::MoveData { id, .. }
            | Change::DeleteData(id) => new(id),
            _ => false,
        };
        let placed = change
            .transaction::<AssemblyModule>()
            .is_some_and(|(_, tx)| matches!(tx, A::AddInstance(item) if new(&item.source)));
        let drawn = change
            .transaction::<DrawingModule>()
            .is_some_and(|(_, tx)| match tx {
                D::AddSheet(sheet) => sheet.views().iter().any(shown),
                D::AddView { view, .. } => shown(view),
                D::EditView {
                    change: ViewChange::SetSource(source),
                    ..
                } => new(source),
                _ => false,
            });
        let there = |id: &Uuid| self.created_placements.contains(id);
        let on_new = |pin: &Pin| {
            new(&pin.data)
                || match &pin.on {
                    PinTarget::Whole => false,
                    PinTarget::Placement(id) => there(id),
                    // A pin of an outer assembly has the placements further in only in the name.
                    PinTarget::Item { instance, on, .. } => {
                        instance.as_ref().is_some_and(there) || names(&on.name, there)
                    }
                }
        };
        let pinned = change
            .transaction::<AnnotationsModule>()
            .is_some_and(|(_, tx)| match tx {
                AnnotationsChange::AddThread { pin, .. }
                | AnnotationsChange::SetPin { pin, .. } => on_new(pin),
                _ => false,
            });
        if written || placed || drawn || pinned {
            return Err(Error::Stale);
        }
        Ok(())
    }

    // Both Drawings and named Assembly views can link to an explosion. A later
    // clear or Undo can hide that link from the current rebuild, but the
    // designer must still be able to undo the clear or redo the association.
    pub(in super::super) fn protect_links(&self, change: &Change) -> Result<(), Error> {
        self.protect_library(change)?;
        self.protect_created(change)?;
        if self.added_explosions.is_empty() && self.added_placements.is_empty() {
            return Ok(());
        }
        if let Some((setup, tx)) = change.transaction::<RenderSetupModule>() {
            return self.protect_named_view(setup, tx);
        }
        let Some((_, tx)) = change.transaction::<DrawingModule>() else {
            return Ok(());
        };
        let links = |view: &drawing_module::View| {
            matches!(view.shows,
            Shows::Model { source, explosion: Some(id), .. }
                if self.added_explosions.contains(&(source, id)))
        };
        // A pick can go through several nested placements. A later source
        // switch does not remove a pending reference to one of them.
        let placed = |measures: &drawing_module::Measures| {
            measures.items().any(|item| {
                item.path
                    .iter()
                    .any(|id| self.added_placements.contains(id))
            })
        };
        let dependent = match tx {
            D::AddSheet(sheet) => {
                sheet.views().iter().any(links)
                    || sheet.dimensions().iter().any(|d| placed(&d.measures))
            }
            D::AddDimension(d) => placed(&d.measures),
            D::EditDimension {
                change: DimensionChange::SetMeasures(measures),
                ..
            } => placed(measures),
            D::AddView { view, .. } => links(view),
            // A field write records no source. The base may have switched
            // since, so its present source cannot disprove the dependency.
            D::EditView {
                change: ViewChange::SetExplosion(Some(id)),
                ..
            } => self.added_explosions.iter().any(|(_, added)| added == id),
            _ => false,
        };
        if dependent {
            Err(Error::Stale)
        } else {
            Ok(())
        }
    }

    fn protect_named_view(&self, setup: DataId, tx: &RenderSetupChange) -> Result<(), Error> {
        let Some(&source) = self.render_sources.get(&setup) else {
            return Ok(());
        };
        let content = match tx {
            RenderSetupChange::AddView { view, .. } => &view.content,
            RenderSetupChange::SetContent { content, .. }
            | RenderSetupChange::Restore {
                field: ViewField::Content(content),
                ..
            } => content,
            _ => return Ok(()),
        };
        if content.shown.module == AssemblyModule::uuid() {
            let state =
                AssemblyViewState::deserialize(&content.shown.state.0).map_err(|_| Error::Stale)?;
            if state
                .exploded
                .is_some_and(|shown| self.added_explosions.contains(&(source, shown.explosion)))
            {
                return Err(Error::Stale);
            }
        }
        Ok(())
    }

    pub(in super::super) fn include(
        &mut self,
        change: &Change,
        edits: &[Change],
        before: &ProjectView,
        after: &ProjectView,
    ) -> Result<(), Error> {
        Self::record(&mut self.active, change, edits, before, after)
    }

    fn record(
        changes: &mut BTreeMap<DataId, Vec<Change>>,
        change: &Change,
        edits: &[Change],
        before: &ProjectView,
        after: &ProjectView,
    ) -> Result<(), Error> {
        let Change::Transaction { id, .. } = *change else {
            return Err(Error::Stale);
        };
        let independent = if let Some((_, tx)) = change.transaction::<ModelingModule>() {
            let edited = edits
                .iter()
                .filter_map(Change::transaction::<ModelingModule>)
                .filter_map(|(target, tx)| (target == id).then_some(tx));
            part(
                &around(before, id, data::<ModelingModule>(before, id)?),
                &around(after, id, data::<ModelingModule>(after, id)?),
                tx,
                edited,
            )
        } else if let Some((_, tx)) = change.transaction::<AssemblyModule>() {
            assembly(
                data::<AssemblyModule>(before, id)?,
                data::<AssemblyModule>(after, id)?,
                tx,
            )
        } else if let Some((_, tx)) = change.transaction::<DrawingModule>() {
            drawing(
                data::<DrawingModule>(before, id)?,
                data::<DrawingModule>(after, id)?,
                tx,
            )
        } else {
            false
        };
        if !independent {
            return Err(Error::Stale);
        }
        let writes = changes.entry(id).or_default();
        if writes.len() >= super::super::MAX_WRITES {
            return Err(Error::TooLarge);
        }
        writes.push(change.clone());
        Ok(())
    }

    pub(in super::super) fn protect_history(
        &mut self,
        project: &Project,
        reg: &ModuleRegistry,
        batch: LogKey,
        ids: &BTreeSet<DataId>,
        (before, after): (&ProjectView, &ProjectView),
        current: &ProjectView,
    ) -> Result<(), Error> {
        let mut active = links::Links::new(after);
        let mut with_redo = None;
        let mut remaining = super::super::MAX_WRITES;
        let sources = parameters::sources(ids, before, after, current);
        let mut parameters = parameters::History::default();
        let drawings = !self.changed_motion.is_empty() || !self.added_steps.is_empty();
        let placements = !sources.is_empty() || !self.added_steps.is_empty();
        super::super::super::revert::check_history(
            project,
            reg,
            batch,
            drawings || placements,
            |redo, entry, group| {
                let stack = (entry.key.session, entry.scope);
                if redo {
                    for &change in group {
                        self.protect_links(change)?;
                        // Restoring a Drawing link can depend on an Assembly that
                        // the batch itself never wrote.
                        if let Some((source, A::RemoveInstance(id) | A::RemoveExplosion(id))) =
                            change.transaction::<AssemblyModule>()
                        {
                            self.pending_removals.insert((source, *id));
                        }
                        if let Change::Transaction { id, .. } = change {
                            if ids.contains(id) {
                                Self::record(&mut self.redo, change, &[], before, after)?;
                            }
                        }
                    }
                }
                if !sources.is_empty() {
                    parameters.record(stack, group, &sources, &mut remaining)?;
                }
                // Follow complete history entries both with and without Redo.
                // A later removal on a different stack cannot hide what
                // the pending edit targeted before that removal.
                if redo && with_redo.is_none() {
                    with_redo = Some(active.clone());
                }
                let mut check = |links: &mut links::Links<'_>| -> Result<(), Error> {
                    if placements {
                        links.placements(group, stack, &sources, self, &mut remaining)?;
                    }
                    if drawings {
                        links.drawings(group, stack, self, (before, after), &mut remaining)?;
                    }
                    Ok(())
                };
                if !redo {
                    check(&mut active)?;
                }
                if let Some(links) = &mut with_redo {
                    check(links)?;
                }
                Ok(())
            },
        )?;
        for &id in ids {
            let Some(part) = before.open_data_by_id::<ModelingModule>(id) else {
                continue;
            };
            let later = self
                .active
                .get(&id)
                .into_iter()
                .chain(self.redo.get(&id))
                .flatten()
                .filter_map(Change::transaction::<ModelingModule>)
                .map(|(_, tx)| tx)
                .collect::<Vec<_>>();
            if !later.is_empty() {
                let added = self
                    .added_steps
                    .iter()
                    .filter_map(|&(data, step)| (data == id).then_some(step))
                    .collect();
                picks::check(
                    &around(before, id, part.persistent),
                    &around(after, id, data::<ModelingModule>(after, id)?),
                    &later,
                    &added,
                )?;
            }
        }
        parameters.check(before, after, &self.pending_overrides, &mut remaining)
    }

    // A dimension between two parts is lost if an explosion moves them
    // apart. A movement of both together, or of neither, preserves the span.
    fn check_span(
        &self,
        drawing: &Drawing,
        d: &Dimension,
        before: &ProjectView,
        after: &ProjectView,
    ) -> Result<(), Error> {
        let mut parts = d.measures.items().filter_map(|item| item.path.first());
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else {
            return Ok(());
        };
        let (source, _) = drawing.seen(d.view).ok_or(Error::Stale)?;
        let Some(id) = drawing.explosion(d.view) else {
            return Ok(());
        };
        if a == b || !self.changed_motion.contains(&(source, id)) {
            return Ok(());
        }
        let old = data::<AssemblyModule>(before, source)?
            .explosion(id)
            .ok_or(Error::Stale)?;
        let written = data::<AssemblyModule>(after, source)?
            .explosion(id)
            .ok_or(Error::Stale)?;
        let separates = |step: &&ExplodeStep| {
            let first = step.instances.contains(a);
            let second = step.instances.contains(b);
            first != second || (step.evenly && first)
        };
        if !old
            .steps
            .iter()
            .filter(separates)
            .eq(written.steps.iter().filter(separates))
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    // If Undo exposes an earlier value, even a later edit that ended
    // back at the original value must survive. Check the objects a rebuild
    // removes before it puts their old contents back, including cascades.
    pub(super) fn check_rebuild<'a, M: Module>(
        &self,
        id: DataId,
        written: &M::PersistentData,
        removals: impl Iterator<Item = &'a Transaction<M>>,
        independent: impl Fn(&M::PersistentData, &M::PersistentData, &Transaction<M>) -> bool,
    ) -> Result<(), Error> {
        let mut later = self
            .active
            .get(&id)
            .into_iter()
            .chain(self.redo.get(&id))
            .flatten()
            .peekable();
        if later.peek().is_none() {
            return Ok(());
        }
        let mut removed = written.clone();
        for tx in removals {
            removed.apply(tx.clone());
        }
        for change in later {
            let (_, tx) = change.transaction::<M>().ok_or(Error::Stale)?;
            if !independent(written, &removed, tx) {
                return Err(Error::Stale);
            }
        }
        Ok(())
    }

    pub(super) fn projected<'a, M: Module>(
        &self,
        id: DataId,
        view: &'a ProjectView,
    ) -> Result<Cow<'a, M::PersistentData>, Error> {
        let mut result = Cow::Borrowed(data::<M>(view, id)?);
        if let Some(later) = self.active.get(&id) {
            for change in later {
                let (_, tx) = change.transaction::<M>().ok_or(Error::Stale)?;
                result.to_mut().apply(tx.clone());
            }
        }
        Ok(result)
    }
}

/// A part modeled in an Assembly with the parameters around it as its own, for what its formulas
/// come to.
pub(super) fn around<'a>(
    view: &ProjectView,
    id: DataId,
    part: &'a PersistentData,
) -> Cow<'a, PersistentData> {
    let outer = model_cache::outer_parameters(view, id);
    if outer.is_empty() {
        return Cow::Borrowed(part);
    }
    Cow::Owned(hosted(part, &outer))
}

const fn profile_sketch(operation: &ModelingOperation) -> Option<Uuid> {
    match operation {
        ModelingOperation::Extrude(e) if e.faces.is_empty() => Some(e.sketch_id),
        ModelingOperation::Revolve(r) => Some(r.sketch_id),
        _ => None,
    }
}

// A parameter can make two curves intersect without changing the saved
// sketch. Compare its live inputs without building a model for each Redo.
fn changed_values<'a>(
    old: &'a PersistentData,
    written: &'a PersistentData,
) -> Option<[Values<'a>; 2]> {
    (old.parameters() != written.parameters())
        .then(|| [old, written].map(|part| Values::new(part.parameters())))
}

fn same_geometry(
    left: Option<&Step>,
    right: Option<&Step>,
    values: Option<&[Values<'_>; 2]>,
) -> bool {
    let (Some(step), Some(other)) = (left, right) else {
        return left.is_none() && right.is_none();
    };
    // A name change cannot alter the regions or the stock a step supplies.
    if step.operation != other.operation
        || step.expressions != other.expressions
        || step.suppressed != other.suppressed
        || step.merged != other.merged
        || step.joins_touching != other.joins_touching
        || step.piece_marks != other.piece_marks
    {
        return false;
    }
    let Some([previous, now]) = values else {
        return true;
    };
    step.live_expressions().all(|(input, expression)| {
        let unit = input.unit(&step.operation);
        let a = expression.evaluate_with(unit, previous);
        let b = expression.evaluate_with(unit, now);
        matches!((a, b), (Ok(a), Ok(b)) if a.to_bits() == b.to_bits())
    })
}

// A repick may be pending on a different stack from a change of sketch.
// Check the feature's original sketch and the ones named by the picks.
fn profile_inputs(
    tx: &P,
    sketch: impl FnOnce(Uuid) -> Option<Uuid>,
) -> impl Iterator<Item = Uuid> + '_ {
    let (source, picks): (_, &[modeling_module::profile::RegionRef]) = match tx {
        P::Create(c) => (profile_sketch(&c.operation), &[]),
        P::Edit {
            change:
                ModelingChange::Extrude(ExtrudeChange::SetSketchId(id))
                | ModelingChange::Revolve(RevolveChange::SetSketchId(id)),
            ..
        } => (Some(*id), &[]),
        P::Edit {
            step_id,
            change:
                ModelingChange::Extrude(ExtrudeChange::SetRegions(picks))
                | ModelingChange::Revolve(RevolveChange::SetRegions(picks)),
        } => {
            let source = sketch(*step_id);
            let picks = match picks {
                RegionSelection::All => &[][..],
                RegionSelection::Regions(items) => items.as_slice(),
            };
            (source, picks)
        }
        _ => (None, &[]),
    };
    source.into_iter().chain(
        picks
            .iter()
            .map(|r| r.key.sketch)
            .filter(move |id| Some(*id) != source),
    )
}

/// Whether every step `change` names is one `same` accepts. What it names is read from how the log
/// saves it, so a kind of step or a field added later counts too.
fn names_only(change: &impl Serialize, same: impl Fn(Uuid) -> bool) -> bool {
    let Ok(saved) = serde_json::to_value(change) else {
        return false;
    };
    let mut left = vec![saved];
    while let Some(value) = left.pop() {
        match value {
            Value::String(text) => {
                if Uuid::try_parse(&text).is_ok_and(|id| !same(id)) {
                    return false;
                }
            }
            Value::Array(items) => left.extend(items),
            Value::Object(fields) => {
                for (key, value) in fields {
                    left.extend([Value::String(key), value]);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    true
}

// An older or independently created feature can start consuming the
// batch's geometry with a single field write, also on a pending Redo.
fn independent_pick(
    change: &ModelingChange,
    unchanged: impl Fn(Uuid) -> bool,
    same: impl Fn(Uuid) -> bool,
) -> bool {
    match change {
        ModelingChange::Extrude(ExtrudeChange::SetFaces(faces)) => {
            faces.iter().all(|face| unchanged(face.name.step))
        }
        ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::UpToFace(face))) => {
            unchanged(face.name.step)
        }
        ModelingChange::Revolve(RevolveChange::SetAxis(Some(axis))) => match &axis.reference {
            AxisRef::World(_) => true,
            AxisRef::Datum(id)
            | AxisRef::DatumAxis(id)
            | AxisRef::SketchLine { sketch: id, .. } => unchanged(*id),
            AxisRef::Face(face) | AxisRef::Edge(face) => unchanged(face.name.step),
        },
        change => names_only(change, same),
    }
}

/// Whether a body and what it was given are the same in both.
fn same_entry(
    old: &PersistentData,
    written: &PersistentData,
    id: &BodyId,
    entry: BodyEntry,
) -> bool {
    let maker = |part: &PersistentData| part.steps().iter().find(|s| s.id == id.step).cloned();
    maker(old) == maker(written)
        && match entry {
            BodyEntry::Name => old.body_name(id) == written.body_name(id),
            BodyEntry::Material => old.stored_material(id) == written.stored_material(id),
        }
}

pub(super) fn part<'a>(
    old: &PersistentData,
    written: &PersistentData,
    tx: &P,
    mut edited: impl Iterator<Item = &'a P>,
) -> bool {
    let previous = |id| old.steps().iter().find(|s| s.id == id);
    let current = |id| written.steps().iter().find(|s| s.id == id);
    let sketch = |id| current(id).and_then(|s| profile_sketch(&s.operation));
    let values = changed_values(old, written);
    // A new name alone takes nothing from a later pick, a new value of a formula can.
    let same = |id| same_geometry(previous(id), current(id), values.as_ref());
    if !profile_inputs(tx, sketch).all(same) {
        return false;
    }
    let unchanged = |id| previous(id) == current(id);
    match tx {
        P::Rename(rename) => {
            let name = |part: &PersistentData| {
                part.steps()
                    .iter()
                    .find(|s| s.id == rename.id)
                    .map(|s| s.name.clone())
            };
            name(old).is_some()
                && name(old) == name(written)
                && !edited.any(|e| matches!(e, P::Rename(r) if r.id == rename.id))
        }
        P::SetParameter(parameter) => {
            let lookup = |part: &PersistentData| {
                part.parameters()
                    .iter()
                    .find(|p| p.name == parameter.name || p.id == parameter.id)
                    .cloned()
            };
            lookup(old) == lookup(written)
                && !edited.any(|e| {
                    matches!(e, P::SetParameter(p) if p.name == parameter.name || p.id == parameter.id)
                })
        }
        P::Create(c) => {
            let sketch = profile_sketch(&c.operation);
            unchanged(c.id)
                && c.before.is_none_or(unchanged)
                && c.operation
                    .referenced_steps()
                    .into_iter()
                    .all(|id| Some(id) == sketch || same(id))
        }
        // A repick on an older Sweep can start using a newly added curve.
        // Redo will need that curve even if the current path no longer does.
        P::Edit {
            step_id,
            change: ModelingChange::Sweep(change),
        } => {
            let original = written.steps().iter().find_map(|s| match &s.operation {
                ModelingOperation::Sweep(sweep) if s.id == *step_id => Some(sweep),
                _ => None,
            });
            unchanged(*step_id)
                && match change {
                    SweepChange::SetPathSketch(id) | SweepChange::SetProfileSketch(id) => {
                        unchanged(*id)
                    }
                    SweepChange::SetPath(_) => original.is_none_or(|s| unchanged(s.path_sketch)),
                    SweepChange::SetRegions(_) | SweepChange::SetRound(None) => {
                        original.is_none_or(|s| unchanged(s.profile_sketch))
                    }
                    SweepChange::SetGuide(Some(guide)) => unchanged(guide.rail.sketch),
                    SweepChange::SetAlong(curves) if curves.is_empty() => {
                        original.is_none_or(|s| unchanged(s.path_sketch))
                    }
                    SweepChange::SetAlong(curves) => curves.iter().all(|curve| match curve {
                        PathCurve::Sketch { sketch, .. } => unchanged(*sketch),
                        PathCurve::Edge { reference, .. } => unchanged(reference.name.step),
                    }),
                    _ => names_only(&ModelingChange::Sweep(change.clone()), same),
                }
        }
        P::Edit { step_id, change } => {
            unchanged(*step_id) && independent_pick(change, unchanged, same)
        }
        P::ReplaceReferences {
            step_id,
            replacements,
        } => {
            unchanged(*step_id) && (replacements.iter()).all(|(_, picked)| names_only(picked, same))
        }
        P::SetExpression { step_id, .. }
        | P::MarkPieces { step_id, .. }
        | P::Suppress { step_id, .. } => unchanged(*step_id),
        P::Delete(d) => unchanged(d.id),
        // The base face and the body can be of a step the batch made.
        P::SetFlatPattern { body, pattern } => {
            let saved = |part: &PersistentData| {
                let mut entries = part.flat_patterns().iter();
                entries.find(|(id, _)| id == body).cloned()
            };
            let base = pattern.as_ref().and_then(|pattern| pattern.base.as_ref());
            saved(old) == saved(written)
                && unchanged(body.step)
                && base.is_none_or(|face| unchanged(face.name.step))
        }
        P::SetUnits(_) => old.units() == written.units(),
        P::RenameBody(r) => same_entry(old, written, &r.id, BodyEntry::Name),
        P::SetBodyMaterial(s) => same_entry(old, written, &s.id, BodyEntry::Material),
        P::ClearBody(c) => same_entry(old, written, &c.id, c.entry),
        _ => false,
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per change of an Assembly")]
pub(super) fn assembly(old: &Assembly, written: &Assembly, tx: &A) -> bool {
    // What no placement has the ID of can be a copy, which a pattern places.
    let same_part = |id: Uuid| {
        old.instance(id) == written.instance(id)
            && (old.instance(id).is_some() || old.patterns() == written.patterns())
    };
    let same_snap = |snap: &Snap| same_part(snap.instance);
    let same_kind = |kind: &InstancePatternKind| match kind {
        InstancePatternKind::Holes { joint } => {
            joint.is_none_or(|id| old.joint(id) == written.joint(id))
        }
        InstancePatternKind::Linear { .. } | InstancePatternKind::Circular { .. } => {
            kind.axis().and_then(|axis| axis.on).is_none_or(same_part)
        }
    };
    let same_items = |items: &[Uuid]| {
        let mut items = items.iter();
        items.all(|id| same_part(*id) && old.pattern(*id) == written.pattern(*id))
    };
    let unchanged = |steps: &[ExplodeStep]| {
        steps.iter().all(|step| {
            step.instances
                .iter()
                .copied()
                .chain(step.along.of)
                .all(same_part)
        })
    };
    match tx {
        A::AddExplosion(e) => old.explosion(e.id) == written.explosion(e.id) && unchanged(&e.steps),
        A::RemoveExplosion(id) => old.explosion(*id) == written.explosion(*id),
        A::EditExplosion { id, change } => {
            let a = old.explosion(*id);
            let b = written.explosion(*id);
            match change {
                ExplosionChange::Rename(_) => a.map(|e| &e.name) == b.map(|e| &e.name),
                ExplosionChange::SetTrails(_) => a.map(|e| e.trails) == b.map(|e| e.trails),
                // A designer's new view is absent from both snapshots, but a
                // later step can still move or follow a batch placement.
                ExplosionChange::SetSteps(steps) => {
                    a.map(|e| &e.steps) == b.map(|e| &e.steps) && unchanged(steps)
                }
            }
        }
        A::AddInstance(i) => old.instance(i.id) == written.instance(i.id),
        A::EditInstance { id, .. } => old.instance(*id) == written.instance(*id),
        A::AddJoint(joint) => {
            old.joint(joint.id) == written.joint(joint.id)
                && [&joint.first, &joint.second]
                    .into_iter()
                    .flatten()
                    .all(|snap| same_snap(snap))
        }
        A::EditJoint {
            id,
            change: JointChange::SetFirst(Some(snap)) | JointChange::SetSecond(Some(snap)),
        } => old.joint(*id) == written.joint(*id) && same_snap(snap),
        A::EditJoint { id, .. } => old.joint(*id) == written.joint(*id),
        // A removal can drop joints. Reverting an edited motion must not
        // put a removed placement back into its steps, even on Redo.
        A::RemoveInstance(id) => {
            old.instance(*id) == written.instance(*id)
                && old
                    .joints()
                    .iter()
                    .chain(written.joints())
                    .all(|j| !j.uses(*id))
                && old
                    .explosions()
                    .iter()
                    .chain(written.explosions())
                    .all(|e| {
                        !e.steps
                            .iter()
                            .any(|s| s.instances.contains(id) || s.along.of == Some(*id))
                            || old.explosion(e.id).map(|a| &a.steps)
                                == written.explosion(e.id).map(|a| &a.steps)
                    })
        }
        A::RemoveJoint(id) => {
            old.joint(*id) == written.joint(*id)
                && old
                    .motion_links()
                    .iter()
                    .chain(written.motion_links())
                    .all(|l| !l.uses(*id))
        }
        A::EditMotionLink { id, .. } | A::RemoveMotionLink(id) => {
            old.motion_link(*id) == written.motion_link(*id)
        }
        A::AddMotionLink(link) => {
            old.motion_link(link.id) == written.motion_link(link.id)
                && link
                    .motion
                    .sides
                    .iter()
                    .flatten()
                    .all(|s| old.joint(s.joint) == written.joint(s.joint))
        }
        A::SetParameter(parameter) => {
            let lookup = |assembly: &Assembly| {
                let mut parameters = assembly.parameters().iter();
                let same = |p: &&Parameter| p.name == parameter.name || p.id == parameter.id;
                parameters.find(same).cloned()
            };
            lookup(old) == lookup(written)
        }
        A::AddPattern(pattern) => {
            old.pattern(pattern.id) == written.pattern(pattern.id)
                && same_items(&pattern.parts)
                && same_kind(&pattern.kind)
        }
        A::EditPattern { id, change } => {
            old.pattern(*id) == written.pattern(*id)
                && match change {
                    InstancePatternChange::SetParts(parts) => same_items(parts),
                    InstancePatternChange::SetKind(kind) => same_kind(kind),
                    InstancePatternChange::SetAxis(axis) => axis.on.is_none_or(same_part),
                    InstancePatternChange::SetJoint(joint) => {
                        joint.is_none_or(|id| old.joint(id) == written.joint(id))
                    }
                    InstancePatternChange::Rename(_)
                    | InstancePatternChange::SetCount(_)
                    | InstancePatternChange::SetSpacing(_)
                    | InstancePatternChange::SetAngle(_)
                    | InstancePatternChange::SetSkipped(..)
                    | InstancePatternChange::SetExpression(..) => true,
                }
        }
        // It goes out of the patterns copying it, and joints on its copies fail.
        A::RemovePattern(_) => {
            old.patterns() == written.patterns() && old.joints() == written.joints()
        }
        A::AddInlinePart(part) => {
            let has = |assembly: &Assembly| assembly.parts().iter().any(|p| p.data == part.data);
            !has(old) && !has(written)
        }
        A::RenameInlinePart { data, .. } => {
            let name = |assembly: &Assembly| {
                let mut parts = assembly.parts().iter();
                parts.find(|p| p.data == *data).map(|p| p.name.clone())
            };
            name(old) == name(written)
        }
        A::SetLengthUnit(_) | A::SetAngleUnit(_) => true,
        _ => false,
    }
}

pub(super) fn drawing(old: &Drawing, written: &Drawing, tx: &D) -> bool {
    let same_sheet_presence = |id| old.sheet(id).is_some() == written.sheet(id).is_some();
    let same_view = |id| old.view(id).map(|(_, v)| v) == written.view(id).map(|(_, v)| v);
    // A side or a section stores only its parent. Follow the chain to the model and pose
    // that a dimension's picks actually refer to, including for Redo.
    let same_projection = |id| {
        same_view(id)
            && old.seen(id) == written.seen(id)
            && old.explosion(id) == written.explosion(id)
    };
    match tx {
        D::SetAngle(_) => old.angle() == written.angle(),
        D::SetLength(_) => old.length() == written.length(),
        D::AddSheet(sheet) => old.sheet(sheet.id) == written.sheet(sheet.id),
        D::RemoveSheet(id) => old.sheet(*id) == written.sheet(*id),
        D::MoveSheet { id, .. } => {
            super::drawing::follower(old, *id) == super::drawing::follower(written, *id)
        }
        D::EditSheet { id, change } => {
            let (Some(a), Some(b)) = (old.sheet(*id), written.sheet(*id)) else {
                return same_sheet_presence(*id);
            };
            super::drawing::sheet_field(a, change) == super::drawing::sheet_field(b, change)
        }
        D::AddNote { sheet, note } => {
            same_sheet_presence(*sheet) && old.note(note.id) == written.note(note.id)
        }
        D::EditNote { id, change } => {
            let a = old.note(*id);
            let b = written.note(*id);
            match change {
                NoteChange::SetText(_) => a.map(|n| &n.text) == b.map(|n| &n.text),
                NoteChange::SetPlace(_) => a.map(|n| n.at) == b.map(|n| n.at),
            }
        }
        D::RemoveNote(id) => old.note(*id) == written.note(*id),
        D::AddPartsTable(list) => {
            same_view(list.view) && old.parts_table(list.id) == written.parts_table(list.id)
        }
        D::EditPartsTable { id, change } => {
            let a = old.parts_table(*id);
            let b = written.parts_table(*id);
            match change {
                PartsTableChange::SetPlace(_) => a.map(|l| l.at) == b.map(|l| l.at),
                PartsTableChange::GiveNumbers(_) => a.map(|l| &l.numbers) == b.map(|l| &l.numbers),
                PartsTableChange::SetBalloons(_) => a.map(|l| l.balloons) == b.map(|l| l.balloons),
                PartsTableChange::PlaceBalloon { number, .. } => {
                    a.map(|l| l.placed.get(number)) == b.map(|l| l.placed.get(number))
                }
            }
        }
        D::RemovePartsTable(id) => old.parts_table(*id) == written.parts_table(*id),
        D::AddView { sheet, view } => {
            same_sheet_presence(*sheet)
                && same_view(view.id)
                && view.parent().is_none_or(same_projection)
        }
        D::EditView { id, change } => {
            let (Some((_, a)), Some((_, b))) = (old.view(*id), written.view(*id)) else {
                return same_view(*id);
            };
            match change {
                ViewChange::SetHidden(_) => a.hidden == b.hidden,
                ViewChange::SetSmooth(_) => a.smooth == b.smooth,
                ViewChange::SetCenters(_) => a.centers == b.centers,
                ViewChange::SetAxes(_) => a.axes == b.axes,
                // Switching a source clears its explosion and what is left out too.
                ViewChange::SetExplosion(_)
                | ViewChange::SetPartShown { .. }
                | ViewChange::SetSource(_) => a.shows == b.shows,
                _ => same_view(*id),
            }
        }
        // Deleting a base can remove every side and dimension on it.
        D::RemoveView(id) => old.view(*id) == written.view(*id),
        D::AddDimension(d) => {
            same_projection(d.view) && old.dimension(d.id) == written.dimension(d.id)
        }
        D::EditDimension {
            id,
            change: DimensionChange::SetMeasures(_),
        } => {
            old.dimension(*id) == written.dimension(*id)
                && old.dimension(*id).is_none_or(|d| same_projection(d.view))
        }
        D::EditDimension { id, .. } | D::RemoveDimension(id) => {
            old.dimension(*id) == written.dimension(*id)
        }
    }
}

/// Whether `name` or one it comes from is of a step or placement that `is` accepts.
fn names(name: &TopoName, is: impl Fn(&Uuid) -> bool) -> bool {
    name.names().any(|name| is(&name.step))
}
