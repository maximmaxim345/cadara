//! Prepare Part operations with the desktop tool's own private draft.
mod bodies;
mod coils;
mod combine_changes;
mod datum;
mod dialog;
mod faces;
pub(crate) mod field;
mod flat;
mod forms;
mod holes;
mod image;
mod materials;
mod names;
mod outcome;
mod parameters;
mod pattern_changes;
mod patterns;
mod placements;
mod profile_cuts;
pub(crate) mod profiles;
mod selected;
mod sheets;
mod solids;
mod sweep;
pub(crate) use combine_changes::missing_cutters;
pub(crate) use image::written as image_numbers;
pub use materials::{material_values, plan_library, LibraryPlan, MAX_MATERIALS};
pub use names::{named, Names};
pub use outcome::{complaint, without_effect};
pub(crate) use parameters::{check_values, quantity};
pub use pattern_changes::check_source_regions;
pub(crate) use pattern_changes::{missing_copies, Inputs};
pub use patterns::check_result;
pub use placements::{
    check_budget, check_budget_with_host, check_placed_budget, check_sweep_profiles_for,
    needs_check, needs_placement_check,
};
pub use profile_cuts::check_profile_result;
pub(crate) use profile_cuts::missing_regions;
pub(crate) use selected::picked;
pub use selected::{check_region_picks, plan_in, plan_selected};
pub(crate) use solids::moved_steps;
pub use sweep::check_sweep_result;

use crate::input;
pub(crate) use dialog::datum_plane;
use dialog::{New, Picks};

use super::wire::{
    part_edit::{self as wire, Edit, Field, Mode},
    sketch_edit::Target,
};
use modeling_module::{
    expression::{AngleUnit, Expression, LengthUnit, Parameter, Units},
    inputs::{NoProject, ProjectInputs},
    number::{Input, Number, Unit},
    operation::{
        extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection},
        hole::Hole,
        pattern::AxisRef,
        revolve::Revolve,
        sketch::{Point2D, Sketch},
    },
    persistent_data::{BuiltModel, NextSide},
};
use serde_json::{json, Value};

use crate::{formula, PlanError as Error};
use modeling_module::{
    operation::ModelingOperation,
    persistent_data::{ModelingTransaction as Tx, PersistentData, Step},
    session_data::SessionData,
    tool::{
        expressions, extrude,
        folders::{self, MoveRefusal, RowMove},
        hole,
        inputs::StepSwitch,
        kind::Kind,
        revolve, steps, units, StepDialog, StepTool, Writes,
    },
};
use module::{tool::Write, DataSection};
use texts::untranslated;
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
    accept(part, &draft(part, id, name, operation)?, id, None)
}

/// The session with the dialog of a new `operation` open.
fn draft(
    part: &PersistentData,
    id: Uuid,
    name: &str,
    operation: ModelingOperation,
) -> Result<SessionData, Error> {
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
    apply(&mut session, StepTool::open(draft))?;
    Ok(session)
}

/// Accepts the new step `id` open in `session`, which `landed` on that side as a To next extrude.
fn accept(
    part: &PersistentData,
    session: &SessionData,
    id: Uuid,
    landed: Option<NextSide>,
) -> Result<Vec<Tx>, Error> {
    let tool = StepTool::new(part, session);
    if let Some(refusal) = tool.refusal(&StepDialog::default()) {
        return Err(Error::Input(refusal.into_owned()));
    }
    let writes = tool.accept_landed(landed).into_persistent();
    if !matches!(&writes[..],[Tx::Create(created)] if created.id==id) {
        return Err(Error::Failed);
    }
    Ok(writes)
}

/// Why a command that types a formula an input holds already is refused.
pub(super) const STORED: &str =
    texts::untranslated("This expression is stored already. Nothing was changed.");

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

/// The units a command names.
pub(crate) const fn shown_units(length: wire::LengthUnit, angle: wire::AngleUnit) -> Units {
    Units {
        length: match length {
            wire::LengthUnit::Mm => LengthUnit::Millimeter,
            wire::LengthUnit::Cm => LengthUnit::Centimeter,
            wire::LengthUnit::M => LengthUnit::Meter,
            wire::LengthUnit::In => LengthUnit::Inch,
        },
        angle: match angle {
            wire::AngleUnit::Deg => AngleUnit::Degree,
            wire::AngleUnit::Rad => AngleUnit::Radian,
        },
    }
}

