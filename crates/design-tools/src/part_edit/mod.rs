//! Prepare Part operations with the desktop tool's own private draft.
mod combine_changes;
pub(crate) mod field;
mod parameters;
mod pattern_changes;
mod patterns;
mod placements;
mod profile_cuts;
pub(crate) mod profiles;
mod selected;
mod solids;
mod sweep;
pub(crate) use combine_changes::missing_cutters;
pub use pattern_changes::check_source_regions;
pub(crate) use pattern_changes::missing_copies;
pub use patterns::check_result;
pub use placements::{
    check_budget, check_budget_with_host, check_placed_budget, check_sweep_profiles_for,
    needs_placement_check,
};
pub use profile_cuts::check_profile_result;
pub(crate) use profile_cuts::missing_regions;
pub use selected::{check_region_picks, plan_selected};
pub use sweep::check_sweep_result;

use super::wire::{
    part_edit::{self as wire, Edit, Field, Mode},
    sketch_edit::Target,
};
use modeling_module::{
    expression::{Expression, Units},
    number::{Input, Number, Unit},
    operation::{
        extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection},
        hole::Hole,
        pattern::{AxisRef, WorldAxis},
        revolve::Revolve,
        sketch::{Point2D, Sketch},
    },
    persistent_data::{BuiltModel, Delete, Rename, Reorder},
};
use serde_json::{json, Value};

use crate::PlanError as Error;
use modeling_module::{
    operation::ModelingOperation,
    persistent_data::{ModelingTransaction as Tx, PersistentData, Step},
    session_data::SessionData,
    tool::{revolve, StepDialog, StepTool},
};
use module::{tool::Write, DataSection};
use uuid::Uuid;

pub(super) fn step(part: &PersistentData, id: Uuid) -> Result<&Step, Error> {
    let mut matched = part.steps().iter().filter(|s| s.id == id);
    let s = matched.next().ok_or(Error::Stale)?;
    if matched.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(s)
}

pub(super) fn create(
    part: &PersistentData,
    id: Uuid,
    name: &str,
    operation: ModelingOperation,
) -> Result<Vec<Tx>, Error> {
    if part
        .steps()
        .iter()
        .any(|s| s.id == id || s.part_number == Some(u32::MAX))
    {
        return Err(Error::Invalid);
    }
    let mut session = SessionData::default();
    let number = StepTool::new(part, &session).part_number(
        &operation,
        None,
        part.steps().iter().filter_map(|s| s.part_number),
    );
    let draft = StepTool::new_draft(id, name.to_owned(), operation, None, number);
    for write in StepTool::open(draft) {
        let Write::Session(change) = write else {
            return Err(Error::Failed);
        };
        session.apply(change);
    }
    let tool = StepTool::new(part, &session);
    if tool.refusal(&StepDialog::default()).is_some() {
        return Err(Error::Invalid);
    }
    let writes: Vec<_> = tool
        .accept()
        .into_iter()
        .filter_map(|w| match w {
            Write::Persistent(tx) => Some(tx),
            Write::Session(_) => None,
        })
        .collect();
    if !matches!(&writes[..],[Tx::Create(created)] if created.id==id) {
        return Err(Error::Failed);
    }
    Ok(writes)
}

fn problem(message: &'static str) -> Error {
    Error::Design(message.into())
}
fn id(t: &Target) -> Result<Uuid, Error> {
    t.id().ok_or(Error::Invalid)
}

const fn mode(choice: Mode) -> ExtrudeMode {
    match choice {
        Mode::Add => ExtrudeMode::Add,
        Mode::Subtract => ExtrudeMode::Subtract,
        Mode::NewBody => ExtrudeMode::NewBody,
    }
}

/// The batch field and unit for a numeric input shown by Part inspection.
#[must_use]
pub fn input_field(number: Number) -> Option<(Field, wire::Unit)> {
    Field::ALL
        .iter()
        .copied()
        .find(|&field| field::number(field) == number)
        .map(|field| (field, unit(number)))
}

