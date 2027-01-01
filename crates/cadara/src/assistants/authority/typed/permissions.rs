//! Validate each planned group against its operation and the data it edits.
use super::{
    same, Assembly, AssemblyModule, Change, DocumentId, DrawingModule, Error, ModelCache,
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
pub(super) use receipts::{check_replacements, only_materials};
#[path = "views.rs"]
mod views;
use assembly_module::{
    assembly::{Instance, InstanceTarget},
    number::Expressions,
};
use design_tools::{assembly_edit::Picked, part_edit::plan_library, BranchLibrary, LibraryWrite};
use desktop_mcp::policy::{drawing_edit::Edit as DrawingEdit, part_edit::Edit as PartEdit};
use effects::Declared;
use modeling_module::expression::ParameterOverrides;
use project::{DataId, ModuleId};
use uuid::Uuid;

#[allow(clippy::too_many_lines, reason = "one arm per kind of write")]
fn permitted(change: &Change) -> bool {
    if !matches!(change, Change::Transaction { .. }) {
        return false;
    }
    if let Some((_, tx)) = change.transaction::<ModelingModule>() {
        use modeling_module::{
            number::Input,
            operation::{
                extrude::ExtrudeChange,
                reference_image::ReferenceImageChange,
                revolve::RevolveChange,
                sketch::{Sketch, SketchChange as S, SketchPlane},
                ModelingChange, ModelingOperation,
            },
        };
        return match tx {
            Part::Create(c) => match &c.operation {
                ModelingOperation::Sketch(s) => {
                    (match s.plane.base() {
                        SketchPlane::World(_) => true,
                        SketchPlane::Datum(step) => !step.is_nil() && *step != c.id,
                        SketchPlane::Face { .. } | SketchPlane::Offset { .. } => false,
                    }) && desktop_mcp::policy::sketch_edit::coordinate(s.plane.offset())
                        && *s
                            == Sketch {
                                plane: s.plane.clone(),
                                ..Sketch::default()
                            }
                }
                _ => modeling::solid(c),
            },
            // These features accept picks on creation only. A number edit
            // cannot change the profile input or replace the axis.
            Part::Edit { change, .. } => !matches!(
                change,
                // Whole places come from old builds only. No change of an image names a file.
                ModelingChange::ReferenceImage(ReferenceImageChange::SetPlacement { .. })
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
            // The other inputs of a formula, and what no command writes.
            Part::SetExpression { .. } | Part::ReplaceReferences { .. } | Part::ClearBody(_) => {
                false
            }
        };
    }
    if let Some((_, tx)) = change.transaction::<AssemblyModule>() {
        return match tx {
            Assembly::AddExplosion(_) | Assembly::EditExplosion { .. } => explosions::permitted(tx),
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
            // Only right after the data of the part, see `parts_come_whole`.
            | Assembly::AddInlinePart(_) => true,
            // No command writes these.
            Assembly::RemoveExplosion(_)
            | Assembly::RemoveInlinePart(_)
            | Assembly::SetLengthUnit(_)
            | Assembly::SetAngleUnit(_)
            | Assembly::AddFile(_)
            | Assembly::ReplaceFile(_) => false,
        };
    }
    change
        .transaction::<DrawingModule>()
        .is_some_and(|(_, tx)| views::permitted(tx))
}

/// A part a command makes in an Assembly.
struct NewPart {
    id: DataId,
    host: DataId,
    owner: DocumentId,
}

impl NewPart {
    /// Reads the three writes a new part comes with: its data, its entry in the list of the
    /// Assembly and its one placement there, which has nothing of its own but where it stands.
    fn first_of(changes: &[Change]) -> Option<Self> {
        let [Change::CreateData {
            id,
            module,
            owner: Some(owner),
        }, listed @ Change::Transaction { .. }, placed @ Change::Transaction { .. }, ..] = changes
        else {
            return None;
        };
        let (host, Assembly::AddInlinePart(part)) = listed.transaction::<AssemblyModule>()? else {
            return None;
        };
        let (on, Assembly::AddInstance(item)) = placed.transaction::<AssemblyModule>()? else {
            return None;
        };
        let bare = Instance {
            id: item.id,
            source: *id,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: 1,
            placement: item.placement,
            grounded: item.grounded,
            expressions: Expressions::default(),
            overrides: ParameterOverrides::default(),
            origin: None,
            flexible: None,
        };
        (*module == ModuleId::from_module::<ModelingModule>()
            && !id.uuid().is_nil()
            && !item.id.is_nil()
            && !part.name.trim().is_empty()
            && part.data == *id
            && on == host
            && *item == bare)
            .then_some(Self {
                id: *id,
                host,
                owner: *owner,
            })
    }
}

/// Whether new data is only a part that its Assembly lists and places right away, and an Assembly
/// lists no other data.
fn parts_come_whole(changes: &[Change]) -> bool {
    changes.iter().enumerate().all(|(index, change)| {
        if matches!(change, Change::CreateData { .. }) {
            return NewPart::first_of(&changes[index..]).is_some();
        }
        let Some((_, Assembly::AddInlinePart(part))) = change.transaction::<AssemblyModule>()
        else {
            return true;
        };
        let made = index.checked_sub(1).map(|before| &changes[before]);
        matches!(made, Some(Change::CreateData { id, .. }) if *id == part.data)
    })
}

pub(in super::super) fn allowed(library: BranchLibrary, changes: &[Change]) -> bool {
    let fits = |change: &Change| match library.write(change) {
        Some(LibraryWrite::Create) => true,
        Some(LibraryWrite::Change(change)) => change.check().is_ok(),
        None => matches!(change, Change::CreateData { .. }) || permitted(change),
    };
    (1..=MAX_WRITES).contains(&changes.len())
        && changes.iter().all(fits)
        && parts_come_whole(changes)
}

// Beyond the declared parameter: its expression as older steps read it and
// what the copies settle to.
// A parameter can affect older sketches with nested copies. Recompute the
// exact ordered SettleCopies suffix on the pre-operation data, never grant
// a parameter edit general permission to write sketches.
fn matches_parameter(
    view: &ProjectView,
    data: DataId,
    edit: &PartEdit,
    seed: Uuid,
    group: &[Change],
) -> bool {
    use modeling_module::{
        expression::{parameter_literal, Expression, Parameter, Units},
        tool::parameters::ParameterTool,
    };
    use module::DataSection;

    let Some(part) = view.open_data_by_id::<ModelingModule>(data) else {
        return false;
    };
    let outer = model_cache::outer_parameters(view, data);
    let parameters = part.persistent.parameters();
    let stored = |id, name: &str, expression: &str| {
        let given = Parameter {
            id,
            name: name.to_owned(),
            expression: Expression::new(expression, Units::default()),
        };
        let fitted = ParameterTool::new(part.persistent, &outer, None).fitted(&given);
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
                    let Some(literal) = parameter_literal(&old.name, &parameters.scoped(&outer))
                    else {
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
    let expected = part.persistent.settled(vec![direct]);
    let mut after = part.persistent.clone();
    for tx in &expected {
        after.apply(tx.clone());
    }
    // The planner refuses one with a reason.
    if design_tools::part_edit::hidden_name(part.persistent, &after, &outer).is_some() {
        return false;
    }
    expected.len() == group.len()
        && expected
            .iter()
            .zip(group)
            .all(|(tx, change)| change.transaction::<ModelingModule>() == Some((data, tx)))
}

/// What a group is checked against: the project with the groups before it.
pub(super) struct Before<'a> {
    pub project: &'a Project,
    pub view: &'a ProjectView,
    pub cache: &'a ModelCache,
    pub picked: Picked<'a>,
}

/// What a declaration cannot say about a group that keeps to it, which only
/// [`effects::declared`] hands out. A new command has to be named here with the
/// check it needs.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn proven(
    before: &Before<'_>,
    (document, data): (DocumentId, DataId),
    op: &Operation,
    seed: Uuid,
    group: &Declared,
) -> bool {
    let (view, cache, keys) = (before.view, before.cache, before.picked.keys);
    let group = group.changes();
    match op {
        Operation::AssemblyEdit { edit, .. } => {
            assembly::matches(before, document.uuid(), edit, seed, group)
        }
        Operation::SketchEdit { .. } => modeling::matches(view, cache, data, op, seed, group, keys),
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
            | PartEdit::EditReferenceImage { .. }
            | PartEdit::SetFlatPattern { .. }
            | PartEdit::RenameBody { .. }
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
            | PartEdit::ConvertToSheet { .. }
            | PartEdit::Fillet { .. }
            | PartEdit::Chamfer { .. }
            | PartEdit::Shell { .. } => modeling::matches(view, cache, data, op, seed, group, keys),
            // The declaration lets it add only the material as it is.
            PartEdit::SetMaterial { .. } => {
                let part = beside_library(BranchLibrary::of(before.project), group);
                modeling::matches(view, cache, data, op, seed, &part, keys)
            }
            PartEdit::AddMaterial { .. }
            | PartEdit::UseMaterial { .. }
            | PartEdit::EditMaterial { .. }
            | PartEdit::DeleteMaterial { .. } => {
                let library = BranchLibrary::of(before.project);
                plan_library(view, library, edit, seed).is_ok_and(|plan| {
                    plan.writes.len() == group.len()
                        && plan.writes.iter().zip(group).all(|(a, b)| same(a, b))
                })
            }
            PartEdit::AddParameter { .. }
            | PartEdit::EditParameter { .. }
            | PartEdit::RemoveParameter { .. }
            | PartEdit::RenameParameter { .. } => matches_parameter(view, data, edit, seed, group),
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
            DrawingEdit::AddPartsList { .. } | DrawingEdit::EditPartsList { .. } => {
                views::numbered(view, cache, document, group)
            }
            // Places and what a dimension measures are not compared with the
            // command, only that they belong to its item. Its tolerance and
            // text and the letter of a section are, by what the command
            // declares.
            DrawingEdit::SetSheet { .. }
            | DrawingEdit::SetTitle { .. }
            | DrawingEdit::RenameSheet { .. }
            | DrawingEdit::MoveSheet { .. }
            | DrawingEdit::AddNote { .. }
            | DrawingEdit::EditNote { .. }
            | DrawingEdit::DeleteNote { .. }
            | DrawingEdit::DeletePartsList { .. }
            | DrawingEdit::AddBase { .. }
            | DrawingEdit::AddSide { .. }
            | DrawingEdit::AddSection { .. }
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

/// The writes of `group` that aren't for the material library.
fn beside_library(library: BranchLibrary, group: &[Change]) -> Vec<Change> {
    let part = group.iter().filter(|write| library.write(write).is_none());
    part.cloned().collect()
}

pub(super) fn check_group(
    before: &Before<'_>,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
) -> Result<(), Error> {
    let view = before.view;
    if matches!(op, Operation::ChangeExtrude { .. }) {
        return Err(Error::Invalid);
    }
    let (document, inline_part) = op.place();
    let data = design_tools::edited(view, document, inline_part).ok_or(Error::Stale)?;
    let document = DocumentId::from_uuid(document);
    let library = BranchLibrary::of(before.project);
    if !allowed(library, group) {
        return Err(Error::Denied);
    }
    let declared = effects::declared(view, library, op, seed, group).ok_or(Error::Denied)?;
    let proven = || proven(before, (document, data), op, seed, &declared);
    if !before.cache.trying(data, proven) {
        return Err(Error::Denied);
    }
    // A material changes nothing a model is built from.
    let material = matches!(op, Operation::PartEdit { edit, .. } if edit.writes_library());
    if !material && view.open_data_by_id::<ModelingModule>(data).is_some() {
        before.cache.trying(data, || {
            modeling::check_budget(view, data, &beside_library(library, group))
        })?;
    }
    Ok(())
}
