//! Recover the state immediately preceding the batch using normal module
//! transactions. Never restore an entire log, session, user view or document.
//! The caller verifies the exact replay on a disposable project.
use super::{
    Assembly as A, AssemblyModule, Change, DataId, DrawingModule, Error, ModelingModule, Part as P,
    ProjectView,
};
use assembly_module::assembly::{Assembly, InlinePart, InstanceChange};
use assembly_module::explosion::ExplosionChange;
use assembly_module::flexible::Flexible;
use assembly_module::joint::JointChange;
use assembly_module::pattern::InstancePatternChange;
use drawing_module::{Drawing, DrawingTransaction as D};
use modeling_module::{
    body::BodyId,
    number::Input,
    operation::{sketch::SketchChange, ModelingChange, ModelingOperation},
    persistent_data::{
        BodyEntry, ClearBody, Create, Delete, PersistentData, RenameBody, Reorder, SetBodyMaterial,
        Settled, Step,
    },
};
use module::{DataSection, Module};
use project::FieldWrites;

#[path = "drawing.rs"]
mod drawing;
#[path = "later.rs"]
mod later;
pub(super) use later::Later;

type Transaction<M> = <<M as Module>::PersistentData as DataSection>::Args;

// Undo additions in place alongside the module's field writes. Replacing an
// existing object would also replace fields the designer can still undo.
// A structural change or a solve may require restoring an object instead.
fn fields<M: FieldWrites>(
    id: DataId,
    edits: &[Change],
    old: &M::PersistentData,
    new: &M::PersistentData,
    direct: impl Fn(&Transaction<M>) -> Vec<Transaction<M>>,
    unchanged: impl Fn(&M::PersistentData, &M::PersistentData, &Transaction<M>) -> bool,
) -> Option<Vec<Transaction<M>>> {
    let mut trial = new.clone();
    let mut writes = Vec::new();
    for (target, edit) in edits.iter().rev().filter_map(Change::transaction::<M>) {
        // Writing back a value the batch already restored would override
        // earlier history when the designer undoes or redoes a later edit.
        if target != id || unchanged(old, new, edit) {
            continue;
        }
        let undone = direct(edit);
        let done = !undone.is_empty();
        for write in undone {
            trial.apply(write.clone());
            writes.push(write);
        }
        if !done {
            for field in M::field_writes(edit) {
                let value = M::field_value(old, &field.target, &field.value)?;
                let write = M::write_field(&trial, &field.target, &value)?;
                trial.apply(write.clone());
                writes.push(write);
            }
        }
        if writes.len() > super::MAX_WRITES {
            return None;
        }
    }
    (trial == *old).then_some(writes)
}

fn undo_part(old: &PersistentData, edit: &P) -> Option<P> {
    if let P::Create(c) = edit {
        return Some(P::Delete(Delete {
            id: c.id,
            name: c.name.clone(),
        }));
    }
    // A profile can add a formula to a dimension it just created. Removing
    // the constraint alone leaves its expression stored on the step.
    if let P::SetExpression {
        step_id,
        input: input @ Input::Dimension(id),
        ..
    } = edit
    {
        let step = old.steps().iter().find(|step| step.id == *step_id)?;
        if matches!(&step.operation, ModelingOperation::Sketch(s)
            if !s.constraints.iter().any(|(i, _)| i == id))
            && !step.expressions.iter().any(|(i, _)| i == input)
        {
            return Some(P::SetExpression {
                step_id: *step_id,
                input: *input,
                expression: None,
                settled: None,
            });
        }
    }
    let P::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    } = edit
    else {
        return None;
    };
    let sketch = || {
        let step = old.steps().iter().find(|step| step.id == *step_id)?;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        Some(sketch)
    };
    let constraint = |id| {
        sketch()?
            .constraints
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, c)| c.clone())
    };
    let change = match *change {
        SketchChange::AddPoint { id, .. } => SketchChange::DeletePoint { id },
        SketchChange::AddEntity { id, .. } => SketchChange::DeleteEntity { id },
        SketchChange::AddConstraint { id, .. } => SketchChange::DeleteConstraint { id },
        SketchChange::SetPolygon { id, .. } if sketch()?.polygon(id).is_none() => {
            SketchChange::DeletePolygon { id }
        }
        SketchChange::MovePoint { id, .. } => SketchChange::MovePoint {
            id,
            pos: sketch()?.point_position(id)?,
        },
        SketchChange::SetPointFixed { id, .. } => SketchChange::SetPointFixed {
            id,
            fixed: sketch()?.points.iter().find(|(i, _)| *i == id)?.1.fixed,
        },
        SketchChange::SetConstraint { id, .. } => SketchChange::SetConstraint {
            id,
            constraint: constraint(id)?,
        },
        SketchChange::DeleteConstraint { id } => SketchChange::AddConstraint {
            id,
            constraint: constraint(id)?,
        },
        SketchChange::SetAutomatic { id, .. } => SketchChange::SetAutomatic {
            id,
            snapped: sketch()?.snapped(id),
        },
        _ => return None,
    };
    Some(P::Edit {
        step_id: *step_id,
        change: ModelingChange::Sketch(change),
    })
}

