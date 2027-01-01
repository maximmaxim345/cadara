//! An ID can occur in two sketches, sheets or exploded views in one document.
//! Keep the originating object alongside each alias for scoped operations.
use super::{batch, Error, Operation, Uuid};
use design_tools::commands::Place;
use desktop_mcp::policy::{
    assembly_edit::{Edit as A, NumberField},
    datum::DatumInput,
    drawing_edit::Edit as D,
    part_edit::{Edit as P, SweepProfile},
    sketch_edit::{Edit as S, Target},
};
use modeling_module::operation::sketch_pattern::copy_id;
use std::collections::BTreeMap;
use texts::untranslated;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Step,
    Folder,
    Parameter,
    Material,
    Geometry(Uuid),
    Constraint(Uuid),
    Instance,
    InlinePart,
    Joint,
    Link,
    Explosion,
    Pattern,
    Motion(Uuid),
    Sheet,
    View(Uuid),
    Note(Uuid),
    PartsList(Uuid),
    Dimension(Uuid),
    Removed,
}

fn part(edit: &P, document: Uuid, seed: Uuid) -> Option<(Uuid, Kind)> {
    Some(match edit {
        P::Extrude { .. }
        | P::LinearPattern { .. }
        | P::CircularPattern { .. }
        | P::Mirror { .. }
        | P::Loft { .. }
        | P::Sweep { .. }
        | P::Combine { .. }
        | P::Move { .. }
        | P::Scale { .. }
        | P::Revolve { .. }
        | P::ThroughHole { .. }
        | P::Fillet { .. }
        | P::Chamfer { .. }
        | P::Shell { .. }
        | P::Datum { .. }
        | P::Hole { .. }
        | P::DeleteFace { .. }
        | P::OffsetFace { .. }
        | P::MoveFace { .. }
        | P::Draft { .. }
        | P::Thicken { .. }
        | P::Split { .. }
        | P::Rib { .. }
        | P::Coil { .. }
        | P::Thread { .. }
        | P::Gear { .. }
        | P::Lid { .. }
        | P::ContourFlange { .. }
        | P::Flange { .. }
        | P::ConvertToSheet { .. } => (seed, Kind::Step),
        P::Number { step, .. }
        | P::Expression { step, .. }
        | P::Rename { step, .. }
        | P::Suppress { step, .. }
        | P::Reorder { step, .. }
        | P::JoinFolder { step, .. }
        | P::EditDatum { step, .. }
        | P::EditReferenceImage { step, .. }
        | P::LeaveFolder { step } => (step.id()?, Kind::Step),
        P::Remove { step } => (step.id()?, Kind::Removed),
        P::Group { .. } => (seed, Kind::Folder),
        P::AddMaterial { .. } => (seed, Kind::Material),
        P::UseMaterial { material } => (*material, Kind::Material),
        P::EditMaterial { material, .. } => (material.id()?, Kind::Material),
        P::DeleteMaterial { material } => (material.id()?, Kind::Removed),
        P::AddParameter { .. } => (seed, Kind::Parameter),
        P::Ungroup { folder } => (folder.id()?, Kind::Removed),
        P::RenameFolder { folder, .. } | P::MoveFolder { folder, .. } => {
            (folder.id()?, Kind::Folder)
        }
        P::EditParameter { parameter, .. } | P::RenameParameter { parameter, .. } => {
            (parameter.id()?, Kind::Parameter)
        }
        P::RemoveParameter { parameter } => (parameter.id()?, Kind::Removed),
        P::SetFlatPattern { body_step, .. } | P::RenameBody { body_step, .. } => {
            (body_step.id()?, Kind::Step)
        }
        P::SetMaterial { body_steps, .. } | P::RemoveMaterial { body_steps } => {
            (body_steps.first()?.id()?, Kind::Step)
        }
        // The Part itself, which no later command names by an alias.
        P::SetUnits { .. } => (document, Kind::Removed),
    })
}

