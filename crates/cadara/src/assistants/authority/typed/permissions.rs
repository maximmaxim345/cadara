//! Validate each planned group against its operation and primary data.
use super::{
    Assembly, AssemblyModule, Change, DocumentId, DrawingModule, Error, ModelingModule, Operation,
    Part, ProjectView, MAX_WRITES,
};
use project::ModuleId;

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
    use desktop_mcp::policy::part_edit::Edit as PartEdit;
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
        (PartEdit::Remove { step }, Part::Delete(d)) => step.id().is_none_or(|id| id == d.id),
        (PartEdit::Rename { step, name }, Part::Rename(r)) => {
            step.id().is_none_or(|id| id == r.id) && *name == r.new_name
        }
        (
            PartEdit::Suppress { step, suppressed },
            Part::Suppress {
                step_id,
                suppressed: flag,
            },
        ) => step.id().is_none_or(|id| id == *step_id) && suppressed == flag,
        (
            PartEdit::Number { .. } | PartEdit::Expression { .. },
            Part::Edit { .. } | Part::SetExpression { .. } | Part::MarkPieces { .. },
        )
        | (PartEdit::Reorder { .. }, Part::Reorder(_))
        | (PartEdit::Group { .. }, Part::Group { .. })
        | (PartEdit::Ungroup { .. }, Part::Ungroup { .. })
        | (PartEdit::RenameFolder { .. }, Part::RenameFolder { .. })
        | (PartEdit::AddParameter { .. } | PartEdit::EditParameter { .. }, Part::SetParameter(_))
        | (PartEdit::RemoveParameter { .. }, Part::DeleteParameter { .. })
        | (PartEdit::RenameParameter { .. }, Part::RenameParameter { .. }) => true,
        _ => false,
    }
}

fn matches_operation(op: &Operation, change: &Change) -> bool {
    use desktop_mcp::policy::{
        assembly_edit::Edit as AssemblyEdit, drawing_edit::Edit as DrawingEdit,
        sketch_edit::Edit as SketchEdit,
    };
    use drawing_module::DrawingTransaction as Drawing;
    use modeling_module::operation::{ModelingChange, ModelingOperation as Feature};
    match op {
        Operation::SketchEdit { edit, .. } => {
            change
                .transaction::<ModelingModule>()
                .is_some_and(|(_, tx)| match (edit, tx) {
                    (SketchEdit::Create { .. }, Part::Create(created)) => {
                        matches!(created.operation, Feature::Sketch(_))
                    }
                    (SketchEdit::Create { .. }, _) => false,
                    (
                        _,
                        Part::Edit {
                            change: ModelingChange::Sketch(_),
                            ..
                        }
                        | Part::SetExpression { .. },
                    ) => true,
                    _ => false,
                })
        }
        Operation::PartEdit { edit, .. } => change
            .transaction::<ModelingModule>()
            .is_some_and(|(_, tx)| matches_part(edit, tx)),
        Operation::AssemblyEdit { edit, .. } => {
            change
                .transaction::<AssemblyModule>()
                .is_some_and(|(_, tx)| match tx {
                    Assembly::AddInstance(i) => {
                        matches!(edit, AssemblyEdit::Insert { .. }) && i.origin.is_none()
                    }
                    Assembly::AddJoint(_) => matches!(edit, AssemblyEdit::CreateJoint { .. }),
                    Assembly::AddMotionLink(_) => matches!(edit, AssemblyEdit::CreateLink { .. }),
                    Assembly::RemoveInstance(_) => {
                        matches!(edit, AssemblyEdit::RemoveInstance { .. })
                    }
                    Assembly::RemoveJoint(_) => matches!(
                        edit,
                        AssemblyEdit::RemoveInstance { .. } | AssemblyEdit::RemoveJoint { .. }
                    ),
                    Assembly::RemoveMotionLink(_) => matches!(
                        edit,
                        AssemblyEdit::RemoveInstance { .. }
                            | AssemblyEdit::RemoveJoint { .. }
                            | AssemblyEdit::RemoveLink { .. }
                    ),
                    _ => true,
                })
        }
        Operation::DrawingEdit { edit, .. } => {
            change
                .transaction::<DrawingModule>()
                .is_some_and(|(_, tx)| match tx {
                    Drawing::AddSheet(_) => matches!(edit, DrawingEdit::StartSheet { .. }),
                    Drawing::RemoveSheet(_) => false,
                    Drawing::AddNote { .. } => matches!(edit, DrawingEdit::AddNote { .. }),
                    Drawing::AddDimension(_) => matches!(edit, DrawingEdit::AddDimension { .. }),
                    Drawing::AddView { .. } => matches!(
                        edit,
                        DrawingEdit::StartSheet { .. }
                            | DrawingEdit::AddBase { .. }
                            | DrawingEdit::AddSide { .. }
                    ),
                    Drawing::RemoveView(_) => matches!(edit, DrawingEdit::DeleteView { .. }),
                    Drawing::RemoveDimension(_) => matches!(
                        edit,
                        DrawingEdit::DeleteDimension { .. } | DrawingEdit::DeleteView { .. }
                    ),
                    Drawing::RemoveNote(_) => matches!(edit, DrawingEdit::DeleteNote { .. }),
                    _ => true,
                })
        }
        Operation::ChangeExtrude { .. } => false,
    }
}

pub(super) fn check_group(
    view: &ProjectView,
    op: &Operation,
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
        || !group.iter().all(|change| matches_operation(op, change))
        || !group.iter().all(
            |c| matches!(c, Change::Transaction{id,..} if *id==primary && c.module()==Some(module)),
        )
    {
        return Err(Error::Denied);
    }
    Ok(())
}