// Deleting a step the batch added also undoes later changes to its
// fields. Looking for an old field value would force a rebuild of
// every edited step, including an independently renamed path sketch.
fn skip_part_field(old: &PersistentData, new: &PersistentData, edit: &P) -> bool {
    let target = match edit {
        P::Rename(rename) => Some(rename.id),
        P::Edit { step_id, .. }
        | P::SetExpression { step_id, .. }
        | P::Suppress { step_id, .. }
        | P::MarkPieces { step_id, .. } => Some(*step_id),
        _ => None,
    };
    target.is_some_and(|id| {
        old.steps().iter().all(|s| s.id != id) && new.steps().iter().any(|s| s.id == id)
    }) || later::part(old, new, edit, std::iter::empty())
}

/// Makes the placement `id` flexible again, with the positions it had.
fn flexed(old: &Assembly, id: uuid::Uuid) -> Vec<A> {
    let Some(flexible) = old.instance(id).and_then(|item| item.flexible.as_ref()) else {
        return Vec::new();
    };
    let positions = Flexible::default().changes_to(flexible);
    std::iter::once(InstanceChange::SetFlexible(true))
        .chain(positions)
        .map(|change| A::EditInstance { id, change })
        .collect()
}

fn undo_assembly(old: &Assembly, edit: &A) -> Option<A> {
    match edit {
        A::SetParameter(p) if old.parameters().iter().all(|o| o.id != p.id) => {
            Some(A::DeleteParameter {
                name: p.name.clone(),
                value: None,
            })
        }
        A::RenameParameter { from, to } => Some(A::RenameParameter {
            from: to.clone(),
            to: from.clone(),
        }),
        A::AddInstance(i) => Some(A::RemoveInstance(i.id)),
        A::AddJoint(j) => Some(A::RemoveJoint(j.id)),
        A::AddMotionLink(l) => Some(A::RemoveMotionLink(l.id)),
        A::AddExplosion(e) => Some(A::RemoveExplosion(e.id)),
        A::AddPattern(p) => Some(A::RemovePattern(p.id)),
        A::AddInlinePart(p) => Some(A::RemoveInlinePart(p.data)),
        A::EditPattern {
            id,
            change: InstancePatternChange::SetSkipped(key, true),
        } if old.pattern(*id).is_some_and(|p| !p.skipped.contains(key)) => Some(A::EditPattern {
            id: *id,
            change: InstancePatternChange::SetSkipped(key.clone(), false),
        }),
        _ => None,
    }
}

fn data<M: Module>(view: &ProjectView, id: DataId) -> Result<&M::PersistentData, Error> {
    view.open_data_by_id::<M>(id)
        .map(|d| d.persistent)
        .ok_or(Error::Stale)
}