/// The kind of thing the names in `edit` stand for, for a command that names one kind only.
const fn taken(edit: &P) -> Kind {
    match edit {
        P::RenameFolder { .. } | P::Ungroup { .. } => Kind::Folder,
        P::EditParameter { .. } | P::RenameParameter { .. } | P::RemoveParameter { .. } => {
            Kind::Parameter
        }
        P::EditMaterial { .. } | P::DeleteMaterial { .. } => Kind::Material,
        P::Extrude { .. }
        | P::Revolve { .. }
        | P::LinearPattern { .. }
        | P::CircularPattern { .. }
        | P::Mirror { .. }
        | P::Loft { .. }
        | P::Sweep { .. }
        | P::Combine { .. }
        | P::Move { .. }
        | P::Scale { .. }
        | P::ThroughHole { .. }
        | P::Fillet { .. }
        | P::Chamfer { .. }
        | P::Shell { .. }
        | P::Datum { .. }
        | P::EditDatum { .. }
        | P::Number { .. }
        | P::Expression { .. }
        | P::Rename { .. }
        | P::Suppress { .. }
        | P::Remove { .. }
        | P::Reorder { .. }
        | P::Group { .. }
        | P::JoinFolder { .. }
        | P::LeaveFolder { .. }
        | P::MoveFolder { .. }
        | P::AddParameter { .. }
        | P::SetUnits { .. }
        | P::SetFlatPattern { .. }
        | P::RenameBody { .. }
        | P::SetMaterial { .. }
        | P::RemoveMaterial { .. }
        | P::AddMaterial { .. }
        | P::UseMaterial { .. }
        | P::EditReferenceImage { .. }
        | P::Hole { .. }
        | P::DeleteFace { .. }
        | P::OffsetFace { .. }
        | P::MoveFace { .. }
        | P::Draft { .. }
        | P::Thicken { .. }
        | P::Split { .. }
        | P::Rib { .. }
        | P::Coil { .. }
        | P::Thread { .. }
        | P::Gear { .. }
        | P::Lid { .. }
        | P::ContourFlange { .. }
        | P::Flange { .. }
        | P::ConvertToSheet { .. } => Kind::Step,
    }
}

/// What a number belongs to, the first when nothing else tells.
const fn numbered(field: NumberField) -> &'static [Kind] {
    match field {
        NumberField::XMm
        | NumberField::YMm
        | NumberField::ZMm
        | NumberField::RotateXDeg
        | NumberField::RotateYDeg
        | NumberField::RotateZDeg => &[Kind::Instance],
        NumberField::AngleDeg => &[Kind::Joint, Kind::Pattern],
        NumberField::Count | NumberField::SpacingMm => &[Kind::Pattern],
        NumberField::OffsetMm
        | NumberField::FirstAcrossMm
        | NumberField::SecondAcrossMm
        | NumberField::TiltDeg
        | NumberField::DirectionDeg => &[Kind::Joint],
    }
}