/// The units a Part shows its numbers in, as a command names them.
#[must_use]
pub fn units_report(units: Units) -> Value {
    json!({"length":units.suffix(Unit::Millimeter),"angle":units.suffix(Unit::Degree)})
}

/// Like [`whole`], but names the step of `part` that fails and says why.
fn whole_part(part: &PersistentData, model: &BuiltModel) -> Result<(), Error> {
    whole(model).map_err(|error| {
        model.errors.first().map_or(error, |failed| {
            Error::Design(named(part, failed.step, &failed.error.to_string()))
        })
    })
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
    if !matches!(s.operation, ModelingOperation::Sketch(_)) {
        return Err(input(untranslated("This field takes a sketch step, and the step given is none. List the sketches with inspect steps.")));
    }
    if s.suppressed {
        return Err(input(untranslated(
            "The sketch is suppressed. Turn it on with suppress before using it.",
        )));
    }
    let mut sketches = model.sketches.iter().filter(|(i, _)| *i == id);
    let sketch = sketches.next().ok_or_else(|| {
        input(untranslated(
            "The sketch has no result in the finished Part. Read it with inspect issues first.",
        ))
    })?;
    if sketches.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(sketch)
}

fn feature(new: New, edit: &Edit, regions: RegionSelection) -> Result<Vec<Tx>, Error> {
    let New { part, model, .. } = new;
    let (name, op) = match edit {
        Edit::Extrude {
            name,
            sketch,
            mode: choice,
            depth_mm,
            symmetric,
            taper_deg,
            end,
            ..
        } => {
            if end.is_some() && (*symmetric || *taper_deg != 0.) {
                return Err(problem(texts::untranslated(
                    "An Extrude with an end goes one way without taper. Leave out symmetric and taper_deg, or give depth_mm in place of end.",
                )));
            }
            let mode = mode(*choice);
            let mut extrude = Extrude {
                taper: taper_deg.to_radians(),
                ..Extrude::default()
            };
            extrude::take_regions(&mut extrude, profile(part, model, sketch)?.0, regions);
            match (*depth_mm, end) {
                (Some(depth), None) if *symmetric => {
                    extrude.set_extent(ExtrudeExtent::Symmetric { depth });
                }
                (Some(depth), None) => extrude.set_extent(ExtrudeExtent::Blind { depth }),
                (None, Some(end)) => end_extrude(new, &mut extrude, end)?,
                _ => return Err(Error::Invalid),
            }
            extrude.set_mode(mode, mode == ExtrudeMode::NewBody);
            if extrude.extent.ends_on_next() {
                return to_next(new, name, extrude);
            }
            (name, ModelingOperation::Extrude(extrude))
        }
        Edit::Revolve {
            name,
            sketch,
            mode: choice,
            axis,
            angle_deg,
            symmetric,
            around,
            second_angle_deg,
            ..
        } => {
            let mode = mode(*choice);
            let mut revolve = Revolve {
                angle: angle_deg.to_radians(),
                ..Revolve::default()
            };
            revolve::take_regions(&mut revolve, profile(part, model, sketch)?.0, regions);
            let axis = match (axis, around) {
                (Some(axis), None) => Some(AxisRef::World(patterns::axis(*axis))),
                (None, Some(around)) => new.axis(around)?,
                _ => return Err(Error::Invalid),
            };
            let Some(axis) = axis else {
                return Err(Error::Design(revolve::RevolveInput::Axis.hint().to_owned()));
            };
            revolve::take_axis(&mut revolve, axis, model);
            revolve.set_mode(mode, mode == ExtrudeMode::NewBody);
            if *symmetric {
                revolve::set_extent(&mut revolve, revolve::ExtentKind::Symmetric);
            }
            let mut operation = ModelingOperation::Revolve(revolve);
            if let Some(angle) = second_angle_deg {
                let two = revolve::RevolveSwitch::Extent(revolve::ExtentKind::TwoSides);
                StepSwitch::Revolve(two).set(&mut operation);
                Number::SecondAngle.set(&mut operation, *angle);
            }
            (name, operation)
        }
        Edit::ThroughHole {
            name,
            plane,
            centers_mm,
            diameter_mm,
        } => {
            if model.body_count() == 0 {
                return Err(input(untranslated(
                    "The Part has no body to drill yet. Make one with extrude first.",
                )));
            }
            let centers = centers_mm.iter().map(|[x, y]| Point2D::new(*x, *y));
            let mut hole = Hole::new(*diameter_mm);
            hole::drill_through(
                &mut hole,
                super::sketch_edit::base(*plane),
                centers.collect(),
            );
            (name, ModelingOperation::Hole(hole))
        }
        _ => return Err(Error::Invalid),
    };
    create_feature(part, new.id, name, op)
}

