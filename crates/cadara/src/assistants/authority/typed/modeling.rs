//! Reconstruct derived body identities and solver writes on the same intermediate
//! model. A step ID alone does not identify a piece or a sketch correction.
use super::{
    AssemblyModule, Change, Error, ModelCache, ModelingModule, Operation, Part, PartEdit,
    ProjectView, SketchEdit, Uuid,
};
use assembly_module::assembly::Instance;
use desktop_mcp::policy::{
    part_edit::{MAX_PATTERN_COUNT, MAX_SOLID_INPUTS},
    valid_distance_mm,
};
use modeling_module::{
    number::Input,
    operation::{
        extrude::ExtrudeMode,
        pattern::{Axis, AxisRef, Pattern, PatternSource},
        scale::ScaleCenter,
        sketch::{SketchChange as S, SketchPlane},
        ModelingChange, ModelingOperation as Feature,
    },
    persistent_data::Create,
};
use module::DataSection;
use project::DataId;
use std::{collections::BTreeSet, sync::Arc};

// Evaluate the actual proposed writes before rebuilding. A parameter or a
// change to the source of a pattern can amplify the copies of a placement
// even if the unmodified Part remains within bounds.
pub(super) fn check_budget(
    view: &ProjectView,
    primary: DataId,
    group: &[Change],
) -> Result<(), Error> {
    let before = view
        .open_data_by_id::<ModelingModule>(primary)
        .ok_or(Error::Denied)?
        .persistent;
    if !before
        .steps()
        .iter()
        .any(|s| matches!(s.operation, Feature::Pattern(_)))
        && !group.iter().any(|change| {
            matches!(
                change.transaction::<ModelingModule>(),
                Some((_, Part::Create(c))) if matches!(c.operation, Feature::Pattern(_))
            )
        })
    {
        return Ok(());
    }
    let mut after = before.clone();
    for change in group {
        let (_, tx) = change
            .transaction::<ModelingModule>()
            .ok_or(Error::Denied)?;
        after.apply(tx.clone());
    }
    design_tools::part_edit::check_placed_budget(view, primary, before, &after)?;
    Ok(())
}

// Undo can combine a source parameter from the old state with an override
// entered later, or an old override with a later source value. Neither state
// alone tells us how many copies this particular placement would need.
fn check_restored_placement(
    before: &ProjectView,
    current: &ProjectView,
    restored: &ProjectView,
    assembly: DataId,
    item: &Instance,
) -> Result<(), Error> {
    let source = item.source;
    let Some(next) = restored.open_data_by_id::<ModelingModule>(source) else {
        return Ok(());
    };
    let next = next.persistent;
    if !next
        .steps()
        .iter()
        .any(|s| !s.suppressed && matches!(s.operation, Feature::Pattern(_)))
    {
        return Ok(());
    }
    let placed = |view: &ProjectView| {
        view.open_data_by_id::<AssemblyModule>(assembly)?
            .persistent
            .instance(item.id)
            .filter(|i| i.source == source)
            .map(|i| i.overrides.clone())
    };
    let live = current
        .open_data_by_id::<ModelingModule>(source)
        .ok_or(Error::Stale)?
        .persistent;
    let overrides = placed(current).unwrap_or_default();
    if overrides == item.overrides && (overrides.is_empty() || live == next) {
        return Ok(());
    }
    let host = model_cache::outer_parameters(restored, source);
    // An exact restoration may bring back a large desktop pattern that was
    // already present. A newly combined set of parameters has to fit.
    if before
        .open_data_by_id::<ModelingModule>(source)
        .is_some_and(|p| p.persistent == next)
        && placed(before).as_ref() == Some(&item.overrides)
        && model_cache::outer_parameters(before, source) == host
    {
        return Ok(());
    }
    design_tools::part_edit::check_budget_with_host(
        &live.overridden(&overrides),
        &next.overridden(&item.overrides),
        &host,
    )?;
    Ok(())
}