fn assembly(edit: &A, seed: Uuid) -> Option<(Uuid, Kind)> {
    Some(match edit {
        A::Insert { .. } | A::PlaceInline { .. } => (seed, Kind::Instance),
        A::CreateInline { .. } => (seed, Kind::InlinePart),
        A::RenameInline { inline_part, .. } => (inline_part.id()?, Kind::InlinePart),
        A::CreateJoint { .. } => (seed, Kind::Joint),
        A::CreateLink { .. } => (seed, Kind::Link),
        A::CreateExplosion { .. } | A::DuplicateExplosion { .. } | A::SuggestExplosion { .. } => {
            (seed, Kind::Explosion)
        }
        A::AddStep { explosion, .. } => (seed, Kind::Motion(explosion.id()?)),
        A::EditStep {
            explosion, step, ..
        }
        | A::ReorderStep {
            explosion, step, ..
        } => (step.id()?, Kind::Motion(explosion.id()?)),
        A::RemoveStep { step, .. } => (step.id()?, Kind::Removed),
        A::RenameExplosion { explosion, .. } | A::SetTrails { explosion, .. } => {
            (explosion.id()?, Kind::Explosion)
        }
        A::Move { instance, .. }
        | A::Ground { instance, .. }
        | A::RenameInstance { instance, .. }
        | A::SetOverride { instance, .. }
        | A::SetFlexible { instance, .. }
        | A::SetPosition { instance, .. }
        | A::ResetPosition { instance, .. }
        | A::ResetOverride { instance, .. } => (instance.id()?, Kind::Instance),
        A::AddParameter { .. } => (seed, Kind::Parameter),
        A::EditParameter { parameter, .. } | A::RenameParameter { parameter, .. } => {
            (parameter.id()?, Kind::Parameter)
        }
        A::RemoveParameter { parameter } => (parameter.id()?, Kind::Removed),
        A::SetExpression { item, field, .. } | A::ClearExpression { item, field } => {
            (item.id()?, *numbered(*field).first()?)
        }
        A::CreateLinearPattern { .. } | A::CreateCircularPattern { .. } | A::FillHoles { .. } => {
            (seed, Kind::Pattern)
        }
        A::EditPattern { pattern, .. }
        | A::ChangePatternKind { pattern, .. }
        | A::FlipPattern { pattern }
        | A::RenamePattern { pattern, .. }
        | A::LeaveOutCopies { pattern, .. }
        | A::RestoreCopies { pattern } => (pattern.id()?, Kind::Pattern),
        // The copy goes on as a placement under its ID.
        A::TakeOutCopy { copy, .. } => (*copy, Kind::Instance),
        A::RemovePattern { pattern } | A::BreakUpPattern { pattern } => {
            (pattern.id()?, Kind::Removed)
        }
        A::RemoveInstance { instance } => (instance.id()?, Kind::Removed),
        A::RepickSnap { joint, .. }
        | A::RenameJoint { joint, .. }
        | A::ChangeJointKind { joint, .. }
        | A::SetAxis { joint, .. }
        | A::FlipJoint { joint }
        | A::OtherFace { joint, .. }
        | A::SetLimit { joint, .. }
        | A::ClearLimit { joint, .. }
        | A::DriveJoint { joint, .. }
        | A::SolveTogether { joint } => (joint.id()?, Kind::Joint),
        A::RemoveJoint { joint } => (joint.id()?, Kind::Removed),
        A::RenameLink { link, .. }
        | A::ReverseLink { link }
        | A::EditLink { link, .. }
        | A::UseTeeth { link }
        | A::InterlockTeeth { link } => (link.id()?, Kind::Link),
        A::RemoveLink { link } => (link.id()?, Kind::Removed),
    })
}

fn sketch(edit: &S, seed: Uuid) -> Option<(Uuid, Kind)> {
    Some(match edit {
        S::Create { .. } => (seed, Kind::Step),
        S::Point { sketch, .. }
        | S::RoundProfile { sketch, .. }
        | S::RegularPolygon { sketch, .. }
        | S::Slot { sketch, .. }
        | S::Spline { sketch, .. }
        | S::Rectangle { sketch, .. }
        | S::Line { sketch, .. }
        | S::Circle { sketch, .. }
        | S::Arc { sketch, .. }
        | S::Ellipse { sketch, .. }
        | S::Pattern { sketch, .. }
        | S::Corner { sketch, .. }
        | S::Text { sketch, .. }
        | S::Project { sketch, .. } => (seed, Kind::Geometry(sketch.id()?)),
        S::Constrain { sketch, .. } | S::DrivenDimension { sketch, .. } => {
            (seed, Kind::Constraint(sketch.id()?))
        }
        S::Dimension {
            sketch, constraint, ..
        }
        | S::SetCoordinate {
            sketch, constraint, ..
        }
        | S::Expression {
            sketch, constraint, ..
        }
        | S::Keep { sketch, constraint }
        | S::PlaceDimension {
            sketch, constraint, ..
        } => (constraint.id()?, Kind::Constraint(sketch.id()?)),
        S::RemoveConstraint { constraint, .. } => (constraint.id()?, Kind::Removed),
        S::MovePoint { sketch, point, .. }
        | S::ReleaseFix {
            sketch,
            geometry: point,
        }
        | S::Construction {
            sketch,
            entity: point,
            ..
        }
        | S::Trim {
            sketch,
            entity: point,
            ..
        }
        | S::Extend {
            sketch,
            entity: point,
            ..
        } => (point.id()?, Kind::Geometry(sketch.id()?)),
        S::Plane { sketch, .. } | S::Offset { sketch, .. } => (sketch.id()?, Kind::Step),
        S::Transform {
            sketch,
            geometry,
            copy,
            ..
        } => {
            let first = geometry.first()?.id()?;
            let id = if *copy {
                copy_id(seed, first, 1)
            } else {
                first
            };
            (id, Kind::Geometry(sketch.id()?))
        }
        S::Delete { geometry, .. } => (geometry.first()?.id()?, Kind::Removed),
        S::ReleaseCorner { fillet, .. } => (fillet.id()?, Kind::Removed),
        S::Resize {
            sketch,
            entity: item,
            ..
        }
        | S::EditPattern {
            sketch,
            pattern: item,
            ..
        }
        | S::EditCorner {
            sketch,
            fillet: item,
            ..
        }
        | S::EditText {
            sketch, text: item, ..
        } => (item.id()?, Kind::Geometry(sketch.id()?)),
    })
}