const fn unit(number: Number) -> wire::Unit {
    match number.unit() {
        Unit::Degree => wire::Unit::Deg,
        Unit::Millimeter => wire::Unit::Mm,
        Unit::Factor => wire::Unit::Scalar,
        Unit::Count => wire::Unit::Count,
        Unit::Turns => wire::Unit::Turns,
        Unit::Percent => wire::Unit::Percent,
    }
}

const fn whole(model: &BuiltModel) -> Result<(), Error> {
    if !model.errors.is_empty()
        || !model.lost_picks.is_empty()
        || !model.occurrences.is_empty()
        || model.preview.is_some()
        || model.unpreviewed_bodies.is_some()
    {
        return Err(Error::Failed);
    }
    Ok(())
}

fn profile<'a>(
    part: &PersistentData,
    model: &'a BuiltModel,
    target: &Target,
) -> Result<&'a (Uuid, Sketch), Error> {
    let id = id(target)?;
    let s = step(part, id)?;
    if s.suppressed || !matches!(s.operation, ModelingOperation::Sketch(_)) {
        return Err(Error::Invalid);
    }
    let mut sketches = model.sketches.iter().filter(|(i, _)| *i == id);
    let sketch = sketches.next().ok_or(Error::Invalid)?;
    if sketches.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(sketch)
}

fn feature(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
    regions: RegionSelection,
) -> Result<Vec<Tx>, Error> {
    let (name, op) = match edit {
        Edit::Extrude {
            name,
            sketch,
            mode: choice,
            depth_mm,
            symmetric,
            taper_deg,
            ..
        } => {
            let mode = mode(*choice);
            let depth = *depth_mm;
            let extent = if *symmetric {
                ExtrudeExtent::Symmetric { depth }
            } else {
                ExtrudeExtent::Blind { depth }
            };
            let extrude = Extrude {
                sketch_id: profile(part, model, sketch)?.0,
                regions,
                extent,
                picked_mode: Some(mode),
                owns_faces: mode == ExtrudeMode::NewBody,
                taper: taper_deg.to_radians(),
                ..Extrude::default()
            };
            (name, ModelingOperation::Extrude(extrude))
        }
        Edit::Revolve {
            name,
            sketch,
            mode: choice,
            axis,
            angle_deg,
            symmetric,
            ..
        } => {
            let mode = mode(*choice);
            let axis = AxisRef::World(match axis {
                wire::Axis::X => WorldAxis::X,
                wire::Axis::Y => WorldAxis::Y,
                wire::Axis::Z => WorldAxis::Z,
            });
            let mut revolve = Revolve {
                angle: angle_deg.to_radians(),
                ..Revolve::default()
            };
            revolve::take_regions(&mut revolve, profile(part, model, sketch)?.0, regions);
            revolve::take_axis(&mut revolve, axis, model);
            revolve::set_mode(&mut revolve, mode, mode == ExtrudeMode::NewBody);
            if *symmetric {
                revolve::set_extent(&mut revolve, revolve::ExtentKind::Symmetric);
            }
            (name, ModelingOperation::Revolve(revolve))
        }
        Edit::ThroughHole {
            name,
            plane,
            centers_mm,
            diameter_mm,
        } => {
            if model.body_count() == 0 {
                return Err(Error::Invalid);
            }
            let mut hole = Hole::new(*diameter_mm);
            hole.plane = super::sketch_edit::base(*plane);
            hole.centers = centers_mm
                .iter()
                .map(|[x, y]| Point2D::new(*x, *y))
                .collect();
            hole.extent = ExtrudeExtent::ThroughAll;
            // Through the entire part in both directions from the world plane.
            hole.drill = None;
            (name, ModelingOperation::Hole(hole))
        }
        _ => return Err(Error::Invalid),
    };
    create_feature(part, seed, name, op)
}