pub(in super::super) fn check_restored_budget(
    before: &ProjectView,
    current: &ProjectView,
    restored: &ProjectView,
) -> Result<(), Error> {
    for data in restored.outdated_since(current) {
        if let Some(part) = restored.open_data_by_id::<ModelingModule>(data) {
            // A later dependent can be new since the original batch. Its
            // own parameter table is unchanged by undoing the source.
            if current
                .open_data_by_id::<ModelingModule>(data)
                .is_some_and(|p| p.persistent == part.persistent)
            {
                continue;
            }
            let original = before
                .open_data_by_id::<ModelingModule>(data)
                .ok_or(Error::Stale)?;
            if original.persistent != part.persistent {
                design_tools::part_edit::check_budget_with_host(
                    original.persistent,
                    part.persistent,
                    &model_cache::outer_parameters(restored, data),
                )?;
            }
        } else if let Some(assembly) = restored.open_data_by_id::<AssemblyModule>(data) {
            for item in assembly.persistent.instances() {
                check_restored_placement(before, current, restored, data, item)?;
            }
        }
    }
    Ok(())
}

fn pattern(id: Uuid, pattern: &Pattern) -> bool {
    let source = match pattern.source() {
        PatternSource::Bodies {
            bodies,
            new_body: true,
        } if bodies.len() == 1 => bodies[0].step,
        PatternSource::Features(steps) if steps.len() == 1 => steps[0],
        _ => return false,
    };
    if source.is_nil() || source == id {
        return false;
    }
    let world = |a: &Axis| matches!(a.reference, AxisRef::World(_)) && !a.flip && !a.oriented;
    match pattern {
        Pattern::Mirror { plane, .. } => matches!(plane, SketchPlane::World(_)),
        Pattern::Linear {
            direction,
            count,
            spacing,
            second,
            ..
        } => {
            second.is_none()
                && world(direction)
                && (2..=MAX_PATTERN_COUNT).contains(count)
                && valid_distance_mm(*spacing)
                && valid_distance_mm(*spacing * f64::from(*count - 1))
        }
        Pattern::Circular {
            axis, count, angle, ..
        } => {
            world(axis)
                && (2..=MAX_PATTERN_COUNT).contains(count)
                && (0.001_f64.to_radians()..=std::f64::consts::TAU).contains(angle)
        }
    }
}

fn distinct(step: Uuid, mut inputs: impl Iterator<Item = Uuid>) -> bool {
    let mut ids = BTreeSet::from([step, Uuid::nil()]);
    inputs.all(|id| ids.insert(id))
}

// History holds transactions without the original request. Recognize only the
// subset of these features that an assistant can append.
pub(super) fn solid(c: &Create) -> bool {
    if c.id.is_nil()
        || !c.joins_touching
        || c.before.is_some()
        || c.folder.is_some()
        || c.part_number == Some(0)
        || c.part_number.is_some() != matches!(c.operation, Feature::Loft(_) | Feature::Pattern(_))
    {
        return false;
    }
    match &c.operation {
        Feature::Pattern(p) => pattern(c.id, p),
        Feature::Loft(l) => {
            (2..=MAX_SOLID_INPUTS).contains(&l.sections.len())
                && distinct(c.id, l.sections.iter().copied())
                && l.owns_faces == (l.mode == ExtrudeMode::NewBody)
                && l.points.is_empty()
                && l.centerline.curves.is_empty()
                && !l.closed
                && l.start.is_free()
                && l.end.is_free()
                && l.makes_planes
                && l.follows_turns
        }
        Feature::Combine(b) => {
            b.target.is_some()
                && (1..=MAX_SOLID_INPUTS).contains(&b.tools.len())
                && distinct(c.id, b.target.iter().chain(&b.tools).map(|id| id.step))
                && b.gap.to_bits() == 0
        }
        Feature::Move(m) => {
            m.body
                .as_ref()
                .is_some_and(|id| !id.step.is_nil() && id.step != c.id)
                && m.align.is_none()
                // The exact pivot is derived from the selected body's bounds
                // by the plan below. History has no model for that step.
                && m.pivot.iter().all(|n| n.is_finite())
                && m.placement.rotation_deg.iter().all(|n| n.to_bits() == 0)
                && m.placement
                    .translation
                    .iter()
                    .all(|n| n.abs() <= 1_000_000.)
                && m.placement.translation.iter().any(|n| n.abs() >= 0.001)
        }
        Feature::Scale(s) => {
            (1..=MAX_SOLID_INPUTS).contains(&s.bodies.len())
                && distinct(c.id, s.bodies.iter().map(|id| id.step))
                && matches!(s.center, ScaleCenter::Bodies | ScaleCenter::Origin)
                && (0.001..=1000.).contains(&s.factor)
                && s.factor.to_bits() != 1f64.to_bits()
        }
        _ => false,
    }
}

