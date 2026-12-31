//! Validate each planned group against its operation and primary data.
use super::{
    Assembly, AssemblyModule, Change, DocumentId, DrawingModule, Error, GeometryKey, ModelCache,
    ModelingModule, Operation, Part, Project, ProjectView, MAX_WRITES,
};
#[path = "assembly.rs"]
mod assembly;
#[path = "permissions/effects.rs"]
mod effects;
#[path = "explosions.rs"]
mod explosions;
pub(super) use explosions::check_final;
#[path = "modeling.rs"]
mod modeling;
pub(super) use modeling::{check_restored_budget, needs_budget};
pub(super) use receipts::is_inline;
#[path = "permissions/profiles.rs"]
mod profiles;
#[path = "permissions/receipts.rs"]
mod receipts;
pub(in super::super) use receipts::allowed_steps;
pub(super) use receipts::check_replacements;
#[path = "views.rs"]
mod views;
use desktop_mcp::policy::{drawing_edit::Edit as DrawingEdit, part_edit::Edit as PartEdit};
use effects::Declared;
use std::collections::BTreeMap;
use uuid::Uuid;

fn permitted(change: &Change) -> bool {
    if !matches!(change, Change::Transaction { .. }) {
        return false;
    }
    if let Some((_, tx)) = change.transaction::<ModelingModule>() {
        use modeling_module::{
            number::Input,
            operation::{
                extrude::ExtrudeChange,
                revolve::RevolveChange,
                sketch::{Sketch, SketchChange as S, SketchPlane},
                ModelingChange, ModelingOperation,
            },
        };
        return match tx {
            Part::Create(c) => match &c.operation {
                ModelingOperation::Sketch(s) => {
                    matches!(s.plane.base(), SketchPlane::World(_))
                        && desktop_mcp::policy::sketch_edit::coordinate(s.plane.offset())
                        && *s
                            == Sketch {
                                plane: s.plane.clone(),
                                ..Sketch::default()
                            }
                }
                ModelingOperation::Fillet(_)
                | ModelingOperation::Chamfer(_)
                | ModelingOperation::Shell(_) => true,
                _ => modeling::solid(c),
            },
            // These features accept picks on creation only. A number edit
            // cannot change the profile input or replace the axis.
            Part::Edit { change, .. } => !matches!(
                change,
                ModelingChange::ReferenceImage(_)
                    | ModelingChange::Extrude(
                        ExtrudeChange::SetSketchId(_)
                            | ExtrudeChange::SetRegions(_)
                            | ExtrudeChange::SetFaces(_)
                    )
                    | ModelingChange::Revolve(
                        RevolveChange::SetSketchId(_)
                            | RevolveChange::SetRegions(_)
                            | RevolveChange::SetAxis(_)
                    )
                    | ModelingChange::Sketch(
                        S::SetSplineClosed { .. }
                            | S::RemoveSplinePoint { .. }
                            | S::BreakPolygon { .. }
                    )
            ),
            // The declaration tells the parameters of the Part from those of
            // the Assembly a part is modeled in.
            Part::Delete(_)
            | Part::Rename(_)
            | Part::Reorder(_)
            | Part::Suppress { .. }
            | Part::SetExpression {
                input: Input::Dimension(_) | Input::Number(_),
                ..
            }
            | Part::SetParameter(_)
            | Part::RenameParameter { .. }
            | Part::DeleteParameter { .. }
            | Part::Group { .. }
            | Part::Ungroup { .. }
            | Part::RenameFolder { .. }
            | Part::MoveFolder { .. }
            | Part::SetUnits(_)
            | Part::SetFlatPattern { .. }
            | Part::RenameBody(_)
            | Part::SetBodyMaterial(_)
            | Part::MarkPieces { .. } => true,
            _ => false,
        };
    }
    if let Some((_, tx)) = change.transaction::<AssemblyModule>() {
        return explosions::permitted(tx)
            || matches!(
                tx,
                // Inputs a new placement comes with are those of one it was
                // a copy of, as the receipts check.
                Assembly::AddInstance(_)
                    | Assembly::EditInstance { .. }
                    | Assembly::RemoveInstance(_)
                    | Assembly::AddJoint(_)
                    | Assembly::EditJoint { .. }
                    | Assembly::RemoveJoint(_)
                    | Assembly::AddMotionLink(_)
                    | Assembly::EditMotionLink { .. }
                    | Assembly::RemoveMotionLink(_)
                    | Assembly::SetParameter(_)
                    | Assembly::RenameParameter { .. }
                    | Assembly::DeleteParameter { .. }
                    | Assembly::AddPattern(_)
                    | Assembly::EditPattern { .. }
                    | Assembly::RemovePattern(_)
                    | Assembly::RenameInlinePart { .. }
            );
    }
    change
        .transaction::<DrawingModule>()
        .is_some_and(|(_, tx)| views::permitted(tx))
}