/// Ends `extrude` at `end` in place of a depth.
fn end_extrude(new: New, extrude: &mut Extrude, end: &wire::ExtrudeEnd) -> Result<(), Error> {
    match end {
        wire::ExtrudeEnd::Through {} => extrude.set_extent(ExtrudeExtent::ThroughAll),
        wire::ExtrudeEnd::Next { flip } => extrude.set_extent(ExtrudeExtent::to_next(*flip)),
        wire::ExtrudeEnd::Face { face } => {
            extrude::end_on_face(extrude, new.picks.shape(face)?);
        }
        wire::ExtrudeEnd::Datum { step } => {
            let datum = id(step)?;
            new.datum(datum)?;
            extrude::end_on_datum(extrude, datum);
        }
    }
    Ok(())
}

/// Like Accept of the dialog, which waits for the build that says which side the step takes.
fn to_next(new: New, name: &str, extrude: Extrude) -> Result<Vec<Tx>, Error> {
    let operation = ModelingOperation::Extrude(extrude);
    let session = draft(new.part, new.id, name, operation)?;
    let shown = session.shown().draft.ok_or(Error::Failed)?;
    let built = new.part.build_drafted(shown, new.inputs, None);
    accept(new.part, &session, new.id, built.next_side(new.id))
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
            return Err(problem(untranslated(
                "This feature has an out of range input.",
            )));
        }
    }
    create(part, seed, name, op)
}

/// The number fields a step has, with the unit each takes.
fn taken_fields(operation: &ModelingOperation) -> String {
    let fields: Vec<String> = Number::of(operation)
        .into_iter()
        .filter_map(input_field)
        .map(|(field, unit)| {
            // As the commands write them.
            let [field, unit] = [json!(field), json!(unit)];
            let name = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            format!("{} {}", name(&field), name(&unit))
        })
        .collect();
    if fields.is_empty() {
        return untranslated("This step has no number to change.").to_owned();
    }
    format!(
        "{} {}.",
        untranslated("This step has no such field in that unit. It takes"),
        fields.join(", ")
    )
}

/// The saved step `s` in its open dialog.
fn opened(s: &Step) -> Result<SessionData, Error> {
    let mut session = SessionData::default();
    apply(
        &mut session,
        StepTool::open(StepTool::edit_draft(s.clone())),
    )?;
    Ok(session)
}

fn apply(session: &mut SessionData, writes: Writes) -> Result<(), Error> {
    for write in writes {
        let Write::Session(change) = write else {
            return Err(Error::Failed);
        };
        session.apply(change);
    }
    Ok(())
}

/// Makes `edits` in the open dialog and accepts it.
fn accepted(
    part: &PersistentData,
    session: &mut SessionData,
    edits: Vec<Tx>,
) -> Result<Vec<Tx>, Error> {
    let mut dialog = StepDialog::default();
    apply(
        session,
        StepTool::edit(&mut dialog.batch, None, edits, false),
    )?;
    let tool = StepTool::new(part, session);
    if let Some(refusal) = tool.refusal(&dialog) {
        return Err(Error::Input(refusal.into_owned()));
    }
    Ok(tool.accept().into_persistent())
}

