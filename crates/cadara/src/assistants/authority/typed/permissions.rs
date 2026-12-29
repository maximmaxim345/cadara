//! Validate each planned group against its operation and primary data.
use super::{
    Assembly, AssemblyModule, Change, DocumentId, DrawingModule, Error, ModelingModule, Operation,
    Part, ProjectView, MAX_WRITES,
};
#[path = "assembly.rs"]
mod assembly;
use desktop_mcp::policy::part_edit::Edit as PartEdit;
use project::ModuleId;
use uuid::Uuid;

fn permitted(change: &Change) -> bool {
    if !matches!(change, Change::Transaction { .. }) {
        return false;
    }
    if let Some((_, tx)) = change.transaction::<ModelingModule>() {
        use modeling_module::operation::{ModelingChange, ModelingOperation};
        return match tx {
            Part::Create(c) => matches!(
                c.operation,
                ModelingOperation::Sketch(_)
                    | ModelingOperation::Extrude(_)
                    | ModelingOperation::Revolve(_)
                    | ModelingOperation::Hole(_)
                    | ModelingOperation::Fillet(_)
                    | ModelingOperation::Chamfer(_)
                    | ModelingOperation::Shell(_)
            ),
            Part::Edit { change, .. } => !matches!(change, ModelingChange::ReferenceImage(_)),
            Part::Delete(_)
            | Part::Rename(_)
            | Part::Reorder(_)
            | Part::Suppress { .. }
            | Part::SetExpression { .. }
            | Part::SetParameter(_)
            | Part::RenameParameter { .. }
            | Part::DeleteParameter { .. }
            | Part::Group { .. }
            | Part::Ungroup { .. }
            | Part::RenameFolder { .. }
            | Part::MarkPieces { .. } => true,
            _ => false,
        };
    }
    if let Some((_, tx)) = change.transaction::<AssemblyModule>() {
        return matches!(
            tx,
            Assembly::AddInstance(_)
                | Assembly::EditInstance { .. }
                | Assembly::RemoveInstance(_)
                | Assembly::AddJoint(_)
                | Assembly::EditJoint { .. }
                | Assembly::RemoveJoint(_)
                | Assembly::AddMotionLink(_)
                | Assembly::EditMotionLink { .. }
                | Assembly::RemoveMotionLink(_)
        );
    }
    change.transaction::<DrawingModule>().is_some()
}

pub(in super::super) fn allowed(changes: &[Change]) -> bool {
    (1..=MAX_WRITES).contains(&changes.len()) && changes.iter().all(permitted)
}