pub(super) fn equal(id: DataId, left: &ProjectView, right: &ProjectView, later: &Later) -> bool {
    fn same<M: Module>(
        id: DataId,
        [left, right]: [&ProjectView; 2],
        later: &Later,
        alike: impl Fn(&M::PersistentData, &M::PersistentData) -> bool,
    ) -> bool {
        later
            .projected::<M>(id, left)
            .is_ok_and(|wanted| data::<M>(right, id).is_ok_and(|actual| alike(&wanted, actual)))
    }
    let views = [left, right];
    // Restoring a name or a flat pattern puts it behind those of the other bodies.
    same::<ModelingModule>(id, views, later, PersistentData::same_by_body)
        || same::<AssemblyModule>(id, views, later, PartialEq::eq)
        || same::<DrawingModule>(id, views, later, PartialEq::eq)
}

fn skip_assembly_field(a: &Assembly, b: &Assembly, tx: &A) -> bool {
    match tx {
        // Removing a newly created view also undoes every step added
        // to it in this batch. There is no prior field to recover.
        A::EditExplosion { id, .. } if a.explosion(*id).is_none() => true,
        A::EditPattern { id, .. } if a.pattern(*id).is_none() => true,
        A::RenameInlinePart { data, .. } if a.parts().iter().all(|p| p.data != *data) => true,
        // A placement that was rigid loses its positions with that.
        A::EditInstance {
            id,
            change: InstanceChange::SetPosition(_),
        } if a.instance(*id).is_some_and(|i| i.flexible.is_none()) => true,
        _ => later::assembly(a, b, tx),
    }
}

// Build the inverse from the batch's own snapshots only. Use later edits
// to check the replay, never as a source of values for the compensation.
pub(super) fn append(
    id: DataId,
    before: &ProjectView,
    after: &ProjectView,
    out: &mut Vec<Change>,
    edits: &[Change],
    later: &Later,
) -> Result<(), Error> {
    if let Ok(old) = data::<ModelingModule>(before, id) {
        let new = data::<ModelingModule>(after, id)?;
        let writes = if let Some(writes) = fields::<ModelingModule>(
            id,
            edits,
            old,
            new,
            |edit| undo_part(old, edit).into_iter().collect(),
            skip_part_field,
        ) {
            writes
        } else {
            let writes = part(old, new)?;
            later.check_rebuild::<ModelingModule>(
                id,
                new,
                writes
                    .iter()
                    .filter(|w| matches!(w, P::Delete(_) | P::DeleteParameter { .. })),
                |a, b, tx| {
                    let [a, b] = [a, b].map(|part| later::around(after, id, part));
                    later::part(&a, &b, tx, std::iter::empty())
                },
            )?;
            writes
        };
        out.extend(
            writes
                .into_iter()
                .map(|t| Change::new_transaction::<ModelingModule>(id, t)),
        );
    } else if let Ok(old) = data::<AssemblyModule>(before, id) {
        let new = data::<AssemblyModule>(after, id)?;
        let writes = if let Some(writes) = fields::<AssemblyModule>(
            id,
            edits,
            old,
            new,
            |tx| match tx {
                A::EditInstance {
                    id,
                    change: InstanceChange::SetFlexible(false),
                } => flexed(old, *id),
                _ => undo_assembly(old, tx).into_iter().collect(),
            },
            skip_assembly_field,
        ) {
            writes
        } else {
            let writes = assembly(old, new);
            later.check_rebuild::<AssemblyModule>(
                id,
                new,
                writes.iter().filter(|w| {
                    matches!(
                        w,
                        A::RemoveInstance(_)
                            | A::RemoveJoint(_)
                            | A::RemoveMotionLink(_)
                            | A::RemoveExplosion(_)
                            | A::RemovePattern(_)
                            | A::RemoveInlinePart(_)
                            | A::DeleteParameter { .. }
                    )
                }),
                later::assembly,
            )?;
            writes
        };
        out.extend(
            writes
                .into_iter()
                .map(|t| Change::new_transaction::<AssemblyModule>(id, t)),
        );
    } else {
        let old = data::<DrawingModule>(before, id)?;
        let new = data::<DrawingModule>(after, id)?;
        let writes = if let Some(writes) = drawing::inverse(id, edits, old, new) {
            writes
        } else {
            let writes = drawing(old, new);
            later.check_rebuild::<DrawingModule>(
                id,
                new,
                writes.iter().filter(|w| matches!(w, D::RemoveSheet(_))),
                later::drawing,
            )?;
            writes
        };
        out.extend(
            writes
                .into_iter()
                .map(|t| Change::new_transaction::<DrawingModule>(id, t)),
        );
    }
    if out.len() > super::MAX_WRITES {
        return Err(Error::TooLarge);
    }
    Ok(())
}

