//! What the commands on the timeline and the parameters of a Part may write.
use super::{id, Action, Allowed, Field, Item, Named, Target, Value};
use crate::part_edit::field::number;
use design_commands::{datum::DatumNumber, part_edit::Edit};
use modeling_module::{
    body::BodyId,
    flat_pattern::KFactor,
    number::Number,
    operation::{
        pattern::{Pattern, PatternChange},
        ModelingChange, ModelingOperation as Feature,
    },
    persistent_data::PersistentData,
    tool::folders::{self, RowMove},
};
use uuid::Uuid;

/// The features of a Part, the three patterns apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Sketch,
    Extrude,
    Fillet,
    Chamfer,
    Datum,
    Hole,
    Shell,
    Revolve,
    Sweep,
    Loft,
    Mirror,
    LinearPattern,
    CircularPattern,
    Move,
    ReferenceImage,
    Import,
    Combine,
    Coil,
    Split,
    Gear,
    Rib,
    Draft,
    DeleteFace,
    OffsetFace,
    MoveFace,
    Thicken,
    Lid,
    ContourFlange,
    Flange,
    ConvertToSheet,
    Scale,
    Thread,
}

impl StepKind {
    const fn of_pattern(pattern: &Pattern) -> Self {
        match pattern {
            Pattern::Mirror { .. } => Self::Mirror,
            Pattern::Linear { .. } => Self::LinearPattern,
            Pattern::Circular { .. } => Self::CircularPattern,
        }
    }

    #[must_use]
    pub const fn of(operation: &Feature) -> Self {
        match operation {
            Feature::Sketch(_) => Self::Sketch,
            Feature::Extrude(_) => Self::Extrude,
            Feature::Fillet(_) => Self::Fillet,
            Feature::Chamfer(_) => Self::Chamfer,
            Feature::Datum(_) => Self::Datum,
            Feature::Hole(_) => Self::Hole,
            Feature::Shell(_) => Self::Shell,
            Feature::Revolve(_) => Self::Revolve,
            Feature::Sweep(_) => Self::Sweep,
            Feature::Loft(_) => Self::Loft,
            Feature::Pattern(pattern) => Self::of_pattern(pattern),
            Feature::Move(_) => Self::Move,
            Feature::ReferenceImage(_) => Self::ReferenceImage,
            Feature::Import(_) => Self::Import,
            Feature::Combine(_) => Self::Combine,
            Feature::Coil(_) => Self::Coil,
            Feature::Split(_) => Self::Split,
            Feature::Gear(_) => Self::Gear,
            Feature::Rib(_) => Self::Rib,
            Feature::Draft(_) => Self::Draft,
            Feature::DeleteFace(_) => Self::DeleteFace,
            Feature::OffsetFace(_) => Self::OffsetFace,
            Feature::MoveFace(_) => Self::MoveFace,
            Feature::Thicken(_) => Self::Thicken,
            Feature::Lid(_) => Self::Lid,
            Feature::ContourFlange(_) => Self::ContourFlange,
            Feature::Flange(_) => Self::Flange,
            Feature::ConvertToSheet(_) => Self::ConvertToSheet,
            Feature::Scale(_) => Self::Scale,
            Feature::Thread(_) => Self::Thread,
        }
    }