fn numeric(
    (part, outer): (&PersistentData, &[Parameter]),
    target: &Target,
    input: Field,
    expected: wire::Unit,
    edit: &Edit,
) -> Result<(Uuid, Vec<Tx>), Error> {
    let s = step(part, id(target)?)?;
    let n = field::number(input);
    if s.suppressed {
        return Err(Error::Input(
            untranslated(
                "This step is suppressed. Turn it on with suppress before changing its numbers.",
            )
            .to_owned(),
        ));
    }
    if unit(n) != expected || !Number::of(&s.operation).contains(&n) {
        return Err(Error::Input(taken_fields(&s.operation)));
    }
    let mut session = opened(s)?;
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
                return Err(problem(untranslated(
                    "Replace the formula explicitly or edit its parameter.",
                )));
            }
            (value.to_string(), None)
        }
        _ => return Err(Error::Invalid),
    };
    if expression.is_some()
        && tool.holds_expression(s.id, Input::Number(n), expression.as_ref(), outer)
    {
        return Err(Error::Unchanged(STORED));
    }
    let value = tool.evaluate(n, &text, outer).map_err(|hint| {
        let parameters = part.parameters().scoped(outer);
        let error = expression.as_ref().and_then(|expression| {
            let error = expression.evaluate(n.unit(), &parameters).err()?;
            Some((expression, error))
        });
        Error::Design(error.map_or(hint, |(expression, error)| {
            formula::refusal(expression, Some(n.unit()), &parameters, &parameters, &error)
        }))
    })?;
    let operation = tool.with_number(n, value).ok_or(Error::Invalid)?;
    let mut edits = tool.edits(&operation);
    if expression.is_some() || s.formula(&Input::Number(n)).is_some() {
        edits.push(expressions::set(s.id, Input::Number(n), expression));
    }
    let writes = accepted(part, &mut session, edits)?;
    let mut next = part.clone();
    for tx in &writes {
        next.apply(tx.clone());
    }
    let resolved = next
        .resolve(step(&next, s.id)?, outer)
        .map_err(|_| Error::Invalid)?;
    let actual = n.get(&resolved.operation).ok_or(Error::Invalid)?;
    if (actual - value).abs() > 1e-9 * value.abs().max(1.) || !actual.is_finite() {
        return Err(Error::Invalid);
    }
    Ok((s.id, writes))
}

/// Why a row of the Design tree cannot go where a command puts it.
const ORDER: &str = texts::untranslated("A feature must follow the steps it uses.");

fn move_row(part: &PersistentData, moved: RowMove) -> Result<Writes, Error> {
    folders::move_row(part, &SessionData::default(), moved).map_err(|refusal| {
        problem(match refusal {
            MoveRefusal::Uses { .. } => ORDER,
            MoveRefusal::FolderInFolder => texts::untranslated(
                "A folder cannot go into another folder. Name its first step or one outside of it.",
            ),
        })
    })
}

/// Moves the whole `folder` to the place `to`, that of a step it goes `before` or the end.
fn move_folder(
    part: &PersistentData,
    folder: Uuid,
    to: usize,
    before: bool,
) -> Result<Writes, Error> {
    let held = folders::row_places(part, folder).ok_or(Error::Stale)?;
    if before && held.contains(&to) {
        return Err(problem(untranslated(
            "A folder cannot go before one of its own steps.",
        )));
    }
    let moved = RowMove {
        row: folder,
        to,
        folder: part.folder_around(to, to).map(|f| f.id),
    };
    let writes = move_row(part, moved)?;
    if writes.iter().next().is_none() {
        return Err(Error::Unchanged(untranslated(
            "The folder is there already.",
        )));
    }
    Ok(writes)
}

