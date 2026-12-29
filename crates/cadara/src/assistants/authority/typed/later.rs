//! Reapply independent transactions to both snapshots. The written snapshot
//! must still reproduce the live data, and the original must reproduce the
//! compensation. Never infer independence just from the final values.
use super::{
    data, Assembly, AssemblyModule, Change, DataId, Drawing, DrawingModule, Error, ModelingModule,
    PersistentData, ProjectView, Transaction, A, D, P,
};
use drawing_module::NoteChange;
use module::{DataSection, Module};
use project::{LogKey, ModuleRegistry, Project};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in super::super) struct Later {
    active: BTreeMap<DataId, Vec<Change>>,
    redo: BTreeMap<DataId, Vec<Change>>,
}

impl Later {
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

    pub(in super::super) fn protect_redo(
        &mut self,
        project: &Project,
        reg: &ModuleRegistry,
        batch: LogKey,
        ids: &BTreeSet<DataId>,
        before: &ProjectView,
        after: &ProjectView,
    ) -> Result<(), Error> {
        super::super::super::revert::check_redo(project, reg, batch, |change| {
            if let Change::Transaction { id, .. } = change {
                if ids.contains(id) {
                    Self::record(&mut self.redo, change, &[], before, after)?;
                }
            }
            Ok(())
        })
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
    match tx {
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
        // A removal can also drop joints and their links.
        A::RemoveInstance(id) => {
            old.instance(*id) == written.instance(*id)
                && old
                    .joints()
                    .iter()
                    .chain(written.joints())
                    .all(|j| !j.uses(*id))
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
                && view.side_of().is_none_or(same_view)
        }
        D::EditView { id, .. } => same_view(*id),
        // Deleting a base can remove every side and dimension on it.
        D::RemoveView(id) => old.view(*id) == written.view(*id),
        D::AddDimension(d) => same_view(d.view) && old.dimension(d.id) == written.dimension(d.id),
        D::EditDimension { id, .. } | D::RemoveDimension(id) => {
            old.dimension(*id) == written.dimension(*id)
        }
    }
}
