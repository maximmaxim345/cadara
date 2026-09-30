use super::ModelingTransaction;
use crate::operation::chamfer::ChamferChange;
use crate::operation::datum::DatumChange;
use crate::operation::extrude::ExtrudeChange;
use crate::operation::fillet::FilletChange;
use crate::operation::hole::HoleChange;
use crate::operation::insert::InsertChange;
use crate::operation::joint::JointChange;
use crate::operation::loft::LoftChange;
use crate::operation::pattern::PatternChange;
use crate::operation::revolve::RevolveChange;
use crate::operation::shell::ShellChange;
use crate::operation::sketch::{SketchChange, SketchEntity};
use crate::operation::sweep::SweepChange;

pub(super) fn undo_name(args: &ModelingTransaction) -> String {
    match args {
        ModelingTransaction::Create(_) => "Create".into(),
        ModelingTransaction::Delete(_) => "Delete".into(),
        ModelingTransaction::Rename(_) => "Rename".into(),
        ModelingTransaction::RenameBody(_) => "Rename part".into(),
        ModelingTransaction::Reorder(_) => "Reorder".into(),
        ModelingTransaction::SetExpression { .. } => "Set expression".into(),
        ModelingTransaction::SetParameter(_) => "Set parameter".into(),
        ModelingTransaction::RenameParameter { .. } => "Rename parameter".into(),
        ModelingTransaction::DeleteParameter { .. } => "Delete parameter".into(),
        ModelingTransaction::SetUnits(_) => "Set units".into(),
        ModelingTransaction::EditSketch { change, .. } => sketch_undo_name(change),
        ModelingTransaction::EditExtrude { change, .. } => extrude_undo_name(change),
        ModelingTransaction::EditFillet { change, .. } => fillet_undo_name(change),
        ModelingTransaction::EditDatum { change, .. } => match change {
            DatumChange::SetBase(_) => "Set base".into(),
            DatumChange::SetOffset(_) => "Set offset".into(),
        },
        ModelingTransaction::EditChamfer { change, .. } => match change {
            ChamferChange::SetDistance(_) => "Set distance".into(),
            ChamferChange::SetTarget(_) => "Set target".into(),
        },
        ModelingTransaction::EditHole { change, .. } => match change {
            HoleChange::SetPlane(_) => "Set plane".into(),
            HoleChange::SetCenters(_) => "Set centers".into(),
            HoleChange::SetKind(_) => "Set hole kind".into(),
            HoleChange::SetExtent(_) => "Set extent".into(),
        },
        ModelingTransaction::EditShell { change, .. } => match change {
            ShellChange::SetThickness(_) => "Set thickness".into(),
            ShellChange::SetFaces(_) => "Set faces".into(),
        },
        ModelingTransaction::EditRevolve { change, .. } => match change {
            RevolveChange::SetSketchId(_) => "Set sketch".into(),
            RevolveChange::SetAxisEntity(_) | RevolveChange::SetAxis(_) => "Set axis".into(),
            RevolveChange::SetAngle(_) => "Set angle".into(),
            RevolveChange::SetMode(_) => "Set mode".into(),
            RevolveChange::SetRegions(_) => "Set regions".into(),
        },
        ModelingTransaction::EditSweep { change, .. } => match change {
            SweepChange::SetProfileSketch(_) => "Set profile sketch".into(),
            SweepChange::SetRegions(_) => "Set regions".into(),
            SweepChange::SetPathSketch(_) => "Set path sketch".into(),
            SweepChange::SetPathEntity(_) => "Set path".into(),
            SweepChange::SetMode(_) => "Set mode".into(),
        },
        ModelingTransaction::EditLoft { change, .. } => match change {
            LoftChange::SetSections(_) => "Set sections".into(),
            LoftChange::SetMode(_) => "Set mode".into(),
        },
        ModelingTransaction::EditPattern { change, .. } => match change {
            PatternChange::Set(_) => "Set pattern".into(),
        },
        ModelingTransaction::EditInsert { change, .. } => match change {
            InsertChange::SetSource(_) => "Set inserted document".into(),
            InsertChange::SetPlacement(_) => "Move insert".into(),
            InsertChange::SetGrounded(_) => "Set grounded".into(),
            InsertChange::SetTarget(_) => "Set inserted body".into(),
        },
        ModelingTransaction::EditJoint { change, .. } => match change {
            JointChange::SetKind(_) => "Set joint motion".into(),
            JointChange::SetMoving(_) | JointChange::SetFixed(_) => "Set joint snap".into(),
            JointChange::SetOffset(_) | JointChange::SetAngle(_) | JointChange::SetFlip(_) => {
                "Move joint".into()
            }
        },
    }
}

fn sketch_undo_name(c: &SketchChange) -> String {
    match c {
        SketchChange::SetPlane(_) => "Set plane",
        SketchChange::AddPoint { .. } => "Add point",
        SketchChange::MovePoint { .. } => "Move point",
        SketchChange::SetPointFixed { .. } => "Anchor point",
        SketchChange::DeletePoint { .. } => "Del point",
        SketchChange::AddEntity { entity, .. } => match entity {
            SketchEntity::Line { .. } => "Add line",
            SketchEntity::Circle { .. } => "Add circle",
            SketchEntity::Arc { .. } => "Add arc",
            SketchEntity::ProjectedEdge { .. } => "Project edge",
        },
        SketchChange::DeleteEntity { .. } => "Del entity",
        SketchChange::SetCircleRadius { .. } => "Set radius",
        SketchChange::AddConstraint { .. } => "Add constraint",
        SketchChange::DeleteConstraint { .. } => "Del constraint",
        SketchChange::SetConstraintValue { .. } => "Set dimension",
        SketchChange::SetConstruction { .. } => "Toggle construction",
        SketchChange::PlaceDimension { .. } => "Move dimension",
    }
    .into()
}

fn extrude_undo_name(c: &ExtrudeChange) -> String {
    match c {
        ExtrudeChange::SetSketchId(_) => "Set sketch",
        ExtrudeChange::SetExtent(_) => "Set extent",
        ExtrudeChange::SetMode(_) => "Set mode",
        ExtrudeChange::SetRegions(_) => "Set regions",
        ExtrudeChange::SetFaces(_) => "Set faces",
    }
    .into()
}

fn fillet_undo_name(c: &FilletChange) -> String {
    match c {
        FilletChange::SetRadius(_) => "Set radius",
        FilletChange::SetTarget(_) => "Set target",
    }
    .into()
}
