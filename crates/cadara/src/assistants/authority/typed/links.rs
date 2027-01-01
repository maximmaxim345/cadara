//! Follow placements, joint snaps and Drawing picks that Undo or Redo can bring back.
use super::{
    AssemblyModule, Change, DataId, Dimension, DimensionChange, Drawing, DrawingModule, Error,
    Later, PlacedSource, ProjectView, Stack, Uuid, ViewChange, A, D,
};
use assembly_module::{assembly::InstanceChange, joint::JointChange, tool::joint::SnapField};
use modeling_module::{
    expression::ParameterOverrides,
    topo::name::{NameTag, TopoName},
};
use module::DataSection;
use std::collections::{BTreeMap, BTreeSet};

fn drawing_cost(tx: &D) -> usize {
    match tx {
        // Text, label placement and paper changes cannot alter a link.
        D::AddNote { .. }
        | D::EditNote { .. }
        | D::RemoveNote(_)
        | D::AddPartsTable(_)
        | D::EditPartsTable { .. }
        | D::RemovePartsTable(_)
        | D::EditSheet { .. }
        | D::MoveSheet { .. }
        | D::SetAngle(_)
        | D::SetLength(_)
        | D::EditDimension {
            change:
                DimensionChange::SetPlace(_)
                | DimensionChange::SetDecimals(_)
                | DimensionChange::SetTolerance(_)
                | DimensionChange::SetText(_),
            ..
        } => 0,
        D::AddSheet(sheet) => 1 + sheet.views().len() + sheet.dimensions().len(),
        _ => 1,
    }
}

/// The tables a placement can set while the later edits of each stack are undone and redone one by
/// one, and how many edits of each stack a table holds.
#[derive(Clone, Default)]
struct Tables {
    reached: Vec<(ParameterOverrides, BTreeMap<Stack, usize>)>,
    written: BTreeMap<Stack, usize>,
}

impl Tables {
    /// Tables with one more edit of `stack`, which sets the whole table or changes a part of it.
    /// Undo takes the edits of a stack back from its last, so it only applies where all before it
    /// in the stack do.
    fn add(&mut self, stack: Stack, edit: &Rewrite) -> Vec<ParameterOverrides> {
        let before = self.written.get(&stack).copied().unwrap_or(0);
        let holds = |held: &BTreeMap<Stack, usize>| held.get(&stack).copied().unwrap_or(0);
        let from = if let Some(whole) = edit.whole {
            // The other stacks change nothing about it.
            vec![(whole.clone(), self.written.clone())]
        } else {
            let all = self.reached.iter();
            all.filter(|(_, held)| holds(held) == before)
                .cloned()
                .collect()
        };
        let mut added = Vec::new();
        for (mut table, mut held) in from {
            for change in &edit.changes {
                table = change.overrides(table.clone()).unwrap_or(table);
            }
            held.insert(stack, before + 1);
            added.push(table.clone());
            self.reached.push((table, held));
        }
        self.written.insert(stack, before + 1);
        added
    }
}

/// What one group of changes writes to the parameters of a placement.
#[derive(Default)]
struct Rewrite<'a> {
    /// The source of a placement the group adds.
    owner: Option<DataId>,
    whole: Option<&'a ParameterOverrides>,
    /// After `whole`.
    changes: Vec<&'a InstanceChange>,
}

// An inserted placement can be used several Redos after its insertion.
// Both histories start at the batch and share a prefix up to the first
// pending edit.
#[derive(Clone)]
pub(super) struct Links<'a> {
    base: &'a ProjectView,
    inserted: BTreeMap<(DataId, Uuid), BTreeSet<DataId>>,
    overrides: BTreeMap<(DataId, Uuid), Tables>,
    drawings: BTreeMap<DataId, Drawing>,
    repointed: BTreeMap<(DataId, Uuid), Stack>,
}

impl<'a> Links<'a> {
    pub(super) const fn new(base: &'a ProjectView) -> Self {
        Self {
            base,
            inserted: BTreeMap::new(),
            overrides: BTreeMap::new(),
            drawings: BTreeMap::new(),
            repointed: BTreeMap::new(),
        }
    }