fn create_feature(
    part: &PersistentData,
    seed: Uuid,
    name: &str,
    op: ModelingOperation,
) -> Result<Vec<Tx>, Error> {
    for n in Number::of(&op) {
        let value = n.get(&op).ok_or(Error::Invalid)?;
        if n.refusal(&op, value).is_some() {
            return Err(problem(texts::untranslated(
                "This feature has an out of range input.",
            )));
        }
    }
    create(part, seed, name, op)
}

fn numeric(
    part: &PersistentData,
    target: &Target,
    input: Field,
    expected: wire::Unit,
    edit: &Edit,
) -> Result<(Uuid, Vec<Tx>), Error> {
    let s = step(part, id(target)?)?;
    let n = field::number(input);
    if s.suppressed || unit(n) != expected || !Number::of(&s.operation).contains(&n) {
        return Err(Error::Invalid);
    }
    let mut session = SessionData::default();
    for write in StepTool::open(StepTool::edit_draft(s.clone())) {
        let Write::Session(change) = write else {
            return Err(Error::Failed);
        };
        session.apply(change);
    }
    let tool = StepTool::new(part, &session).with_units(Units::default());
    let (text, expression) = match edit {
        Edit::Expression { expression, .. } => (
            expression.clone(),
            Some(Expression::new(expression.clone(), Units::default())),
        ),
        Edit::Number {
            value,
            replace_expression,
            ..
        } => {
            if s.formula(&Input::Number(n)).is_some() && !replace_expression {
                return Err(problem(texts::untranslated(
                    "Replace the formula explicitly or edit its parameter.",
                )));
            }
            (value.to_string(), None)
        }
        _ => return Err(Error::Invalid),
    };
    let value = tool.evaluate(n, &text, &[]).map_err(|_| {
        problem(texts::untranslated(
            "Check the field range, expression and units.",
        ))
    })?;
    let operation = tool.with_number(n, value).ok_or(Error::Invalid)?;
    let mut edits = tool.edits(&operation);
    if expression.is_some() || s.formula(&Input::Number(n)).is_some() {
        edits.push(Tx::SetExpression {
            step_id: s.id,
            input: Input::Number(n),
            expression,
            settled: None,
        });
    }
    let mut dialog = StepDialog::default();
    for write in StepTool::edit(&mut dialog.batch, None, edits, false) {
        let Write::Session(change) = write else {
            return Err(Error::Failed);
        };
        session.apply(change);
    }
    let tool = StepTool::new(part, &session);
    if tool.refusal(&dialog).is_some() {
        return Err(Error::Invalid);
    }
    let writes: Vec<_> = tool
        .accept()
        .into_iter()
        .filter_map(|w| match w {
            Write::Persistent(tx) => Some(tx),
            Write::Session(_) => None,
        })
        .collect();
    let mut next = part.clone();
    for tx in &writes {
        next.apply(tx.clone());
    }
    let resolved = next
        .resolve(step(&next, s.id)?, &[])
        .map_err(|_| Error::Invalid)?;
    let actual = n.get(&resolved.operation).ok_or(Error::Invalid)?;
    if (actual - value).abs() > 1e-9 * value.abs().max(1.) || !actual.is_finite() {
        return Err(Error::Invalid);
    }
    Ok((s.id, writes))
}