pub(in super::super) fn allowed(changes: &[Change]) -> bool {
    (1..=MAX_WRITES).contains(&changes.len()) && changes.iter().all(permitted)
}

/// Beyond the declared step and name: exactly the asked size and as many picks
/// as the command names, in one set. Which geometry they mean is checked in
/// [`profiles`].
fn matches_picked(edit: &PartEdit, tx: &Part) -> bool {
    use modeling_module::operation::{
        chamfer::ChamferTarget, fillet::FilletTarget, ModelingOperation as Feature,
    };
    let Part::Create(created) = tx else {
        return false;
    };
    match (edit, &created.operation) {
        (
            PartEdit::Fillet {
                edges, radius_mm, ..
            },
            Feature::Fillet(f),
        ) => {
            f.radius.to_bits() == radius_mm.to_bits()
                && f.end.is_none()
                && f.more_sets.is_empty()
                && matches!(&f.target, FilletTarget::Edges(refs) if refs.len() == edges.len())
        }
        (
            PartEdit::Chamfer {
                edges, distance_mm, ..
            },
            Feature::Chamfer(f),
        ) => {
            f.distance.to_bits() == distance_mm.to_bits()
                && f.uneven.is_none()
                && matches!(&f.target, ChamferTarget::Edges(refs) if refs.len() == edges.len())
        }
        (
            PartEdit::Shell {
                faces,
                thickness_mm,
                ..
            },
            Feature::Shell(f),
        ) => f.thickness.to_bits() == (-thickness_mm).to_bits() && f.faces.len() == faces.len(),
        _ => false,
    }
}

// Beyond the declared parameter: its expression as older steps read it and
// what the copies settle to.
// A parameter can affect older sketches with nested copies. Recompute the
// exact ordered SettleCopies suffix on the pre-operation data, never grant
// a parameter edit general permission to write sketches.
fn matches_parameter(
    view: &ProjectView,
    primary: project::DataId,
    edit: &PartEdit,
    seed: Uuid,
    group: &[Change],
) -> bool {
    use modeling_module::{
        expression::{parameter_literal, Expression, Parameter, Units},
        tool::parameters::ParameterTool,
    };

    let Some(data) = view.open_data_by_id::<ModelingModule>(primary) else {
        return false;
    };
    let parameters = data.persistent.parameters();
    let stored = |id, name: &str, expression: &str| {
        let given = Parameter {
            id,
            name: name.to_owned(),
            expression: Expression::new(expression, Units::default()),
        };
        let fitted = ParameterTool::new(data.persistent, &[], None).fitted(&given);
        Part::SetParameter(Parameter {
            expression: fitted.expression,
            ..given
        })
    };
    let direct = match edit {
        PartEdit::AddParameter { name, expression } => stored(seed, name, expression),
        PartEdit::EditParameter { parameter, .. }
        | PartEdit::RemoveParameter { parameter }
        | PartEdit::RenameParameter { parameter, .. } => {
            let Some(old) = parameters.iter().find(|p| Some(p.id) == parameter.id()) else {
                return false;
            };
            match edit {
                PartEdit::EditParameter { expression, .. } => stored(old.id, &old.name, expression),
                PartEdit::RenameParameter { name, .. } => Part::RenameParameter {
                    from: old.name.clone(),
                    to: name.clone(),
                },
                PartEdit::RemoveParameter { .. } => {
                    let Some(literal) = parameter_literal(&old.name, parameters) else {
                        return false;
                    };
                    Part::DeleteParameter {
                        name: old.name.clone(),
                        value: Some(literal),
                        settled: None,
                    }
                }
                _ => return false,
            }
        }
        _ => return false,
    };
    let expected = data.persistent.settled(vec![direct]);
    expected.len() == group.len()
        && expected
            .iter()
            .zip(group)
            .all(|(tx, change)| change.transaction::<ModelingModule>() == Some((primary, tx)))
}

/// What a group is checked against: the project with the groups before it.
pub(super) struct Before<'a> {
    pub project: &'a Project,
    pub view: &'a ProjectView,
    pub cache: &'a ModelCache,
    pub keys: &'a BTreeMap<Uuid, GeometryKey>,
}