// The module appends these objects. Restore only from the first difference,
// removing dependent objects before their sources and then adding in order.
fn common<T: PartialEq>(old: &[T], new: &[T]) -> usize {
    old.iter().zip(new).take_while(|(a, b)| a == b).count()
}

/// Puts the parameters back in order, then the formulas and overrides that a renamed or deleted
/// one changed on what is still there.
fn formulas(old: &Assembly, new: &Assembly) -> Vec<A> {
    let mut writes = Vec::new();
    let parameters = common(old.parameters(), new.parameters());
    let gone = new.parameters()[parameters..].iter();
    writes.extend(gone.map(|p| A::DeleteParameter {
        name: p.name.clone(),
        value: None,
    }));
    let back = old.parameters()[parameters..].iter();
    writes.extend(back.cloned().map(A::SetParameter));
    for item in old.instances() {
        let Some(now) = new.instance(item.id).filter(|i| i.source == item.source) else {
            continue;
        };
        let id = item.id;
        let mut edit = |change| writes.push(A::EditInstance { id, change });
        for (number, formula) in item.expressions.iter() {
            if now.expressions.get(*number) != Some(formula) {
                edit(InstanceChange::SetExpression(
                    *number,
                    Some(formula.clone()),
                ));
            }
        }
        if now.overrides != item.overrides {
            edit(InstanceChange::SetOverrides(item.overrides.clone()));
        }
    }
    for item in old.joints() {
        let Some(now) = new.joint(item.id) else {
            continue;
        };
        for (number, formula) in item.expressions.iter() {
            if now.expressions.get(*number) != Some(formula) {
                writes.push(A::EditJoint {
                    id: item.id,
                    change: JointChange::SetExpression(*number, Some(formula.clone())),
                });
            }
        }
    }
    for item in old.patterns() {
        let Some(now) = new.pattern(item.id) else {
            continue;
        };
        for (number, formula) in item.expressions.iter() {
            if now.expressions.get(*number) != Some(formula) {
                writes.push(A::EditPattern {
                    id: item.id,
                    change: InstancePatternChange::SetExpression(*number, Some(formula.clone())),
                });
            }
        }
    }
    writes
}