    /// The feature a change is for. `None` for the changes of a sketch, which
    /// have fields of their own, and for those that turn a step into another
    /// feature.
    #[must_use]
    pub const fn of_change(change: &ModelingChange) -> Option<Self> {
        Some(match change {
            ModelingChange::Sketch(_) | ModelingChange::ToChamfer | ModelingChange::ToFillet => {
                return None
            }
            ModelingChange::Extrude(_) => Self::Extrude,
            ModelingChange::Fillet(_) => Self::Fillet,
            ModelingChange::Chamfer(_) => Self::Chamfer,
            ModelingChange::Datum(_) => Self::Datum,
            ModelingChange::Hole(_) => Self::Hole,
            ModelingChange::Shell(_) => Self::Shell,
            ModelingChange::Revolve(_) => Self::Revolve,
            ModelingChange::Sweep(_) => Self::Sweep,
            ModelingChange::Loft(_) => Self::Loft,
            ModelingChange::Pattern(PatternChange::Set(pattern)) => Self::of_pattern(pattern),
            ModelingChange::Move(_) => Self::Move,
            ModelingChange::ReferenceImage(_) => Self::ReferenceImage,
            ModelingChange::Combine(_) => Self::Combine,
            ModelingChange::Coil(_) => Self::Coil,
            ModelingChange::Split(_) => Self::Split,
            ModelingChange::Gear(_) => Self::Gear,
            ModelingChange::Import(_) => Self::Import,
            ModelingChange::Rib(_) => Self::Rib,
            ModelingChange::Draft(_) => Self::Draft,
            ModelingChange::DeleteFace(_) => Self::DeleteFace,
            ModelingChange::OffsetFace(_) => Self::OffsetFace,
            ModelingChange::MoveFace(_) => Self::MoveFace,
            ModelingChange::Thicken(_) => Self::Thicken,
            ModelingChange::Lid(_) => Self::Lid,
            ModelingChange::ContourFlange(_) => Self::ContourFlange,
            ModelingChange::Flange(_) => Self::Flange,
            ModelingChange::ConvertToSheet(_) => Self::ConvertToSheet,
            ModelingChange::Scale(_) => Self::Scale,
            ModelingChange::Thread(_) => Self::Thread,
        })
    }
}

/// The new step a command appends under its seed.
pub(super) fn new_step(kind: StepKind, name: &str, seed: Uuid) -> Vec<Allowed> {
    vec![Allowed::create(Item::Step, Target::Id(seed))
        .value(Value::Feature {
            kind,
            name: name.to_owned(),
        })
        .once()]
}

/// A changed parameter lets every sketch store its nested copies anew.
fn parameter(write: Allowed) -> Vec<Allowed> {
    vec![
        write.once(),
        Allowed::edit(Item::Step, Field::Copies, Target::Any),
    ]
}

/// One number of an active step and its formula. The planner writes back the
/// definition the number is part of.
fn number_input(
    part: &PersistentData,
    step: Uuid,
    field: design_commands::part_edit::Field,
    formula: bool,
) -> Option<Vec<Allowed>> {
    let kind = StepKind::of(&part.steps().iter().find(|s| s.id == step)?.operation);
    let edit = |field| Allowed::edit(Item::Step, field, Target::Id(step));
    Some(vec![
        if (kind, number(field)) == (StepKind::Datum, Number::Offset) {
            edit(Field::PlaneOffset)
        } else {
            edit(Field::Inputs(kind))
        },
        edit(Field::NumberFormula(number(field)))
            .value(Value::Flag(formula))
            .once(),
        // Follows the build when the edited step tells pieces of a body apart.
        edit(Field::PieceMarks).once(),
    ])
}

/// The folder the step lands in when it goes before `before`.
fn order(part: &PersistentData, before: Option<Uuid>) -> Option<Value> {
    let steps = part.steps();
    let place = match before {
        Some(before) => steps.iter().position(|s| s.id == before)?,
        None => steps.len(),
    };
    Some(Value::Order {
        before,
        folder: part.folder_around(place, place).map(|f| f.id),
    })
}

/// One row of the tree that goes to one place.
fn row(part: &PersistentData, item: Item, moved: RowMove) -> Option<Allowed> {
    let place = Value::Order {
        before: moved.before(part)?,
        folder: moved.folder,
    };
    let write = Allowed::new(Action::Reorder, item, Target::Id(moved.row));
    Some(write.value(place).once())
}

/// The bodies of `steps`, each of which keeps the entry among `saved` it got before a reorder gave
/// it another ID.
fn bodies<'a>(steps: &[&Named], saved: impl Iterator<Item = &'a BodyId>) -> Option<Target> {
    let asked: Option<Vec<_>> = steps.iter().map(|step| id(step)).collect();
    let saved = saved.map(|body| body.step);
    Some(Target::OneOf(saved.chain(asked?).collect()))
}