/// One edit of the Design tree through the tools the Part workspace calls. What a command asks for
/// besides is narrower: it names each step it groups, none of them in a folder, and never puts a
/// step before itself. Names are written as given, since the receipt of a command repeats them.
fn tree(part: &PersistentData, edit: &Edit, seed: Uuid) -> Result<(Uuid, Vec<Tx>), Error> {
    let position = |id| {
        part.steps()
            .iter()
            .position(|s| s.id == id)
            .ok_or(Error::Stale)
    };
    let get = |target| Ok::<_, Error>(step(part, id(target)?)?.id);
    let (id, writes) = match edit {
        Edit::Rename { step, name } => {
            let id = get(step)?;
            (id, steps::rename(part, id, name).map_err(|_| Error::Stale)?)
        }
        Edit::Suppress { step, suppressed } => {
            let id = get(step)?;
            (id, steps::suppress(part, &[id], *suppressed))
        }
        Edit::Remove { step } => {
            let id = get(step)?;
            (id, steps::delete(part, &SessionData::default(), &[id]))
        }
        Edit::Reorder { step, before } => {
            let id = get(step)?;
            let to = match before {
                Some(before) => position(get(before)?)?,
                None => part.steps().len(),
            };
            if position(id)? == to {
                return Err(problem(ORDER));
            }
            let moved = RowMove {
                row: id,
                to,
                folder: part.folder_around(to, to).map(|f| f.id),
            };
            (id, move_row(part, moved)?)
        }
        Edit::JoinFolder { step, folder } => {
            let (step, folder) = (get(step)?, id(folder)?);
            part.folder(folder).ok_or(Error::Stale)?;
            if part.folder_of(step).is_some_and(|held| held.id == folder) {
                return Err(Error::Unchanged(untranslated(
                    "The step is in this folder already.",
                )));
            }
            let moved = folders::joining(part, step, folder)
                .ok_or_else(|| problem(untranslated("The folder holds no steps.")))?;
            (step, move_row(part, moved)?)
        }
        Edit::LeaveFolder { step } => {
            let step = get(step)?;
            let moved = folders::leaving(part, step)
                .ok_or(Error::Unchanged(untranslated("The step is in no folder.")))?;
            (step, move_row(part, moved)?)
        }
        Edit::MoveFolder { folder, before } => {
            let folder = id(folder)?;
            let to = match before {
                Some(before) => position(get(before)?)?,
                None => part.steps().len(),
            };
            (folder, move_folder(part, folder, to, before.is_some())?)
        }
        Edit::Group { steps, name } => {
            let steps = steps.iter().map(get).collect::<Result<Vec<_>, _>>()?;
            let first = position(*steps.first().ok_or(Error::Invalid)?)?;
            if part.folder(seed).is_some()
                || steps
                    .iter()
                    .enumerate()
                    .any(|(i, s)| position(*s) != Ok(first + i) || part.folder_of(*s).is_some())
            {
                return Err(input(untranslated("steps have to follow each other in the Design tree, in that order, and lie in no folder yet. Read the order with inspect steps.")));
            }
            let grouped = folders::group(part, &steps, seed, Some(name.clone()));
            (seed, grouped.ok_or(Error::Invalid)?.writes)
        }
        Edit::Ungroup { folder } => {
            let id = id(folder)?;
            (id, folders::ungroup(part, id).map_err(|_| Error::Stale)?)
        }
        Edit::RenameFolder { folder, name } => {
            let id = id(folder)?;
            let writes = folders::rename(part, id, name);
            (id, writes.map_err(|_| Error::Stale)?)
        }
        _ => return Err(Error::Invalid),
    };
    Ok((id, writes.into_persistent()))
}

/// The batch executor validates the final rebuilt Part and all its dependents.
///
/// Reads nothing outside `part`. For one of a project use [`plan_in`], as a part modeled in an
/// assembly also reads the parameters around it.
///
/// # Errors
/// Reject stale or ambiguous targets, malformed units, invalid changes and no-ops.
///
/// The returned ID is nil for a command on the Part itself.
pub fn plan(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.selections().is_empty() {
        return Err(Error::Invalid);
    }
    let new = New {
        part,
        model,
        id: seed,
        picks: Picks::default(),
        inputs: &NoProject,
        outer: &[],
    };
    plan_with(new, edit, RegionSelection::All)
}

/// A name in `outer`, the parameters of the assembly around a part, that `after` gives to a
/// parameter of the part and `before` did not. Formulas of the part would read that one instead.
#[must_use]
pub fn hidden_name(
    before: &PersistentData,
    after: &PersistentData,
    outer: &[Parameter],
) -> Option<String> {
    let has = |part: &PersistentData, name: &str| part.parameters().iter().any(|p| p.name == name);
    let mut names = outer.iter().map(|p| &p.name);
    names
        .find(|name| has(after, name) && !has(before, name))
        .cloned()
}

/// The writes of one edit with its object and reply, once they keep to what a Part may hold.
fn checked(
    (part, outer): (&PersistentData, &[Parameter]),
    model: &BuiltModel,
    inputs: &dyn ProjectInputs,
    (id, writes, result): (Uuid, Vec<Tx>, Value),
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    let mut next = part.clone();
    for tx in &writes {
        next.apply(tx.clone());
    }
    if let Some(name) = hidden_name(part, &next, outer) {
        return Err(Error::Design(format!(
            "{} {}. {}",
            texts::untranslated("The assembly around this part has a parameter named"),
            design_commands::quoted(&name),
            texts::untranslated(
                "One of the part would hide it from the formulas of the part. Choose another name."
            ),
        )));
    }
    placements::check(part, &next, (outer, inputs), Some(model))?;
    if next == *part {
        return Err(Error::Unchanged(untranslated(
            "Nothing changed, the Part already has these values.",
        )));
    }
    Ok((writes, id, result))
}