fn drawing(edit: &D, seed: Uuid) -> Option<(Uuid, Kind)> {
    Some(match edit {
        D::StartSheet { .. } | D::AddSheet { .. } => (seed, Kind::Sheet),
        D::AddBase { sheet, .. } | D::AddSide { sheet, .. } | D::AddSection { sheet, .. } => {
            (seed, Kind::View(sheet.id()?))
        }
        D::AddNote { sheet, .. } => (seed, Kind::Note(sheet.id()?)),
        D::AddPartsList { sheet, .. } => (seed, Kind::PartsList(sheet.id()?)),
        D::AddDimension { sheet, .. } => (seed, Kind::Dimension(sheet.id()?)),
        D::SetSheet { sheet, .. }
        | D::SetTitle { sheet, .. }
        | D::RenameSheet { sheet, .. }
        | D::MoveSheet { sheet, .. } => (sheet.id()?, Kind::Sheet),
        D::EditView { sheet, view, .. } | D::SetExplosion { sheet, view, .. } => {
            (view.id()?, Kind::View(sheet.id()?))
        }
        D::DeleteView { view, .. } => (view.id()?, Kind::Removed),
        D::EditNote { sheet, note, .. } => (note.id()?, Kind::Note(sheet.id()?)),
        D::DeleteNote { note, .. } => (note.id()?, Kind::Removed),
        D::EditPartsList {
            sheet, parts_list, ..
        } => (parts_list.id()?, Kind::PartsList(sheet.id()?)),
        D::DeletePartsList { parts_list, .. } => (parts_list.id()?, Kind::Removed),
        D::RepickDimension {
            sheet, dimension, ..
        }
        | D::EditDimension {
            sheet, dimension, ..
        }
        | D::ConfirmDimension {
            sheet, dimension, ..
        } => (dimension.id()?, Kind::Dimension(sheet.id()?)),
        D::DeleteDimension { dimension, .. } => (dimension.id()?, Kind::Removed),
    })
}

fn output(op: &Operation, seed: Uuid) -> Option<(Uuid, Kind)> {
    match op {
        Operation::PartEdit { document, edit, .. } => part(edit, *document, seed),
        Operation::AssemblyEdit { edit, .. } => assembly(edit, seed),
        Operation::SketchEdit { edit, .. } => sketch(edit, seed),
        Operation::DrawingEdit { edit, .. } => drawing(edit, seed),
        Operation::ChangeExtrude { .. } => None,
    }
}

pub(super) fn output_id(op: &Operation, seed: Uuid) -> Option<Uuid> {
    output(op, seed).map(|(id, _)| id)
}

#[derive(Default)]
pub(super) struct Aliases {
    names: BTreeMap<String, (Place, Uuid)>,
    kinds: BTreeMap<String, Kind>,
}

impl Aliases {
    fn named(&self, alias: &str, expected: Kind) -> Option<Uuid> {
        if self.kinds.get(alias) != Some(&expected) {
            return None;
        }
        self.names.get(alias).map(|(_, id)| *id)
    }

    fn id(&self, target: &Target, expected: Kind) -> Option<Uuid> {
        match target {
            Target::Id(id) => Some(*id),
            Target::Named { alias } => self.named(alias, expected),
        }
    }

