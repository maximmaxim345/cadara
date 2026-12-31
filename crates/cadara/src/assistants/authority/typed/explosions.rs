//! The module stores the whole list for a step edit. Authorize only the requested
//! insertion, replacement or removal and preserve every other step in order.
use super::{Assembly as Tx, AssemblyModule, Change, DrawingModule, ModelCache, ProjectView, Uuid};
use assembly_module::{
    assembly::Assembly,
    build::BuiltAssembly,
    explosion::{Along, ExplodeStep, Explosion, ExplosionChange as Field},
};
use design_tools::assembly_edit::{build, duplicated_explosion, suggested_explosion};
use desktop_mcp::policy::{
    assembly_edit::{
        explosion_motion, explosion_steps, first_explosion_step, Edit, Target,
        MAX_EXPLOSION_REFERENCES, MAX_EXPLOSION_STEPS, MAX_STEP_INSTANCES,
    },
    valid_distance_mm, Error,
};
use drawing_module::{DrawingTransaction as DrawingTx, Shows, ViewChange};
use module::DataSection;
use project::{BranchId, DataId, LogEntry, Project};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn bounded(id: Uuid, steps: &[ExplodeStep]) -> bool {
    let mut ids = BTreeSet::from([id, Uuid::nil()]);
    !id.is_nil()
        && (1..=MAX_EXPLOSION_STEPS).contains(&steps.len())
        && steps.iter().all(|s| {
            ids.insert(s.id)
                && (1..=MAX_STEP_INSTANCES).contains(&s.instances.len())
                && valid_distance_mm(s.distance.abs())
                && s.along.direction.iter().all(|n| n.is_finite())
                && s.along.direction.iter().any(|n| *n != 0.)
        })
        && steps.iter().map(|s| s.instances.len()).sum::<usize>() <= MAX_EXPLOSION_REFERENCES
        && steps.iter().all(|s| {
            s.instances.is_disjoint(&ids) && s.along.of.is_none_or(|part| !ids.contains(&part))
        })
}

pub(super) fn permitted(tx: &Tx) -> bool {
    match tx {
        Tx::AddExplosion(e) => {
            bounded(e.id, &e.steps)
                && (complete(e)
                    || e.trails
                        && matches!(&e.steps[..], [s] if s.id == first_explosion_step(e.id)
                            && !s.evenly && s.along.of.is_none() && s.distance > 0.))
        }
        Tx::EditExplosion {
            change: Field::SetSteps(steps),
            id,
        } => bounded(*id, steps),
        Tx::EditExplosion {
            change: Field::Rename(_) | Field::SetTrails(_),
            id,
        } => !id.is_nil(),
        _ => false,
    }
}

/// Whether the view came with all its steps, as a copy or a suggested one does. Their IDs tell.
fn complete(e: &Explosion) -> bool {
    e.steps
        .iter()
        .map(|s| s.id)
        .eq(explosion_steps(e.id).take(e.steps.len()))
}

/// Whether `next` holds the steps `old` with a single one at another place.
fn reordered(old: &[ExplodeStep], next: &[ExplodeStep]) -> bool {
    let rotated = |by| {
        let mut steps = old.to_vec();
        steps.rotate_left(by);
        steps == next
    };
    rotated(1) || rotated(old.len() - 1)
}

// History stores no operation names. The first difference must account for
// the whole change, including the order of every step after it.
fn transition(old: &[ExplodeStep], next: &[ExplodeStep], placed: impl Fn(&Uuid) -> bool) -> bool {
    let authored = |step: &ExplodeStep| {
        let length_squared = step.along.direction.iter().map(|x| x * x).sum::<f64>();
        !step.evenly
            && step.along.of.is_none()
            && step.distance > 0.
            && (length_squared - 1.).abs() <= 8. * f64::EPSILON
            && step.instances.iter().all(&placed)
    };
    let first = old.iter().zip(next).take_while(|(a, b)| a == b).count();
    let after = old.iter().rev().zip(next.iter().rev());
    let last = after.take_while(|(a, b)| a == b).count();
    if old.len() == next.len()
        && first + last < old.len()
        && reordered(
            &old[first..old.len() - last],
            &next[first..old.len() - last],
        )
    {
        return true;
    }
    match (&old[first..], &next[first..]) {
        ([], [added]) => authored(added),
        ([_removed, rest @ ..], tail) if rest == tail => true,
        ([previous, rest @ ..], [edited, tail @ ..]) => {
            previous.id == edited.id
                && !previous.evenly
                && previous.along.of.is_none()
                && rest == tail
                && authored(edited)
        }
        _ => false,
    }
}

// Live authorization and receipt lookup need the same proof. A build can
// resolve a copy that fills a hole, but the saved Assembly alone cannot.
fn supported(assembly: &Assembly, id: Uuid, steps: &[ExplodeStep]) -> bool {
    if !bounded(id, steps) {
        return false;
    }
    let mut missing = steps
        .iter()
        .flat_map(|step| step.instances.iter().copied().chain(step.along.of))
        .filter(|id| assembly.instance(*id).is_none())
        .collect::<BTreeSet<_>>();
    for pattern in assembly.patterns() {
        if missing.is_empty() {
            break;
        }
        if let Some(copies) = assembly.copies_of(pattern.id) {
            for id in copies {
                missing.remove(&id);
            }
        }
    }
    missing.is_empty()
}