// Solver callbacks may issue several field edits. Creating and deleting an
// object still requires the corresponding typed operation.
fn matches_part(edit: &desktop_mcp::policy::part_edit::Edit, tx: &Part) -> bool {
    use desktop_mcp::policy::sketch_edit::Target;
    use modeling_module::operation::ModelingOperation as Feature;
    match (edit, tx) {
        (PartEdit::Extrude { .. }, Part::Create(c)) => {
            matches!(c.operation, Feature::Extrude(_))
        }
        (PartEdit::Revolve { .. }, Part::Create(c)) => {
            matches!(c.operation, Feature::Revolve(_))
        }
        (PartEdit::ThroughHole { .. }, Part::Create(c)) => {
            matches!(c.operation, Feature::Hole(_))
        }
        (
            PartEdit::Fillet {
                name,
                edges,
                radius_mm,
            },
            Part::Create(c),
        ) => {
            use modeling_module::operation::fillet::FilletTarget;
            matches!(&c.operation, Feature::Fillet(f) if c.name == *name
                && f.radius.to_bits() == radius_mm.to_bits()
                && f.end.is_none() && f.more_sets.is_empty()
                && matches!(&f.target, FilletTarget::Edges(refs) if refs.len() == edges.len()))
        }
        (
            PartEdit::Chamfer {
                name,
                edges,
                distance_mm,
            },
            Part::Create(c),
        ) => {
            use modeling_module::operation::chamfer::ChamferTarget;
            matches!(&c.operation, Feature::Chamfer(f) if c.name == *name
                && f.distance.to_bits() == distance_mm.to_bits() && f.uneven.is_none()
                && matches!(&f.target, ChamferTarget::Edges(refs) if refs.len() == edges.len()))
        }
        (
            PartEdit::Shell {
                name,
                faces,
                thickness_mm,
            },
            Part::Create(c),
        ) => {
            matches!(&c.operation, Feature::Shell(f) if c.name == *name
                && f.thickness.to_bits() == (-thickness_mm).to_bits() && f.faces.len() == faces.len())
        }
        (PartEdit::Remove { step }, Part::Delete(d)) => step.id() == Some(d.id),
        (PartEdit::Rename { step, name }, Part::Rename(r)) => {
            step.id() == Some(r.id) && *name == r.new_name
        }
        (
            PartEdit::Suppress { step, suppressed },
            Part::Suppress {
                step_id,
                suppressed: flag,
            },
        ) => step.id() == Some(*step_id) && suppressed == flag,
        (
            PartEdit::Number { step, .. } | PartEdit::Expression { step, .. },
            Part::Edit { step_id, .. }
            | Part::SetExpression { step_id, .. }
            | Part::MarkPieces { step_id, .. },
        ) => step.id() == Some(*step_id),
        (PartEdit::Reorder { step, before }, Part::Reorder(r)) => {
            step.id() == Some(r.id) && before.as_ref().and_then(Target::id) == r.before
        }
        (PartEdit::Group { .. }, Part::Group { .. })
        | (PartEdit::Ungroup { .. }, Part::Ungroup { .. })
        | (PartEdit::RenameFolder { .. }, Part::RenameFolder { .. }) => true,
        _ => false,
    }
}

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
    use modeling_module::expression::{parameter_literal, Expression, Parameter, Units};

    let Some(data) = view.open_data_by_id::<ModelingModule>(primary) else {
        return false;
    };
    let parameters = data.persistent.parameters();
    let direct = match edit {
        PartEdit::AddParameter { name, expression } => Part::SetParameter(Parameter {
            id: seed,
            name: name.clone(),
            expression: Expression::new(expression.clone(), Units::default()),
        }),
        PartEdit::EditParameter { parameter, .. }
        | PartEdit::RemoveParameter { parameter }
        | PartEdit::RenameParameter { parameter, .. } => {
            let Some(old) = parameters.iter().find(|p| Some(p.id) == parameter.id()) else {
                return false;
            };
            match edit {
                PartEdit::EditParameter { expression, .. } => Part::SetParameter(Parameter {
                    expression: Expression::new(expression.clone(), Units::default()),
                    ..old.clone()
                }),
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

fn matches_drawing(
    edit: &desktop_mcp::policy::drawing_edit::Edit,
    seed: Uuid,
    tx: &drawing_module::DrawingTransaction,
) -> bool {
    use desktop_mcp::policy::drawing_edit::Edit;
    use drawing_module::{DrawingTransaction as Tx, NoteChange, SheetChange, ViewChange};

    match (edit, tx) {
        (Edit::StartSheet { .. }, Tx::AddSheet(sheet)) => {
            sheet.id == seed
                && sheet.views().is_empty()
                && sheet.notes().is_empty()
                && sheet.dimensions().is_empty()
        }
        (Edit::StartSheet { .. }, Tx::AddView { sheet, view }) => {
            *sheet == seed && view.id == Uuid::new_v5(&seed, b"base_view")
        }
        (
            Edit::SetTitle { sheet, .. },
            Tx::EditSheet {
                id,
                change: SheetChange::SetTitle { .. },
            },
        )
        | (
            Edit::SetSheet { sheet, .. },
            Tx::EditSheet {
                id,
                change:
                    SheetChange::SetScale(_) | SheetChange::SetLandscape(_) | SheetChange::SetPaper(_),
            },
        ) => sheet.id() == Some(*id),
        // A paper resize also repositions the sheet's notes and views.
        (
            Edit::SetSheet { .. },
            Tx::EditNote {
                change: NoteChange::SetPlace(_),
                ..
            }
            | Tx::EditView {
                change: ViewChange::SetPlace(_),
                ..
            },
        )
        | (
            Edit::SetSheet {
                length_unit: Some(_),
                ..
            },
            Tx::SetLength(_),
        )
        | (
            Edit::SetSheet {
                projection_angle: Some(_),
                ..
            },
            Tx::SetAngle(_),
        ) => true,
        (Edit::AddNote { sheet, .. }, Tx::AddNote { sheet: page, note }) => {
            sheet.id() == Some(*page) && note.id == seed
        }
        (Edit::EditNote { note, .. }, Tx::EditNote { id, .. })
        | (Edit::DeleteNote { note, .. }, Tx::RemoveNote(id)) => note.id() == Some(*id),
        (
            Edit::AddBase { sheet, .. } | Edit::AddSide { sheet, .. },
            Tx::AddView { sheet: page, view },
        ) => sheet.id() == Some(*page) && view.id == seed,
        (Edit::EditView { view, .. }, Tx::EditView { id, .. })
        | (Edit::DeleteView { view, .. }, Tx::RemoveView(id)) => view.id() == Some(*id),
        (Edit::AddDimension { view, .. }, Tx::AddDimension(d)) => {
            view.id() == Some(d.view) && d.id == seed
        }
        (
            Edit::RepickDimension { dimension, .. }
            | Edit::EditDimension { dimension, .. }
            | Edit::ConfirmDimension { dimension, .. },
            Tx::EditDimension { id, .. },
        )
        | (Edit::DeleteDimension { dimension, .. }, Tx::RemoveDimension(id)) => {
            dimension.id() == Some(*id)
        }
        _ => false,
    }
}

fn matches_operation(op: &Operation, seed: Uuid, change: &Change) -> bool {
    use desktop_mcp::policy::sketch_edit::Edit as SketchEdit;
    use modeling_module::operation::{ModelingChange, ModelingOperation as Feature};
    match op {
        Operation::SketchEdit { edit, .. } => {
            change
                .transaction::<ModelingModule>()
                .is_some_and(|(_, tx)| match (edit, tx) {
                    (SketchEdit::Create { .. }, Part::Create(created)) => {
                        matches!(created.operation, Feature::Sketch(_))
                    }
                    (
                        SketchEdit::Point { sketch, .. }
                        | SketchEdit::Rectangle { sketch, .. }
                        | SketchEdit::Line { sketch, .. }
                        | SketchEdit::Circle { sketch, .. }
                        | SketchEdit::Arc { sketch, .. }
                        | SketchEdit::Ellipse { sketch, .. }
                        | SketchEdit::Construction { sketch, .. }
                        | SketchEdit::Dimension { sketch, .. }
                        | SketchEdit::Expression { sketch, .. }
                        | SketchEdit::Constrain { sketch, .. }
                        | SketchEdit::Keep { sketch, .. }
                        | SketchEdit::RemoveConstraint { sketch, .. }
                        | SketchEdit::PlaceDimension { sketch, .. }
                        | SketchEdit::Plane { sketch, .. }
                        | SketchEdit::Offset { sketch, .. }
                        | SketchEdit::Trim { sketch, .. }
                        | SketchEdit::Extend { sketch, .. },
                        Part::Edit {
                            change: ModelingChange::Sketch(_),
                            step_id,
                        }
                        | Part::SetExpression { step_id, .. },
                    ) => sketch.id() == Some(*step_id),
                    _ => false,
                })
        }
        Operation::PartEdit { edit, .. } => change
            .transaction::<ModelingModule>()
            .is_some_and(|(_, tx)| matches_part(edit, tx)),
        Operation::DrawingEdit { edit, .. } => change
            .transaction::<DrawingModule>()
            .is_some_and(|(_, tx)| matches_drawing(edit, seed, tx)),
        Operation::AssemblyEdit { .. } | Operation::ChangeExtrude { .. } => false,
    }
}

// Resolve the caller's alias from the requested action, independently of the
// planner. A later write must not inherit a different target from its result.
pub(super) const fn output_id(op: &Operation, seed: Uuid) -> Option<Uuid> {
    use desktop_mcp::policy::{
        assembly_edit::Edit as A, drawing_edit::Edit as D, part_edit::Edit as P,
        sketch_edit::Edit as S,
    };
    match op {
        Operation::PartEdit { edit, .. } => match edit {
            P::Extrude { .. }
            | P::Revolve { .. }
            | P::ThroughHole { .. }
            | P::Fillet { .. }
            | P::Chamfer { .. }
            | P::Shell { .. }
            | P::Group { .. }
            | P::AddParameter { .. } => Some(seed),
            P::Number { step, .. }
            | P::Expression { step, .. }
            | P::Rename { step, .. }
            | P::Suppress { step, .. }
            | P::Remove { step }
            | P::Reorder { step, .. } => step.id(),
            P::Ungroup { folder } | P::RenameFolder { folder, .. } => folder.id(),
            P::EditParameter { parameter, .. }
            | P::RenameParameter { parameter, .. }
            | P::RemoveParameter { parameter } => parameter.id(),
        },
        Operation::AssemblyEdit { edit, .. } => match edit {
            A::Insert { .. } | A::CreateJoint { .. } | A::CreateLink { .. } => Some(seed),
            A::Move { instance, .. }
            | A::Ground { instance, .. }
            | A::RenameInstance { instance, .. }
            | A::SetOverride { instance, .. }
            | A::ResetOverride { instance, .. }
            | A::RemoveInstance { instance } => instance.id(),
            A::RepickSnap { joint, .. }
            | A::RenameJoint { joint, .. }
            | A::ChangeJointKind { joint, .. }
            | A::SetAxis { joint, .. }
            | A::FlipJoint { joint }
            | A::SetLimit { joint, .. }
            | A::ClearLimit { joint, .. }
            | A::DriveJoint { joint, .. }
            | A::RemoveJoint { joint }
            | A::SolveTogether { joint } => joint.id(),
            A::RenameLink { link, .. } | A::ReverseLink { link } | A::RemoveLink { link } => {
                link.id()
            }
        },
        Operation::SketchEdit { edit, .. } => match edit {
            S::Create { .. }
            | S::Point { .. }
            | S::Rectangle { .. }
            | S::Line { .. }
            | S::Circle { .. }
            | S::Arc { .. }
            | S::Ellipse { .. }
            | S::Constrain { .. } => Some(seed),
            S::Dimension { constraint, .. }
            | S::Expression { constraint, .. }
            | S::Keep { constraint, .. }
            | S::RemoveConstraint { constraint, .. }
            | S::PlaceDimension { constraint, .. } => constraint.id(),
            S::Construction { entity, .. } | S::Trim { entity, .. } | S::Extend { entity, .. } => {
                entity.id()
            }
            S::Plane { sketch, .. } | S::Offset { sketch, .. } => sketch.id(),
        },
        Operation::DrawingEdit { edit, .. } => match edit {
            D::StartSheet { .. }
            | D::AddBase { .. }
            | D::AddSide { .. }
            | D::AddNote { .. }
            | D::AddDimension { .. } => Some(seed),
            D::SetSheet { sheet, .. } | D::SetTitle { sheet, .. } => sheet.id(),
            D::EditView { view, .. } | D::DeleteView { view, .. } => view.id(),
            D::EditNote { note, .. } | D::DeleteNote { note, .. } => note.id(),
            D::RepickDimension { dimension, .. }
            | D::EditDimension { dimension, .. }
            | D::ConfirmDimension { dimension, .. }
            | D::DeleteDimension { dimension, .. } => dimension.id(),
        },
        Operation::ChangeExtrude { .. } => None,
    }
}

pub(super) fn check_group(
    view: &ProjectView,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
) -> Result<(), Error> {
    let (document, module) = match op {
        Operation::SketchEdit { document, .. } | Operation::PartEdit { document, .. } => {
            (*document, ModuleId::from_module::<ModelingModule>())
        }
        Operation::AssemblyEdit { document, .. } => {
            (*document, ModuleId::from_module::<AssemblyModule>())
        }
        Operation::DrawingEdit { document, .. } => {
            (*document, ModuleId::from_module::<DrawingModule>())
        }
        Operation::ChangeExtrude { .. } => return Err(Error::Invalid),
    };
    let document = DocumentId::from_uuid(document);
    let primary = view.open_document(document).ok_or(Error::Stale)?.primary();
    if view.owner_of(primary) != Some(document)
        || view.module_of(primary) != Some(module)
        || !allowed(group)
        || group.iter().any(|change| {
            matches!(change.transaction::<ModelingModule>(),
            Some((_, Part::Create(c))) if group.len() != 1 || c.id != seed)
        })
        || !match op {
            Operation::AssemblyEdit { edit, .. } => assembly::matches(view, edit, seed, group),
            Operation::PartEdit {
                edit:
                    edit @ (PartEdit::AddParameter { .. }
                    | PartEdit::EditParameter { .. }
                    | PartEdit::RemoveParameter { .. }
                    | PartEdit::RenameParameter { .. }),
                ..
            } => matches_parameter(view, primary, edit, seed, group),
            _ => group
                .iter()
                .all(|change| matches_operation(op, seed, change)),
        }
        || !group.iter().all(
            |c| matches!(c, Change::Transaction{id,..} if *id==primary && c.module()==Some(module)),
        )
    {
        return Err(Error::Denied);
    }
    Ok(())
}