    // A line or point of a sketch belongs to the sketch named with it.
    fn datum_inputs(&self, inputs: &[DatumInput]) -> bool {
        inputs.iter().all(|input| match input {
            DatumInput::Plane { .. } | DatumInput::Axis { .. } | DatumInput::Pick { .. } => true,
            DatumInput::Datum { step } => self.id(step, Kind::Step).is_some(),
            DatumInput::SketchItem { sketch, item } => self
                .id(sketch, Kind::Step)
                .is_some_and(|sketch| self.id(item, Kind::Geometry(sketch)).is_some()),
        })
    }

    fn sketch_inputs(&self, edit: &S) -> bool {
        // Resolve the containing step first. Every other target, including
        // every operand of a geometric relation, belongs to that sketch.
        let mut edit = edit.clone();
        let (sketch, child): (_, fn(Uuid) -> Kind) = match &mut edit {
            S::Create { datum, .. } => {
                return datum
                    .as_ref()
                    .is_none_or(|d| self.id(d, Kind::Step).is_some())
            }
            S::Plane { sketch, datum, .. } => {
                return [Some(&*sketch), datum.as_ref()]
                    .into_iter()
                    .flatten()
                    .all(|step| self.id(step, Kind::Step).is_some())
            }
            S::Dimension { sketch, .. }
            | S::Expression { sketch, .. }
            | S::SetCoordinate { sketch, .. }
            | S::Keep { sketch, .. }
            | S::RemoveConstraint { sketch, .. }
            | S::PlaceDimension { sketch, .. } => (sketch, Kind::Constraint),
            S::Point { sketch, .. }
            | S::MovePoint { sketch, .. }
            | S::ReleaseFix { sketch, .. }
            | S::Rectangle { sketch, .. }
            | S::RoundProfile { sketch, .. }
            | S::RegularPolygon { sketch, .. }
            | S::Slot { sketch, .. }
            | S::Spline { sketch, .. }
            | S::Line { sketch, .. }
            | S::Circle { sketch, .. }
            | S::Arc { sketch, .. }
            | S::Ellipse { sketch, .. }
            | S::Constrain { sketch, .. }
            | S::Construction { sketch, .. }
            | S::Trim { sketch, .. }
            | S::Extend { sketch, .. }
            | S::Offset { sketch, .. }
            | S::Delete { sketch, .. }
            | S::Resize { sketch, .. }
            | S::Pattern { sketch, .. }
            | S::EditPattern { sketch, .. }
            | S::Corner { sketch, .. }
            | S::EditCorner { sketch, .. }
            | S::ReleaseCorner { sketch, .. }
            | S::Transform { sketch, .. }
            | S::DrivenDimension { sketch, .. }
            | S::Text { sketch, .. }
            | S::EditText { sketch, .. }
            | S::Project { sketch, .. } => (sketch, Kind::Geometry),
        };
        let Some(id) = self.id(sketch, Kind::Step) else {
            return false;
        };
        *sketch = Target::Id(id);
        edit.resolve(|alias| self.named(alias, child(id)))
    }

    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn assembly_inputs(&self, edit: &A) -> bool {
        let placement = |t| self.id(t, Kind::Instance).is_some();
        let copying = |t| self.id(t, Kind::Pattern).is_some();
        // A pattern copies placements and earlier patterns.
        let copied = |t| placement(t) || copying(t);
        let explosion = |t| self.id(t, Kind::Explosion);
        let joint = |t| self.id(t, Kind::Joint).is_some();
        let motion = |owner, target| {
            explosion(owner).is_some_and(|id| self.id(target, Kind::Motion(id)).is_some())
        };
        match edit {
            A::CreateExplosion { instances, .. } => instances.iter().all(placement),
            A::AddStep {
                explosion: owner,
                instances,
                ..
            } => explosion(owner).is_some() && instances.iter().all(placement),
            A::EditStep {
                explosion,
                step,
                instances,
                ..
            } => motion(explosion, step) && instances.iter().all(placement),
            A::RemoveStep { explosion, step } => motion(explosion, step),
            A::ReorderStep {
                explosion,
                step,
                before,
            } => {
                let before = before.as_ref();
                motion(explosion, step) && before.is_none_or(|next| motion(explosion, next))
            }
            A::DuplicateExplosion { explosion: owner }
            | A::SetTrails {
                explosion: owner, ..
            }
            | A::RenameExplosion {
                explosion: owner, ..
            } => explosion(owner).is_some(),
            A::Insert {
                source_document, ..
            } => source_document.id().is_some(),
            A::Move { instance, .. }
            | A::RenameInstance { instance, .. }
            | A::SetOverride { instance, .. }
            | A::ResetOverride { instance, .. }
            | A::SetFlexible { instance, .. }
            | A::SetPosition { instance, .. }
            | A::ResetPosition { instance, .. }
            | A::Ground { instance, .. }
            | A::RemoveInstance { instance } => placement(instance),
            A::AddParameter { .. } | A::SuggestExplosion { .. } | A::CreateInline { .. } => true,
            A::PlaceInline { inline_part, .. } | A::RenameInline { inline_part, .. } => {
                self.id(inline_part, Kind::InlinePart).is_some()
            }
            A::EditParameter { parameter, .. }
            | A::RenameParameter { parameter, .. }
            | A::RemoveParameter { parameter } => self.id(parameter, Kind::Parameter).is_some(),
            A::SetExpression { item, field, .. } | A::ClearExpression { item, field } => {
                let mut kinds = numbered(*field).iter();
                kinds.any(|kind| self.id(item, *kind).is_some())
            }
            A::CreateLinearPattern { items, .. }
            | A::CreateCircularPattern { items, .. }
            | A::FillHoles { items } => items.iter().all(copied),
            A::EditPattern { pattern, items, .. } => {
                copying(pattern) && items.iter().flatten().all(copied)
            }
            A::ChangePatternKind { pattern, .. }
            | A::FlipPattern { pattern }
            | A::RenamePattern { pattern, .. }
            | A::RemovePattern { pattern }
            | A::LeaveOutCopies { pattern, .. }
            | A::RestoreCopies { pattern }
            | A::TakeOutCopy { pattern, .. }
            | A::BreakUpPattern { pattern } => copying(pattern),
            A::CreateJoint { first, second, .. } => placement(first) && placement(second),
            A::DriveJoint {
                joint: owner,
                check_pair,
                ..
            } => joint(owner) && check_pair.iter().flatten().all(placement),
            A::RepickSnap {
                joint: owner,
                instance,
                ..
            } => joint(owner) && placement(instance),
            A::CreateLink { sides, .. } => sides.iter().all(|side| joint(&side.joint)),
            A::RenameLink { link, .. }
            | A::ReverseLink { link }
            | A::EditLink { link, .. }
            | A::UseTeeth { link }
            | A::InterlockTeeth { link }
            | A::RemoveLink { link } => self.id(link, Kind::Link).is_some(),
            A::RenameJoint { joint: owner, .. }
            | A::ChangeJointKind { joint: owner, .. }
            | A::SetAxis { joint: owner, .. }
            | A::FlipJoint { joint: owner }
            | A::OtherFace { joint: owner, .. }
            | A::SetLimit { joint: owner, .. }
            | A::ClearLimit { joint: owner, .. }
            | A::RemoveJoint { joint: owner }
            | A::SolveTogether { joint: owner } => joint(owner),
        }
    }