/// What a declaration cannot say about a group that keeps to it, which only
/// [`effects::declared`] hands out. A new command has to be named here with the
/// check it needs.
fn proven(
    before: &Before<'_>,
    (document, primary): (DocumentId, project::DataId),
    op: &Operation,
    seed: Uuid,
    group: &Declared,
) -> bool {
    let (view, cache, keys) = (before.view, before.cache, before.keys);
    let group = group.changes();
    match op {
        Operation::AssemblyEdit { edit, .. } => {
            assembly::matches(before, document.uuid(), edit, seed, group)
        }
        Operation::SketchEdit { .. } => {
            modeling::matches(view, cache, primary, op, seed, group, keys)
        }
        Operation::PartEdit { edit, .. } => match edit {
            PartEdit::Extrude { .. }
            | PartEdit::Revolve { .. }
            | PartEdit::Loft { .. }
            | PartEdit::Sweep { .. }
            | PartEdit::Number { .. }
            | PartEdit::Expression { .. }
            | PartEdit::LinearPattern { .. }
            | PartEdit::CircularPattern { .. }
            | PartEdit::Mirror { .. }
            | PartEdit::Combine { .. }
            | PartEdit::Move { .. }
            | PartEdit::Scale { .. }
            | PartEdit::Datum { .. }
            | PartEdit::EditDatum { .. }
            | PartEdit::SetFlatPattern { .. }
            | PartEdit::RenameBody { .. }
            | PartEdit::SetMaterial { .. }
            | PartEdit::RemoveMaterial { .. }
            | PartEdit::Hole { .. }
            | PartEdit::DeleteFace { .. }
            | PartEdit::OffsetFace { .. }
            | PartEdit::MoveFace { .. }
            | PartEdit::Draft { .. }
            | PartEdit::Thicken { .. }
            | PartEdit::Split { .. }
            | PartEdit::Rib { .. }
            | PartEdit::Coil { .. }
            | PartEdit::Thread { .. }
            | PartEdit::Gear { .. }
            | PartEdit::Lid { .. }
            | PartEdit::ContourFlange { .. }
            | PartEdit::Flange { .. }
            | PartEdit::ConvertToSheet { .. } => {
                modeling::matches(view, cache, primary, op, seed, group, keys)
            }
            PartEdit::AddParameter { .. }
            | PartEdit::EditParameter { .. }
            | PartEdit::RemoveParameter { .. }
            | PartEdit::RenameParameter { .. } => {
                matches_parameter(view, primary, edit, seed, group)
            }
            PartEdit::Fillet { .. } | PartEdit::Chamfer { .. } | PartEdit::Shell { .. } => group
                .iter()
                .filter_map(Change::transaction::<ModelingModule>)
                .all(|(_, tx)| matches_picked(edit, tx)),
            // The declaration says everything these write, but for the plane
            // and the size of a hole, which are the planner's word.
            PartEdit::ThroughHole { .. }
            | PartEdit::Rename { .. }
            | PartEdit::Suppress { .. }
            | PartEdit::Remove { .. }
            | PartEdit::Reorder { .. }
            | PartEdit::Group { .. }
            | PartEdit::Ungroup { .. }
            | PartEdit::RenameFolder { .. }
            | PartEdit::JoinFolder { .. }
            | PartEdit::LeaveFolder { .. }
            | PartEdit::MoveFolder { .. }
            | PartEdit::SetUnits { .. } => true,
        },
        Operation::DrawingEdit { edit, .. } => match edit {
            DrawingEdit::StartSheet { .. }
            | DrawingEdit::AddSheet { .. }
            | DrawingEdit::SetExplosion { .. }
            | DrawingEdit::EditView { .. } => {
                views::matches(view, cache, document, edit, seed, group)
            }
            // Places, numbers and what a dimension measures are not compared
            // with the command, only that they belong to its item.
            DrawingEdit::SetSheet { .. }
            | DrawingEdit::SetTitle { .. }
            | DrawingEdit::AddNote { .. }
            | DrawingEdit::EditNote { .. }
            | DrawingEdit::DeleteNote { .. }
            | DrawingEdit::AddBase { .. }
            | DrawingEdit::AddSide { .. }
            | DrawingEdit::DeleteView { .. }
            | DrawingEdit::AddDimension { .. }
            | DrawingEdit::RepickDimension { .. }
            | DrawingEdit::EditDimension { .. }
            | DrawingEdit::ConfirmDimension { .. }
            | DrawingEdit::DeleteDimension { .. } => true,
        },
        Operation::ChangeExtrude { .. } => false,
    }
}

pub(super) fn check_group(
    before: &Before<'_>,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
) -> Result<(), Error> {
    let view = before.view;
    let (Operation::SketchEdit { document, .. }
    | Operation::PartEdit { document, .. }
    | Operation::AssemblyEdit { document, .. }
    | Operation::DrawingEdit { document, .. }) = op
    else {
        return Err(Error::Invalid);
    };
    let document = DocumentId::from_uuid(*document);
    let primary = view.open_document(document).ok_or(Error::Stale)?.primary();
    if !allowed(group) {
        return Err(Error::Denied);
    }
    let declared = effects::declared(view, op, seed, group).ok_or(Error::Denied)?;
    if !proven(before, (document, primary), op, seed, &declared) {
        return Err(Error::Denied);
    }
    if view.open_data_by_id::<ModelingModule>(primary).is_some() {
        modeling::check_budget(view, primary, group)?;
    }
    Ok(())
}