fn sketch_write(edit: &SketchEdit, tx: &Part) -> bool {
    let (SketchEdit::RoundProfile { sketch, .. }
    | SketchEdit::SetCoordinate { sketch, .. }
    | SketchEdit::MovePoint { sketch, .. }
    | SketchEdit::ReleaseFix { sketch, .. }) = edit
    else {
        return false;
    };
    match tx {
        Part::SetExpression {
            step_id,
            input: Input::Dimension(_),
            ..
        } => {
            sketch.id() == Some(*step_id)
                && matches!(
                    edit,
                    SketchEdit::RoundProfile { .. } | SketchEdit::SetCoordinate { .. }
                )
        }
        Part::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } if sketch.id() == Some(*step_id) => {
            match change {
                // A solve can first follow the walked sketch, then move the
                // constrained geometry. The exact ordered changes are checked below.
                S::MovePoint { .. }
                | S::SetCircleRadius { .. }
                | S::SetPattern { .. }
                | S::SetConstraintValue { .. }
                | S::SettleCopies => true,
                S::AddPoint { .. } | S::AddEntity { .. } | S::AddConstraint { .. } => {
                    matches!(edit, SketchEdit::RoundProfile { .. })
                }
                S::SetAutomatic { .. } => matches!(
                    edit,
                    SketchEdit::RoundProfile { .. } | SketchEdit::SetCoordinate { .. }
                ),
                S::SetConstraint { id, .. } => {
                    matches!(edit, SketchEdit::SetCoordinate { constraint, .. }
                    if constraint.id() == Some(*id))
                }
                S::SetPointFixed { id, fixed: false } => {
                    matches!(edit, SketchEdit::ReleaseFix { geometry, .. }
                    if geometry.id() == Some(*id))
                }
                S::DeleteConstraint { .. } => matches!(edit, SketchEdit::ReleaseFix { .. }),
                _ => false,
            }
        }
        _ => false,
    }
}

pub(super) fn matches(
    view: &ProjectView,
    cache: &ModelCache,
    primary: DataId,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
) -> bool {
    let Some(part) = view.open_data_by_id::<ModelingModule>(primary) else {
        return false;
    };
    let Ok(model) = cache.built(&Arc::new(view.clone()), primary) else {
        return false;
    };
    let expected = match op {
        // Even editing a single number of a pattern writes back its entire
        // definition, including the source, axis and optional second row.
        Operation::PartEdit {
            edit: edit @ (PartEdit::Number { .. } | PartEdit::Expression { .. }),
            ..
        } => {
            if !group.iter().all(|c| super::matches_operation(op, seed, c)) {
                return false;
            }
            design_tools::part_edit::plan(part.persistent, &model, edit, seed)
        }
        Operation::PartEdit { edit, .. } => {
            let [change] = group else { return false };
            let Some((_, Part::Create(c))) = change.transaction::<ModelingModule>() else {
                return false;
            };
            if !solid(c)
                || !matches!(
                    (edit, &c.operation),
                    (PartEdit::Loft { .. }, Feature::Loft(_))
                        | (PartEdit::Combine { .. }, Feature::Combine(_))
                        | (PartEdit::Move { .. }, Feature::Move(_))
                        | (PartEdit::Scale { .. }, Feature::Scale(_))
                        | (
                            PartEdit::Mirror { .. },
                            Feature::Pattern(Pattern::Mirror { .. })
                        )
                        | (
                            PartEdit::LinearPattern { .. },
                            Feature::Pattern(Pattern::Linear { .. })
                        )
                        | (
                            PartEdit::CircularPattern { .. },
                            Feature::Pattern(Pattern::Circular { .. })
                        )
                )
            {
                return false;
            }
            design_tools::part_edit::plan(part.persistent, &model, edit, seed)
        }
        Operation::SketchEdit { edit, .. } => {
            if !group.iter().all(|change| {
                change
                    .transaction::<ModelingModule>()
                    .is_some_and(|(_, tx)| sketch_write(edit, tx))
            }) {
                return false;
            }
            design_tools::sketch_edit::plan(part.persistent, &model, edit, seed)
        }
        _ => return false,
    };
    expected.is_ok_and(|(writes, id, _)| {
        super::super::aliases::output_id(op, seed) == Some(id)
            && group
                .iter()
                .map(Change::transaction::<ModelingModule>)
                .eq(writes.iter().map(|tx| Some((primary, tx))))
    })
}