fn plan_with(
    new: New,
    edit: &Edit,
    regions: RegionSelection,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    let New {
        part,
        model,
        id: seed,
        inputs,
        outer,
        ..
    } = new;
    if seed.is_nil() || !edit.valid() {
        return Err(Error::Invalid);
    }
    let mut report = None;
    let (id, writes) = match edit {
        Edit::Extrude { .. } | Edit::Revolve { .. } | Edit::ThroughHole { .. } => {
            (seed, feature(new, edit, regions)?)
        }
        Edit::Sweep { .. } => (seed, sweep::create(part, model, edit, seed)?),
        Edit::LinearPattern { .. } | Edit::CircularPattern { .. } | Edit::Mirror { .. } => {
            (seed, patterns::create(new, edit)?)
        }
        Edit::Loft { .. } | Edit::Combine { .. } | Edit::Move { .. } | Edit::Scale { .. } => {
            (seed, solids::create(part, model, edit, seed)?)
        }
        Edit::Hole { .. } => (seed, holes::create(new, edit)?),
        Edit::DeleteFace { .. }
        | Edit::OffsetFace { .. }
        | Edit::MoveFace { .. }
        | Edit::Draft { .. }
        | Edit::Thicken { .. } => (seed, faces::create(new, edit)?),
        Edit::Split { .. }
        | Edit::Rib { .. }
        | Edit::Coil { .. }
        | Edit::Thread { .. }
        | Edit::Gear { .. }
        | Edit::Lid { .. } => (seed, forms::create(new, edit)?),
        Edit::ContourFlange { .. } | Edit::Flange { .. } | Edit::ConvertToSheet { .. } => {
            (seed, sheets::create(new, edit)?)
        }
        Edit::Number {
            step, field, unit, ..
        }
        | Edit::Expression {
            step, field, unit, ..
        } => numeric((part, outer), step, *field, *unit, edit)?,
        Edit::AddParameter { .. }
        | Edit::EditParameter { .. }
        | Edit::RenameParameter { .. }
        | Edit::RemoveParameter { .. } => {
            let (id, writes, result) = parameters::edit((part, outer), edit, seed)?;
            report = Some(result);
            (id, writes)
        }
        Edit::Datum { .. } | Edit::EditDatum { .. } => {
            let (id, writes, result) =
                datum::plan(part, &datum::Inputs::without_picks(model), edit, seed)?;
            report = Some(result);
            (id, writes)
        }
        Edit::EditReferenceImage { .. } => {
            let (id, writes, result) = image::plan(new, Some(model), edit)?;
            report = Some(result);
            (id, writes)
        }
        Edit::SetFlatPattern { .. } => {
            let (id, writes, result) = flat::edit(part, model, edit, None)?;
            report = Some(result);
            (id, writes)
        }
        Edit::RenameBody { body_step, name } => bodies::rename(part, model, body_step, name)?,
        // The materials are in the project around the Part.
        Edit::SetMaterial { .. }
        | Edit::RemoveMaterial { .. }
        | Edit::AddMaterial { .. }
        | Edit::UseMaterial { .. }
        | Edit::EditMaterial { .. }
        | Edit::DeleteMaterial { .. } => return Err(Error::Invalid),
        Edit::SetUnits { length, angle } => {
            let shown = shown_units(*length, *angle);
            if part.units() == shown {
                return Err(Error::Unchanged(untranslated(
                    "The part shows its numbers in these units already.",
                )));
            }
            report = Some(json!({ "shown_units": units_report(shown) }));
            (Uuid::nil(), units::switch(shown).into_persistent())
        }
        _ => tree(part, edit, seed)?,
    };
    let mut result = report.unwrap_or_else(|| json!({"object":id}));
    if matches!(edit, Edit::Move { more_body_steps, .. } if !more_body_steps.is_empty()) {
        let steps = writes.iter().filter_map(|tx| match tx {
            Tx::Create(created) => Some(created.id),
            _ => None,
        });
        result["steps"] = json!(steps.collect::<Vec<_>>());
    }
    checked((part, outer), model, inputs, (id, writes, result))
}