#[allow(clippy::too_many_lines, reason = "one arm per tree edit")]
fn tree(part: &PersistentData, edit: &Edit, seed: Uuid) -> Result<(Uuid, Tx), Error> {
    let position = |id| {
        part.steps()
            .iter()
            .position(|s| s.id == id)
            .ok_or(Error::Stale)
    };
    let get = |target| step(part, id(target)?);
    match edit {
        Edit::Rename { step: target, name } => {
            let id = get(target)?.id;
            Ok((
                id,
                Tx::Rename(Rename {
                    id,
                    new_name: name.clone(),
                }),
            ))
        }
        Edit::Suppress {
            step: target,
            suppressed,
        } => {
            let step_id = get(target)?.id;
            Ok((
                step_id,
                Tx::Suppress {
                    step_id,
                    suppressed: *suppressed,
                },
            ))
        }
        Edit::Remove { step: target } => {
            let s = get(target)?;
            Ok((
                s.id,
                Tx::Delete(Delete {
                    id: s.id,
                    name: s.name.clone(),
                }),
            ))
        }
        Edit::Reorder {
            step: target,
            before,
        } => {
            let step_id = get(target)?.id;
            let from = position(step_id)?;
            let before = before.as_ref().map(get).transpose()?.map(|s| s.id);
            let to = before
                .map(position)
                .transpose()?
                .unwrap_or_else(|| part.steps().len());
            if from == to || part.order_blocker(from..from + 1, to).is_some() {
                return Err(problem(texts::untranslated(
                    "A feature must follow the steps it uses.",
                )));
            }
            Ok((
                step_id,
                Tx::Reorder(Reorder {
                    id: step_id,
                    before,
                    folder: part.folder_around(to, to).map(|f| f.id),
                }),
            ))
        }
        Edit::Group { steps, name } => {
            let steps = steps
                .iter()
                .map(|t| Ok(get(t)?.id))
                .collect::<Result<Vec<_>, Error>>()?;
            let first = position(*steps.first().ok_or(Error::Invalid)?)?;
            if part.folder(seed).is_some()
                || steps
                    .iter()
                    .enumerate()
                    .any(|(i, s)| position(*s) != Ok(first + i) || part.folder_of(*s).is_some())
            {
                return Err(Error::Invalid);
            }
            Ok((
                seed,
                Tx::Group {
                    id: seed,
                    name: name.clone(),
                    steps,
                },
            ))
        }
        Edit::Ungroup { folder } => {
            let id = id(folder)?;
            Ok((
                id,
                Tx::Ungroup {
                    id,
                    name: part.folder(id).ok_or(Error::Stale)?.name.clone(),
                },
            ))
        }
        Edit::RenameFolder { folder, name } => {
            let id = id(folder)?;
            part.folder(id).ok_or(Error::Stale)?;
            Ok((
                id,
                Tx::RenameFolder {
                    id,
                    new_name: name.clone(),
                },
            ))
        }
        _ => Err(Error::Invalid),
    }
}

/// The batch executor validates the final rebuilt Part and all its dependents.
///
/// # Errors
/// Reject stale or ambiguous targets, malformed units, invalid changes and no-ops.
pub fn plan(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.selections().is_empty() {
        return Err(Error::Invalid);
    }
    plan_with_regions(part, model, edit, seed, RegionSelection::All)
}

fn plan_with_regions(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
    regions: RegionSelection,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if seed.is_nil() || !edit.valid() {
        return Err(Error::Invalid);
    }
    let (id, writes) = match edit {
        Edit::Extrude { .. } | Edit::Revolve { .. } | Edit::ThroughHole { .. } => {
            (seed, feature(part, model, edit, seed, regions)?)
        }
        Edit::Sweep { .. } => (seed, sweep::create(part, model, edit, seed)?),
        Edit::LinearPattern { .. } | Edit::CircularPattern { .. } | Edit::Mirror { .. } => {
            (seed, patterns::create(part, model, edit, seed)?)
        }
        Edit::Loft { .. } | Edit::Combine { .. } | Edit::Move { .. } | Edit::Scale { .. } => {
            (seed, solids::create(part, model, edit, seed)?)
        }
        Edit::Number {
            step, field, unit, ..
        }
        | Edit::Expression {
            step, field, unit, ..
        } => numeric(part, step, *field, *unit, edit)?,
        Edit::AddParameter { .. }
        | Edit::EditParameter { .. }
        | Edit::RenameParameter { .. }
        | Edit::RemoveParameter { .. } => parameters::edit(part, edit, seed)?,
        _ => {
            let (id, tx) = tree(part, edit, seed)?;
            (id, vec![tx])
        }
    };
    let mut next = part.clone();
    for tx in &writes {
        next.apply(tx.clone());
    }
    placements::check(part, &next, &[], Some(model))?;
    if next == *part {
        return Err(Error::Invalid);
    }
    Ok((writes, id, json!({"object":id})))
}
