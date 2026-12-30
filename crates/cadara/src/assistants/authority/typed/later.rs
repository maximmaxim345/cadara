//! Reapply independent transactions to both snapshots. The written snapshot
//! must still reproduce the live data, and the original must reproduce the
//! compensation. Never infer independence just from the final values.
use super::{
    data, Assembly, AssemblyModule, Change, DataId, Drawing, DrawingModule, Error, ModelingModule,
    PersistentData, ProjectView, Transaction, A, D, P,
};
use assembly_module::explosion::{ExplodeStep, ExplosionChange};
use assembly_module::view_state::AssemblyViewState;
use drawing_module::{Dimension, DimensionChange, NoteChange, Shows, ViewChange};
use module::{DataSection, Module};
use project::{LogKey, ModuleRegistry, Project};
use render_setup::{RenderSetupChange, RenderSetupModule, ViewField};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Default)]
pub(in super::super) struct Later {
    active: BTreeMap<DataId, Vec<Change>>,
    redo: BTreeMap<DataId, Vec<Change>>,
    pub(in super::super) pending_removals: BTreeSet<(DataId, Uuid)>,
    added_placements: BTreeSet<Uuid>,
    changed_motion: BTreeSet<(DataId, Uuid)>,
    added_explosions: BTreeSet<(DataId, Uuid)>,
    render_sources: BTreeMap<DataId, DataId>,
}

impl Later {
    pub(in super::super) fn for_batch(
        project: &Project,
        before: &ProjectView,
        edits: &[Change],
    ) -> Self {
        let mut later = Self::default();
        for (data, tx) in edits
            .iter()
            .filter_map(Change::transaction::<AssemblyModule>)
        {
            match tx {
                A::AddInstance(i) => {
                    later.added_placements.insert(i.id);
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

    // Both Drawings and named Assembly views can link to an explosion. A later
    // clear or Undo can hide that link from the current rebuild, but the
    // designer must still be able to undo the clear or redo the association.
    pub(in super::super) fn protect_links(&self, change: &Change) -> Result<(), Error> {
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
                data::<ModelingModule>(before, id)?,
                data::<ModelingModule>(after, id)?,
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
        let mut active = BTreeMap::new();
        let mut pending = BTreeMap::new();
        let mut remaining = super::super::MAX_WRITES;
        let motion = !self.changed_motion.is_empty();
        super::super::super::revert::check_history(project, reg, batch, motion, |redo, group| {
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
            if !motion {
                return Ok(());
            }
            // Undo can reveal a deleted dimension. Redo can reinstate a
            // dimension or the association it inherits. Check each whole
            // history entry, never a transient state inside a merge.
            let (drawings, base) = if redo {
                (&mut pending, current)
            } else {
                (&mut active, after)
            };
            let mut changed = BTreeSet::new();
            for (id, tx) in group
                .iter()
                .filter_map(|c| c.transaction::<DrawingModule>())
            {
                remaining = remaining.checked_sub(1).ok_or(Error::TooLarge)?;
                let drawing = drawings.entry(id).or_insert_with(|| {
                    base.open_data_by_id::<DrawingModule>(id)
                        .map_or_default(|d| d.persistent.clone())
                });
                drawing.apply(tx.clone());
                if matches!(
                    tx,
                    D::AddSheet(_)
                        | D::AddDimension(_)
                        | D::EditView {
                            change: ViewChange::SetExplosion(Some(_)),
                            ..
                        }
                        | D::EditDimension {
                            change: DimensionChange::SetMeasures(_),
                            ..
                        }
                ) {
                    changed.insert(id);
                }
            }
            for id in changed {
                let drawing = &drawings[&id];
                for sheet in drawing.sheets() {
                    for d in sheet.dimensions() {
                        self.check_span(drawing, d, before, after)?;
                    }
                }
            }
            Ok(())
        })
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

pub(super) fn part<'a>(
    old: &PersistentData,
    written: &PersistentData,
    tx: &P,
    mut edited: impl Iterator<Item = &'a P>,
) -> bool {
    let unchanged =
        |id| old.steps().iter().find(|s| s.id == id) == written.steps().iter().find(|s| s.id == id);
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
            unchanged(c.id)
                && c.before.is_none_or(unchanged)
                && c.operation.referenced_steps().into_iter().all(unchanged)
        }
        P::Edit { step_id, .. }
        | P::SetExpression { step_id, .. }
        | P::ReplaceReferences { step_id, .. }
        | P::MarkPieces { step_id, .. }
        | P::Suppress { step_id, .. } => unchanged(*step_id),
        P::Delete(d) => unchanged(d.id),
        P::SetUnits(_) => true,
        _ => false,
    }
}

pub(super) fn assembly(old: &Assembly, written: &Assembly, tx: &A) -> bool {
    let unchanged = |steps: &[ExplodeStep]| {
        steps.iter().all(|step| {
            step.instances
                .iter()
                .copied()
                .chain(step.along.of)
                .all(|id| old.instance(id) == written.instance(id))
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
                    .all(|snap| old.instance(snap.instance) == written.instance(snap.instance))
        }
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
        A::SetLengthUnit(_)
        | A::SetAngleUnit(_)
        | A::SetParameter(_)
        | A::RenameInlinePart { .. } => true,
        _ => false,
    }
}

pub(super) fn drawing(old: &Drawing, written: &Drawing, tx: &D) -> bool {
    let same_sheet_presence = |id| old.sheet(id).is_some() == written.sheet(id).is_some();
    let same_view = |id| old.view(id).map(|(_, v)| v) == written.view(id).map(|(_, v)| v);
    // A side stores only its parent. Follow the chain to the model and pose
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
        D::AddView { sheet, view } => {
            same_sheet_presence(*sheet)
                && same_view(view.id)
                && view.side_of().is_none_or(same_projection)
        }
        D::EditView { id, change } => {
            let (Some((_, a)), Some((_, b))) = (old.view(*id), written.view(*id)) else {
                return same_view(*id);
            };
            match change {
                ViewChange::SetHidden(_) => a.hidden == b.hidden,
                ViewChange::SetSmooth(_) => a.smooth == b.smooth,
                ViewChange::SetCenters(_) => a.centers == b.centers,
                // Switching a source clears its explosion too.
                ViewChange::SetExplosion(_) | ViewChange::SetSource(_) => a.shows == b.shows,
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