    fn drawing_inputs(&self, edit: &D) -> bool {
        let Some(sheet) = edit.sheet() else {
            return true;
        };
        let Some(id) = self.id(sheet, Kind::Sheet) else {
            return false;
        };
        match edit {
            D::EditNote { note, .. } | D::DeleteNote { note, .. } => {
                self.id(note, Kind::Note(id)).is_some()
            }
            D::EditPartsList { parts_list, .. } | D::DeletePartsList { parts_list, .. } => {
                self.id(parts_list, Kind::PartsList(id)).is_some()
            }
            D::AddDimension { view, .. }
            | D::AddPartsList { view, .. }
            | D::AddSide { parent: view, .. }
            | D::AddSection { parent: view, .. }
            | D::SetExplosion { view, .. }
            | D::EditView { view, .. }
            | D::DeleteView { view, .. } => self.id(view, Kind::View(id)).is_some(),
            D::RepickDimension { dimension, .. }
            | D::EditDimension { dimension, .. }
            | D::ConfirmDimension { dimension, .. }
            | D::DeleteDimension { dimension, .. } => {
                self.id(dimension, Kind::Dimension(id)).is_some()
            }
            D::StartSheet { .. }
            | D::AddSheet { .. }
            | D::SetSheet { .. }
            | D::SetTitle { .. }
            | D::RenameSheet { .. }
            | D::MoveSheet { .. }
            | D::AddBase { .. }
            | D::AddNote { .. } => true,
        }
    }