// Use the writer's snapshot and advance each list in transaction order. A
// batch can add a placement or a view and use it in a subsequent step.
pub(in super::super::super) fn allowed_steps(
    project: &Project,
    branch: BranchId,
    entry: &LogEntry,
    changes: &[Change],
) -> bool {
    let transactions = || {
        changes
            .iter()
            .filter_map(Change::transaction::<AssemblyModule>)
    };
    let targets = transactions()
        .filter_map(|(id, tx)| {
            matches!(tx, Tx::AddExplosion(_) | Tx::EditExplosion { .. }).then_some(id)
        })
        .collect::<BTreeSet<_>>();
    if targets.is_empty() {
        return true;
    }
    let Some(heads) = entry.seen() else {
        return false;
    };
    let Ok(before) = project.view_at_history(&modules::registry(), branch, heads, project.user())
    else {
        return false;
    };
    let mut lists = BTreeMap::new();
    let mut placements = BTreeMap::<DataId, Assembly>::new();
    for (data, tx) in transactions().filter(|(id, _)| targets.contains(id)) {
        let Some(assembly) = before.open_data_by_id::<AssemblyModule>(data) else {
            return false;
        };
        let assembly = assembly.persistent;
        let current = placements.get(&data).unwrap_or(assembly);
        let placed = |part: &Uuid| current.instance(*part).is_some();
        match tx {
            Tx::AddInstance(_) | Tx::RemoveInstance(_) => {
                // Removing a seed also removes its generated copies.
                placements
                    .entry(data)
                    .or_insert_with(|| assembly.clone())
                    .apply(tx.clone());
            }
            Tx::AddExplosion(e) => {
                if assembly.explosion(e.id).is_some()
                    || !(complete(e) || transition(&[], &e.steps, placed))
                    || lists.insert((data, e.id), e.steps.as_slice()).is_some()
                {
                    return false;
                }
            }
            Tx::EditExplosion { id, change } => {
                let Some(old) = lists
                    .get(&(data, *id))
                    .copied()
                    .or_else(|| assembly.explosion(*id).map(|e| e.steps.as_slice()))
                else {
                    return false;
                };
                // The live planner checks the whole saved motion before
                // any edit, including names and trails and unchanged steps.
                if !supported(current, *id, old) {
                    return false;
                }
                let next = match change {
                    Field::SetSteps(next) if transition(old, next, placed) => next.as_slice(),
                    Field::SetSteps(_) => return false,
                    Field::Rename(_) | Field::SetTrails(_) => old,
                };
                lists.insert((data, *id), next);
            }
            _ => {}
        }
    }
    // The last edit may remove a placement after its motion was added.
    // Check the final lists, so removing that step first remains valid.
    lists.iter().all(|(&(data, id), steps)| {
        placements
            .get(&data)
            .is_none_or(|a| supported(a, id, steps))
    })
}

fn movement(
    assembly: &Assembly,
    id: Uuid,
    instances: &[Target],
    translation: [f64; 3],
) -> Option<ExplodeStep> {
    let (direction, distance) = explosion_motion(translation)?;
    let mut parts = BTreeSet::new();
    for target in instances {
        let part = assembly.instance(target.id()?)?;
        if !parts.insert(part.id) {
            return None;
        }
    }
    Some(ExplodeStep {
        id,
        instances: parts,
        along: Along::of_assembly(direction),
        distance,
        evenly: false,
    })
}