    // Removing an instance on one stack does not erase it on another.
    // Remember each possible owner once, independent of the order in
    // which the sessions redo their edits.
    fn sources(&self, assembly: DataId, instance: Uuid) -> impl Iterator<Item = DataId> + '_ {
        let original = self
            .base
            .open_data_by_id::<AssemblyModule>(assembly)
            .and_then(|a| a.persistent.instance(instance))
            .map(|i| i.source);
        original.into_iter().chain(
            self.inserted
                .get(&(assembly, instance))
                .into_iter()
                .flatten()
                .copied()
                .filter(move |s| Some(*s) != original),
        )
    }

    fn source(&self, assembly: DataId, instance: Uuid) -> Option<DataId> {
        let mut sources = self.sources(assembly, instance);
        let first = sources.next()?;
        sources.next().is_none().then_some(first)
    }

    /// The tables of a placement, at first the one it has in the base.
    fn tables(&mut self, assembly: DataId, instance: Uuid) -> &mut Tables {
        let base = self.base;
        self.overrides
            .entry((assembly, instance))
            .or_insert_with(|| {
                let assembly = base.open_data_by_id::<AssemblyModule>(assembly);
                let placed = assembly.and_then(|a| a.persistent.instance(instance));
                let table = placed.map_or_else(ParameterOverrides::new, |i| i.overrides.clone());
                Tables {
                    reached: vec![(table, BTreeMap::new())],
                    written: BTreeMap::new(),
                }
            })
    }

    pub(super) fn placements(
        &mut self,
        group: &[&Change],
        stack: Stack,
        affected: &BTreeSet<DataId>,
        later: &mut Later,
        remaining: &mut usize,
    ) -> Result<(), Error> {
        let mut writes = BTreeMap::<_, Rewrite>::new();
        for (data, tx) in group
            .iter()
            .filter_map(|c| c.transaction::<AssemblyModule>())
        {
            match tx {
                A::AddInstance(i) => {
                    *remaining = remaining.checked_sub(1).ok_or(Error::TooLarge)?;
                    self.inserted
                        .entry((data, i.id))
                        .or_default()
                        .insert(i.source);
                    let added = Rewrite {
                        owner: Some(i.source),
                        whole: Some(&i.overrides),
                        changes: Vec::new(),
                    };
                    writes.insert((data, i.id), added);
                }
                A::RemoveInstance(id) => {
                    writes.remove(&(data, *id));
                }
                A::EditInstance {
                    id,
                    change: InstanceChange::SetOverrides(values),
                } => {
                    let whole = Rewrite {
                        whole: Some(values),
                        ..Rewrite::default()
                    };
                    writes.insert((data, *id), whole);
                }
                A::EditInstance {
                    id,
                    change: change @ InstanceChange::ChangeOverrides(_),
                } => {
                    let write = writes.entry((data, *id)).or_default();
                    write.owner = None;
                    write.changes.push(change);
                }
                _ => {}
            }
        }
        // Only the last table in a group can be reached, and a removed
        // instance has no live one.
        for ((data, instance), write) in writes {
            let tables = self.tables(data, instance).add(stack, &write);
            // One table for a group is counted below, as is each further one.
            let more = tables.len().saturating_sub(1);
            *remaining = remaining.checked_sub(more).ok_or(Error::TooLarge)?;
            let sources: Vec<DataId> = self
                .sources(data, instance)
                .filter(|s| write.owner.is_none_or(|id| id == *s) && affected.contains(s))
                .collect();
            for values in tables.iter().filter(|values| !values.is_empty()) {
                for &source in &sources {
                    *remaining = remaining.checked_sub(1).ok_or(Error::TooLarge)?;
                    let placed = PlacedSource {
                        assembly: data,
                        instance,
                        source,
                    };
                    later.pending_overrides.push((placed, values.clone()));
                }
            }
        }
        if !later.added_steps.is_empty() {
            self.joints(group, later, remaining)?;
        }
        Ok(())
    }

    fn joints(&self, group: &[&Change], later: &Later, remaining: &mut usize) -> Result<(), Error> {
        // A joint may acquire or clear either snap during a single edit.
        // Only the two final picks can become visible on Redo.
        let mut picks = BTreeMap::new();
        for (data, tx) in group
            .iter()
            .filter_map(|c| c.transaction::<AssemblyModule>())
        {
            match tx {
                A::AddJoint(joint) => {
                    picks.insert((data, joint.id, SnapField::First), &joint.first);
                    picks.insert((data, joint.id, SnapField::Second), &joint.second);
                }
                A::EditJoint {
                    id,
                    change: JointChange::SetFirst(pick),
                } => {
                    picks.insert((data, *id, SnapField::First), pick);
                }
                A::EditJoint {
                    id,
                    change: JointChange::SetSecond(pick),
                } => {
                    picks.insert((data, *id, SnapField::Second), pick);
                }
                A::RemoveJoint(id) => {
                    picks.remove(&(data, *id, SnapField::First));
                    picks.remove(&(data, *id, SnapField::Second));
                }
                _ => continue,
            }
            *remaining = remaining.checked_sub(1).ok_or(Error::TooLarge)?;
        }
        for ((data, _, _), pick) in picks {
            let Some(snap) = pick else { continue };
            let source = self.source(data, snap.instance);
            if snap
                .at
                .references()
                .into_iter()
                .chain(&snap.on)
                .any(|r| self.uses(&r.name, source, later))
            {
                return Err(Error::Stale);
            }
        }
        Ok(())
    }

    pub(super) fn drawings(
        &mut self,
        group: &[&Change],
        stack: Stack,
        later: &Later,
        (before, after): (&ProjectView, &ProjectView),
        remaining: &mut usize,
    ) -> Result<(), Error> {
        let mut changed = BTreeSet::new();
        let mut picks = BTreeMap::new();
        for (id, tx) in group
            .iter()
            .filter_map(|c| c.transaction::<DrawingModule>())
        {
            let cost = drawing_cost(tx);
            if cost == 0 {
                continue;
            }
            *remaining = remaining.checked_sub(cost).ok_or(Error::TooLarge)?;
            let drawing = self.drawings.entry(id).or_insert_with(|| {
                self.base
                    .open_data_by_id::<DrawingModule>(id)
                    .map_or_default(|d| d.persistent.clone())
            });
            drawing.apply(tx.clone());
            match tx {
                D::EditView {
                    id: view,
                    change: ViewChange::SetSource(_),
                }
                | D::RemoveView(view) => {
                    self.repointed.insert((id, *view), stack);
                    if matches!(tx, D::RemoveView(_)) {
                        continue;
                    }
                }
                D::AddSheet(sheet) => {
                    for d in sheet.dimensions() {
                        picks.insert((id, d.id), &d.measures);
                    }
                }
                D::AddDimension(d) => {
                    picks.insert((id, d.id), &d.measures);
                }
                D::EditDimension {
                    id: dimension,
                    change: DimensionChange::SetMeasures(m),
                } => {
                    picks.insert((id, *dimension), m.as_ref());
                }
                D::RemoveDimension(d) => {
                    picks.remove(&(id, *d));
                    continue;
                }
                D::EditView {
                    change: ViewChange::SetExplosion(Some(_)),
                    ..
                } => {}
                _ => continue,
            }
            changed.insert(id);
        }
        // Redo of a removal on another stack can make AddDimension or a
        // repick a no-op in this projection. Its own Redo still carries
        // the named geometry. An absent view cannot disprove that link.
        if !later.added_steps.is_empty() {
            for ((id, dimension), measures) in picks {
                if !self.scoped_pick(id, dimension, measures, stack)
                    && measures
                        .items()
                        .any(|item| self.uses(&item.on.name, None, later))
                {
                    return Err(Error::Stale);
                }
            }
        }
        for id in changed {
            let drawing = &self.drawings[&id];
            for sheet in drawing.sheets() {
                for d in sheet.dimensions() {
                    if !later.changed_motion.is_empty() {
                        later.check_span(drawing, d, before, after)?;
                    }
                    if !later.added_steps.is_empty() && self.uses_added_step(drawing, d, later) {
                        return Err(Error::Stale);
                    }
                }
            }
        }
        Ok(())
    }

    // A view switched to a copy on an independent stack can also hide
    // the original source while keeping the same step names. A side view
    // or a section inherits the source of the model view above it.
    fn scoped_pick(
        &self,
        id: DataId,
        dimension: Uuid,
        measures: &drawing_module::Measures,
        stack: Stack,
    ) -> bool {
        let drawing = &self.drawings[&id];
        let Some(d) = drawing
            .dimension(dimension)
            .filter(|d| d.measures == *measures)
        else {
            return false;
        };
        let mut view = d.view;
        loop {
            if self
                .repointed
                .get(&(id, view))
                .is_some_and(|&other| other != stack)
            {
                return false;
            }
            let Some((_, v)) = drawing.view(view) else {
                return false;
            };
            let Some(parent) = v.parent() else {
                return true;
            };
            view = parent;
        }
    }

    fn uses_added_step(&self, drawing: &Drawing, dimension: &Dimension, later: &Later) -> bool {
        let root = drawing.seen(dimension.view).map(|(id, _)| id);
        dimension.measures.items().any(|item| {
            let source = root.and_then(|data| {
                item.path
                    .iter()
                    .try_fold(data, |owner, &id| self.source(owner, id))
            });
            self.uses(&item.on.name, source, later)
        })
    }

    // A named edge can inherit a face of the feature. Joint snaps on
    // subassemblies name the inner placements in the topology itself.
    fn uses(&self, name: &TopoName, source: Option<DataId>, later: &Later) -> bool {
        let mut left = vec![(name, source)];
        while let Some((name, source)) = left.pop() {
            let parent_source = if name.tag == NameTag::Inserted {
                source.and_then(|owner| self.source(owner, name.step))
            } else if source.map_or_else(
                || later.added_steps.iter().any(|(_, id)| *id == name.step),
                |part| later.added_steps.contains(&(part, name.step)),
            ) {
                return true;
            } else {
                source
            };
            left.extend(name.parents.iter().map(|parent| (parent, parent_source)));
        }
        false
    }
}