    fn inputs(&self, op: &Operation) -> bool {
        match op {
            Operation::PartEdit {
                edit:
                    P::Sweep {
                        path_sketch,
                        path,
                        profile,
                        ..
                    },
                ..
            } => {
                let Some(owner) = self.id(path_sketch, Kind::Step) else {
                    return false;
                };
                path.iter()
                    .all(|curve| self.id(curve, Kind::Geometry(owner)).is_some())
                    && match profile {
                        SweepProfile::Round { .. } => true,
                        SweepProfile::Sketch { sketch } => self.id(sketch, Kind::Step).is_some(),
                    }
            }
            Operation::PartEdit {
                edit: P::Datum { inputs, .. },
                ..
            } => self.datum_inputs(inputs),
            Operation::PartEdit {
                edit: P::EditDatum { step, inputs, .. },
                ..
            } => self.id(step, Kind::Step).is_some() && self.datum_inputs(inputs),
            Operation::PartEdit {
                edit:
                    P::SetMaterial {
                        body_steps,
                        material,
                    },
                ..
            } => {
                let mut bodies = body_steps.iter();
                self.id(material, Kind::Material).is_some()
                    && bodies.all(|body| self.id(body, Kind::Step).is_some())
            }
            // These name a step and a folder.
            Operation::PartEdit {
                edit: P::JoinFolder { step, folder },
                ..
            } => self.id(step, Kind::Step).is_some() && self.id(folder, Kind::Folder).is_some(),
            Operation::PartEdit {
                edit: P::MoveFolder { folder, before },
                ..
            } => {
                let step = |before| self.id(before, Kind::Step).is_some();
                self.id(folder, Kind::Folder).is_some() && before.as_ref().is_none_or(step)
            }
            Operation::PartEdit { edit, .. } if edit.drawn_in().is_some() => {
                let sketch = edit.drawn_in().and_then(|owner| self.id(owner, Kind::Step));
                let Some(owner) = sketch else {
                    return false;
                };
                let input = |alias: &str| {
                    let step = self.named(alias, Kind::Step);
                    step.or_else(|| self.named(alias, Kind::Geometry(owner)))
                };
                edit.clone().resolve(input)
            }
            Operation::PartEdit { edit, .. } => {
                edit.clone().resolve(|alias| self.named(alias, taken(edit)))
            }
            Operation::SketchEdit { edit, .. } => self.sketch_inputs(edit),
            Operation::AssemblyEdit { edit, .. } => self.assembly_inputs(edit),
            Operation::DrawingEdit { edit, .. } => self.drawing_inputs(edit),
            Operation::ChangeExtrude { .. } => false,
        }
    }

    pub(super) fn check(
        &mut self,
        raw: &Operation,
        op: &Operation,
        seed: Uuid,
        actual: Uuid,
    ) -> Result<(), Error> {
        let mut requested = raw.clone();
        let (_, name) = batch::resolve(&self.names, &mut requested)?;
        let (id, kind) = output(&requested, seed).ok_or(Error::Denied)?;
        if requested != *op || id != actual {
            return Err(Error::Denied);
        }
        let part = raw.inline_part();
        let modeled = part.is_none_or(|part| self.id(part, Kind::InlinePart).is_some());
        if !(self.names.is_empty() || modeled && self.inputs(raw)) {
            return Err(Error::input(untranslated("A name of an earlier output stands where another kind of thing belongs. A step takes a step, a material a material, and a point or curve one drawn in the same sketch.")));
        }
        if let Some(name) = name {
            self.kinds.insert(name.clone(), kind);
            self.names.insert(name, (batch::scope(op), id));
        }
        Ok(())
    }
}