fn expected(
    assembly: &Assembly,
    built: impl FnOnce() -> Option<Arc<BuiltAssembly>>,
    edit: &Edit,
    seed: Uuid,
) -> Option<Tx> {
    let id = match edit {
        Edit::SuggestExplosion { name } => {
            let suggested = suggested_explosion(assembly, &*built()?, name, seed);
            return (assembly.explosion(seed).is_none()
                && supported(assembly, seed, &suggested.steps))
            .then_some(Tx::AddExplosion(suggested));
        }
        Edit::CreateExplosion {
            name,
            instances,
            translation_mm,
        } => {
            if assembly.explosion(seed).is_some() {
                return None;
            }
            return Some(Tx::AddExplosion(Explosion {
                id: seed,
                name: name.trim().to_owned(),
                steps: vec![movement(
                    assembly,
                    first_explosion_step(seed),
                    instances,
                    *translation_mm,
                )?],
                trails: true,
            }));
        }
        Edit::AddStep { explosion, .. }
        | Edit::EditStep { explosion, .. }
        | Edit::RemoveStep { explosion, .. }
        | Edit::RenameExplosion { explosion, .. }
        | Edit::DuplicateExplosion { explosion }
        | Edit::ReorderStep { explosion, .. }
        | Edit::SetTrails { explosion, .. } => explosion.id()?,
        _ => return None,
    };
    let old = assembly.explosion(id)?;
    if !supported(assembly, old.id, &old.steps) {
        return None;
    }
    if matches!(edit, Edit::DuplicateExplosion { .. }) {
        let copy = duplicated_explosion(assembly, id, seed)?;
        return assembly
            .explosion(seed)
            .is_none()
            .then_some(Tx::AddExplosion(copy));
    }
    let change = match edit {
        Edit::RenameExplosion { name, .. } if name.trim() != old.name => {
            Field::Rename(name.trim().to_owned())
        }
        Edit::SetTrails { trails, .. } if *trails != old.trails => Field::SetTrails(*trails),
        Edit::AddStep {
            instances,
            translation_mm,
            ..
        } => {
            let mut steps = old.steps.clone();
            steps.push(movement(assembly, seed, instances, *translation_mm)?);
            Field::SetSteps(steps)
        }
        Edit::EditStep {
            step,
            instances,
            translation_mm,
            ..
        } => {
            let mut steps = old.steps.clone();
            let current = steps.iter_mut().find(|s| Some(s.id) == step.id())?;
            if current.evenly || current.along.of.is_some() {
                return None;
            }
            *current = movement(assembly, current.id, instances, *translation_mm)?;
            Field::SetSteps(steps)
        }
        Edit::ReorderStep { step, before, .. } => {
            let mut steps = old.steps.clone();
            let moved = steps.remove(steps.iter().position(|s| Some(s.id) == step.id())?);
            let at = match before {
                Some(before) => steps.iter().position(|s| Some(s.id) == before.id())?,
                None => steps.len(),
            };
            steps.insert(at, moved);
            Field::SetSteps(steps)
        }
        Edit::RemoveStep { step, .. } if old.steps.len() > 1 => {
            let mut steps = old.steps.clone();
            steps.remove(steps.iter().position(|s| Some(s.id) == step.id())?);
            Field::SetSteps(steps)
        }
        _ => return None,
    };
    if matches!(&change, Field::SetSteps(steps) if steps == &old.steps) {
        return None;
    }
    Some(Tx::EditExplosion { id, change })
}

pub(super) fn matches(
    view: &ProjectView,
    cache: &ModelCache,
    edit: &Edit,
    seed: Uuid,
    group: &[Change],
) -> bool {
    let [change] = group else { return false };
    let Some((id, tx)) = change.transaction::<AssemblyModule>() else {
        return false;
    };
    let Some(data) = view.open_data_by_id::<AssemblyModule>(id) else {
        return false;
    };
    let built = || build(cache, &Arc::new(view.clone()), id).ok();
    expected(data.persistent, built, edit, seed).as_ref() == Some(tx)
}

// An operation later in the same batch can remove a placement after the
// exploded view passed its own check. Check the delivered state as well.
pub(in super::super) fn check_final(
    view: &ProjectView,
    cache: &ModelCache,
    edits: &[Change],
    pending_removals: &BTreeSet<(DataId, Uuid)>,
) -> Result<(), Error> {
    let mut targets = edits
        .iter()
        .filter_map(Change::transaction::<AssemblyModule>)
        .filter_map(|(data, tx)| match tx {
            Tx::AddExplosion(e) => Some((data, e.id)),
            Tx::EditExplosion { id, .. } => Some((data, *id)),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    // Both set_explosion and edit_view can link a saved view without
    // writing the Assembly. Revert can also put back whole views or sheets.
    // Check only links the final Drawing still holds.
    for (data, tx) in edits
        .iter()
        .filter_map(Change::transaction::<DrawingModule>)
    {
        let drawing = view
            .open_data_by_id::<DrawingModule>(data)
            .ok_or(Error::Stale)?;
        let mut check = |id| {
            let Some((_, base)) = drawing.persistent.view(id) else {
                return;
            };
            if let Shows::Model {
                source,
                explosion: Some(id),
                ..
            } = base.shows
            {
                targets.insert((source, id));
            }
        };
        match tx {
            DrawingTx::EditView {
                id,
                change: ViewChange::SetExplosion(Some(_)),
            } => check(*id),
            DrawingTx::AddView { view, .. } => check(view.id),
            DrawingTx::AddSheet(sheet) => {
                for item in sheet.views() {
                    check(item.id);
                }
            }
            _ => {}
        }
    }
    if targets.is_empty() {
        return Ok(());
    }
    let view = Arc::new(view.clone());
    for (data, id) in targets {
        let model = cache.built(&view, data).map_err(|_| Error::Failed)?;
        let explosion = view
            .open_data_by_id::<AssemblyModule>(data)
            .and_then(|a| a.persistent.explosion(id))
            .ok_or(Error::Stale)?;
        design_tools::assembly_edit::validate_explosion(explosion, &model)?;
        // A pending Redo can remove the explosion itself or one of its
        // placements after the inverse restores a link to it.
        let removed = |id| pending_removals.contains(&(data, id));
        if removed(id)
            || explosion.steps.iter().any(|step| {
                step.instances
                    .iter()
                    .copied()
                    .chain(step.along.of)
                    .any(removed)
            })
        {
            return Err(Error::Stale);
        }
    }
    Ok(())
}