fn assembly(old: &Assembly, new: &Assembly) -> Vec<A> {
    let mut writes = formulas(old, new);
    let mut now = new.clone();
    for write in &writes {
        now.apply(write.clone());
    }
    let new = &now;
    let done = writes.len();
    let instances = common(old.instances(), new.instances());
    let mut joints = common(old.joints(), new.joints());
    let mut links = common(old.motion_links(), new.motion_links());
    if instances < new.instances().len() {
        // Removing a placement can drop its joints and the links on them.
        joints = joints.min(
            new.joints()
                .iter()
                .position(|joint| {
                    new.instances()[instances..]
                        .iter()
                        .any(|i| joint.uses(i.id))
                })
                .unwrap_or(joints),
        );
    }
    if joints < new.joints().len() {
        links = links.min(
            new.motion_links()
                .iter()
                .position(|link| {
                    link.motion
                        .sides
                        .iter()
                        .flatten()
                        .any(|s| new.joints()[joints..].iter().any(|j| j.id == s.joint))
                })
                .unwrap_or(links),
        );
    }
    writes.extend(
        new.motion_links()[links..]
            .iter()
            .map(|l| A::RemoveMotionLink(l.id)),
    );
    writes.extend(new.joints()[joints..].iter().map(|j| A::RemoveJoint(j.id)));
    writes.extend(
        new.instances()[instances..]
            .iter()
            .map(|i| A::RemoveInstance(i.id)),
    );
    writes.extend(
        old.instances()[instances..]
            .iter()
            .cloned()
            .map(A::AddInstance),
    );
    writes.extend(old.joints()[joints..].iter().cloned().map(A::AddJoint));
    writes.extend(
        old.motion_links()[links..]
            .iter()
            .cloned()
            .map(A::AddMotionLink),
    );
    // A placement that went took itself out of the patterns copying it. Take
    // them back from the last one on, since a pattern can copy earlier ones.
    let mut now = new.clone();
    for write in &writes[done..] {
        now.apply(write.clone());
    }
    let patterns = common(old.patterns(), now.patterns());
    let gone = now.patterns()[patterns..].iter().rev();
    writes.extend(gone.map(|p| A::RemovePattern(p.id)));
    let back = old.patterns()[patterns..].iter();
    writes.extend(back.cloned().map(A::AddPattern));
    let made = |part: &&InlinePart| old.parts().iter().all(|p| p.data != part.data);
    let made = new.parts().iter().filter(made);
    writes.extend(made.map(|part| A::RemoveInlinePart(part.data)));
    for part in old.parts() {
        let mut now = new.parts().iter().filter(|p| p.data == part.data);
        if now.any(|p| p.name != part.name) {
            writes.push(A::RenameInlinePart {
                data: part.data,
                name: part.name.clone(),
            });
        }
    }
    // A structural edit in the same batch can force this fallback. The
    // exploded views themselves still need only their changed fields.
    for view in new.explosions() {
        let id = view.id;
        let Some(original) = old.explosion(id) else {
            writes.push(A::RemoveExplosion(id));
            continue;
        };
        let mut restore = |change| writes.push(A::EditExplosion { id, change });
        if view.name != original.name {
            restore(ExplosionChange::Rename(original.name.clone()));
        }
        if view.trails != original.trails {
            restore(ExplosionChange::SetTrails(original.trails));
        }
        if view.steps != original.steps {
            restore(ExplosionChange::SetSteps(original.steps.clone()));
        }
    }
    writes
}

fn drawing(old: &Drawing, new: &Drawing) -> Vec<D> {
    let mut writes = Vec::new();
    if old.length() != new.length() {
        writes.push(D::SetLength(old.length()));
    }
    if old.angle() != new.angle() {
        writes.push(D::SetAngle(old.angle()));
    }
    let sheets = common(old.sheets(), new.sheets());
    writes.extend(new.sheets()[sheets..].iter().map(|s| D::RemoveSheet(s.id)));
    writes.extend(old.sheets()[sheets..].iter().cloned().map(D::AddSheet));
    writes
}

fn create(s: &Step, before: Option<uuid::Uuid>, writes: &mut Vec<P>) {
    writes.push(P::Create(Create {
        id: s.id,
        before,
        name: s.name.clone(),
        operation: s.operation.clone(),
        part_number: s.part_number,
        joins_touching: s.joins_touching,
        folder: None,
    }));
    if s.suppressed {
        writes.push(P::Suppress {
            step_id: s.id,
            suppressed: true,
        });
    }
    if !s.piece_marks.is_empty() {
        writes.push(P::MarkPieces {
            step_id: s.id,
            marks: s.piece_marks.clone(),
        });
    }
    for (input, expr) in &s.expressions {
        writes.push(P::SetExpression {
            step_id: s.id,
            input: *input,
            expression: Some(expr.clone()),
            settled: Some(Settled::default()),
        });
    }
}

/// The bodies only `new` has an entry for, then the entries of `old` that `new` lacks. The entries
/// both have are left alone, since the designer may have changed those of other bodies since.
fn entries<'a, T: PartialEq>(
    old: &'a [(BodyId, T)],
    new: &'a [(BodyId, T)],
) -> (
    impl Iterator<Item = &'a BodyId>,
    impl Iterator<Item = &'a (BodyId, T)>,
) {
    let ids = new.iter().map(|(id, _)| id);
    let added = ids.filter(|id| old.iter().all(|(had, _)| had != *id));
    (added, old.iter().filter(|entry| !new.contains(entry)))
}