#[allow(clippy::too_many_lines, reason = "one arm per command")]
pub(super) fn effects(part: &PersistentData, edit: &Edit, seed: Uuid) -> Option<Vec<Allowed>> {
    let create = |kind, name: &str| Some(new_step(kind, name, seed));
    let text = |text: &String| Value::Text(text.clone());
    match edit {
        Edit::Extrude { name, .. } => create(StepKind::Extrude, name),
        Edit::Revolve { name, .. } => create(StepKind::Revolve, name),
        Edit::LinearPattern { name, .. } => create(StepKind::LinearPattern, name),
        Edit::CircularPattern { name, .. } => create(StepKind::CircularPattern, name),
        Edit::Mirror { name, .. } => create(StepKind::Mirror, name),
        Edit::Loft { name, .. } => create(StepKind::Loft, name),
        Edit::Sweep { name, .. } => create(StepKind::Sweep, name),
        Edit::Combine { name, .. } => create(StepKind::Combine, name),
        Edit::Move {
            name,
            more_body_steps,
            ..
        } => Some(
            crate::part_edit::moved_steps(name, more_body_steps.len(), seed)
                .flat_map(|(id, name)| new_step(StepKind::Move, &name, id))
                .collect(),
        ),
        Edit::Scale { name, .. } => create(StepKind::Scale, name),
        Edit::ThroughHole { name, .. } | Edit::Hole { name, .. } => create(StepKind::Hole, name),
        Edit::Fillet { name, .. } => create(StepKind::Fillet, name),
        Edit::Chamfer { name, .. } => create(StepKind::Chamfer, name),
        Edit::Shell { name, .. } => create(StepKind::Shell, name),
        Edit::Datum { name, .. } => create(StepKind::Datum, name),
        Edit::EditDatum {
            step,
            kind,
            offset_mm,
            ..
        } => {
            let step = id(step)?;
            let edit = |field| Allowed::edit(Item::Step, field, Target::Id(step));
            let own = kind.number().map(|own| match own {
                DatumNumber::Offset => Number::Offset,
                DatumNumber::Angle => Number::DatumAngle,
            });
            let mut allowed = vec![edit(Field::Inputs(StepKind::Datum))];
            allowed.extend(offset_mm.map(|offset| {
                let write = edit(Field::PlaneOffset);
                write.value(Value::Length(offset.to_bits())).once()
            }));
            // A formula left from an earlier kind goes when the command gives the value.
            allowed.extend(own.map(|number| {
                let formula = edit(Field::NumberFormula(number));
                formula.value(Value::Flag(false)).once()
            }));
            Some(allowed)
        }
        Edit::EditReferenceImage { step, .. } => {
            let formulas = crate::part_edit::image_numbers(edit).into_iter();
            let step = id(step)?;
            let edit = |field| Allowed::edit(Item::Step, field, Target::Id(step));
            let mut allowed = vec![edit(Field::Inputs(StepKind::ReferenceImage))];
            allowed.extend(formulas.map(|number| {
                let formula = edit(Field::NumberFormula(number));
                formula.value(Value::Flag(false)).once()
            }));
            Some(allowed)
        }
        Edit::DeleteFace { name, .. } => create(StepKind::DeleteFace, name),
        Edit::OffsetFace { name, .. } => create(StepKind::OffsetFace, name),
        Edit::MoveFace { name, .. } => create(StepKind::MoveFace, name),
        Edit::Draft { name, .. } => create(StepKind::Draft, name),
        Edit::Thicken { name, .. } => create(StepKind::Thicken, name),
        Edit::Split { name, .. } => create(StepKind::Split, name),
        Edit::Rib { name, .. } => create(StepKind::Rib, name),
        Edit::Coil { name, .. } => create(StepKind::Coil, name),
        Edit::Thread { name, .. } => create(StepKind::Thread, name),
        Edit::Gear { name, .. } => create(StepKind::Gear, name),
        Edit::Lid { name, .. } => create(StepKind::Lid, name),
        Edit::ContourFlange { name, .. } => create(StepKind::ContourFlange, name),
        Edit::Flange { name, .. } => create(StepKind::Flange, name),
        Edit::ConvertToSheet { name, .. } => create(StepKind::ConvertToSheet, name),
        Edit::Number { step, field, .. } => number_input(part, id(step)?, *field, false),
        Edit::Expression { step, field, .. } => number_input(part, id(step)?, *field, true),
        Edit::Rename { step, name } => {
            let step = Target::Id(id(step)?);
            let write = Allowed::edit(Item::Step, Field::Name, step);
            Some(vec![write.value(text(name)).once()])
        }
        Edit::Suppress { step, suppressed } => {
            let step = Target::Id(id(step)?);
            let write = Allowed::edit(Item::Step, Field::Suppressed, step);
            Some(vec![write.value(Value::Flag(*suppressed)).once()])
        }
        Edit::Remove { step } => Some(vec![
            Allowed::remove(Item::Step, Target::Id(id(step)?)).once()
        ]),
        Edit::Reorder { step, before } => {
            let before = match before {
                Some(before) => Some(id(before)?),
                None => None,
            };
            let step = Target::Id(id(step)?);
            Some(vec![Allowed::new(Action::Reorder, Item::Step, step)
                .value(order(part, before)?)
                .once()])
        }
        Edit::JoinFolder { step, folder } => {
            let moved = folders::joining(part, id(step)?, id(folder)?)?;
            Some(vec![row(part, Item::Step, moved)?])
        }
        Edit::LeaveFolder { step } => {
            let moved = folders::leaving(part, id(step)?)?;
            Some(vec![row(part, Item::Step, moved)?])
        }
        Edit::MoveFolder { folder, before } => {
            let to = match before {
                Some(before) => {
                    let before = id(before)?;
                    part.steps().iter().position(|s| s.id == before)?
                }
                None => part.steps().len(),
            };
            let moved = RowMove {
                row: id(folder)?,
                to,
                folder: None,
            };
            Some(vec![row(part, Item::Folder, moved)?])
        }
        Edit::Group { steps, name } => Some(vec![Allowed::create(Item::Folder, Target::Id(seed))
            .value(Value::Folder {
                name: name.clone(),
                steps: steps.iter().map(id).collect::<Option<_>>()?,
            })
            .once()]),
        Edit::Ungroup { folder } => {
            Some(vec![
                Allowed::remove(Item::Folder, Target::Id(id(folder)?)).once()
            ])
        }
        Edit::RenameFolder { folder, name } => {
            let folder = Target::Id(id(folder)?);
            let write = Allowed::edit(Item::Folder, Field::Name, folder);
            Some(vec![write.value(text(name)).once()])
        }
        Edit::AddParameter { name, .. } => Some(parameter(
            Allowed::create(Item::Parameter, Target::Id(seed)).value(text(name)),
        )),
        Edit::EditParameter { parameter: id, .. } => Some(parameter(Allowed::edit(
            Item::Parameter,
            Field::ParameterValue,
            Target::Id(self::id(id)?),
        ))),
        Edit::RenameParameter {
            parameter: id,
            name,
        } => Some(parameter(
            Allowed::edit(Item::Parameter, Field::Name, Target::Id(self::id(id)?))
                .value(text(name)),
        )),
        Edit::SetUnits { length, angle } => {
            let write = Allowed::edit(Item::Part, Field::Units, Target::Id(Uuid::nil()));
            let units = crate::part_edit::shown_units(*length, *angle);
            Some(vec![write.value(Value::Units(units)).once()])
        }
        Edit::RenameBody { body_step, name } => {
            let bodies = bodies(&[body_step], part.body_names().iter().map(|(b, _)| b))?;
            let write = Allowed::edit(Item::Body, Field::Name, bodies);
            Some(vec![write.value(text(name)).once()])
        }
        Edit::SetMaterial { body_steps, .. } | Edit::RemoveMaterial { body_steps } => {
            let material = match edit {
                Edit::SetMaterial { material, .. } => Some(id(material)?),
                _ => None,
            };
            let steps: Vec<_> = body_steps.iter().collect();
            let bodies = bodies(&steps, part.body_materials().iter().map(|(b, _)| b))?;
            let write = Allowed::edit(Item::Body, Field::Material, bodies);
            Some(vec![write
                .value(Value::Material(material))
                .most(body_steps.len())])
        }
        // These write no Part they name.
        Edit::AddMaterial { .. }
        | Edit::UseMaterial { .. }
        | Edit::EditMaterial { .. }
        | Edit::DeleteMaterial { .. } => None,
        Edit::SetFlatPattern {
            body_step,
            k_factor,
            ..
        } => {
            let bodies = bodies(&[body_step], part.flat_patterns().iter().map(|(b, _)| b))?;
            let write = Allowed::edit(Item::Body, Field::FlatPattern, bodies).once();
            Some(vec![match k_factor {
                Some(share) => write.value(Value::KFactor(KFactor::new(*share)?)),
                None => write,
            }])
        }
        Edit::RemoveParameter { parameter: id } => Some(parameter(Allowed::remove(
            Item::Parameter,
            Target::Id(self::id(id)?),
        ))),
    }
}