/// The names and materials bodies had.
fn bodies(old: &PersistentData, new: &PersistentData) -> Vec<P> {
    let clear = |id: &BodyId, entry| {
        let id = id.clone();
        P::ClearBody(ClearBody { id, entry })
    };
    let (named, renamed) = entries(old.body_names(), new.body_names());
    let (assigned, replaced) = entries(old.body_materials(), new.body_materials());
    named
        .map(|id| clear(id, BodyEntry::Name))
        .chain(renamed.map(|(id, name)| {
            P::RenameBody(RenameBody {
                id: id.clone(),
                new_name: name.clone(),
            })
        }))
        .chain(assigned.map(|id| clear(id, BodyEntry::Material)))
        .chain(replaced.map(|(id, material)| {
            P::SetBodyMaterial(SetBodyMaterial {
                id: id.clone(),
                material: *material,
            })
        }))
        .collect()
}

fn part(old: &PersistentData, new: &PersistentData) -> Result<Vec<P>, Error> {
    let mut writes = Vec::new();
    if old.units() != new.units() {
        writes.push(P::SetUnits(old.units()));
    }
    let pattern = |body: &BodyId, pattern| P::SetFlatPattern {
        body: body.clone(),
        pattern,
    };
    let (laid, changed) = entries(old.flat_patterns(), new.flat_patterns());
    writes.extend(laid.map(|body| pattern(body, None)));
    writes.extend(changed.map(|(body, saved)| pattern(body, Some(Box::new(saved.clone())))));
    writes.extend(bodies(old, new));
    let parameters = common(old.parameters(), new.parameters());
    for parameter in &new.parameters()[parameters..] {
        writes.push(P::DeleteParameter {
            name: parameter.name.clone(),
            value: None,
            settled: Some(vec![]),
        });
    }
    writes.extend(
        old.parameters()[parameters..]
            .iter()
            .cloned()
            .map(P::SetParameter),
    );
    let mut trial = new.clone();
    for write in &writes {
        trial.apply(write.clone());
    }
    // An edited sketch may have solver changes beyond the requested field.
    // Recreate that exact step and its expressions under the original ID.
    let mut folders = old.folders() != trial.folders();
    let changed = |step: &Step| !old.steps().contains(step);
    for step in trial.steps().iter().filter(|s| changed(s)) {
        folders |= trial.folder_of(step.id).is_some();
        writes.push(P::Delete(Delete {
            id: step.id,
            name: step.name.clone(),
        }));
    }
    // A step that is put back in its place leaves its folder on the way.
    let order = |part: &PersistentData, other: &PersistentData| -> Vec<_> {
        let kept = part.steps().iter().filter(|s| other.steps().contains(s));
        kept.map(|s| s.id).collect()
    };
    folders |= !old.folders().is_empty() && order(old, &trial) != order(&trial, old);
    if folders {
        writes.extend(trial.folders().iter().map(|f| P::Ungroup {
            id: f.id,
            name: f.name.clone(),
        }));
    }
    let mut remaining = trial
        .steps()
        .iter()
        .filter(|s| !changed(s))
        .map(|s| s.id)
        .collect::<Vec<_>>();
    let mut before = None;
    for step in old.steps().iter().rev() {
        if let Some(position) = remaining.iter().position(|id| *id == step.id) {
            if position + 1 != remaining.len() {
                writes.push(P::Reorder(Reorder {
                    id: step.id,
                    before,
                    folder: None,
                }));
            }
            remaining.remove(position);
        } else {
            create(step, before, &mut writes);
        }
        before = Some(step.id);
        if writes.len() > super::MAX_WRITES {
            return Err(Error::TooLarge);
        }
    }
    if folders {
        writes.extend(old.folders().iter().map(|f| P::Group {
            id: f.id,
            name: f.name.clone(),
            steps: f.steps.clone(),
        }));
    }
    Ok(writes)
}
