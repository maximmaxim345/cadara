use super::{ModelingTransaction, Step};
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
use crate::operation::sweep::SweepChange;
use crate::operation::{ModelingOperation, Operation};

impl Step {
    /// Applies a per-step edit transaction aimed at this step.
    pub fn apply_edit(&mut self, edit: ModelingTransaction) {
        if edit.step_id() != Some(self.id) {
            return;
        }
        match (edit, &mut self.operation) {
            (
                ModelingTransaction::SetExpression {
                    input, expression, ..
                },
                _,
            ) => {
                self.expressions.retain(|(i, _)| *i != input);
                if let Some(expression) = expression {
                    self.expressions.push((input, expression));
                    self.settle_plain_expressions();
                }
            }
            (ModelingTransaction::EditSketch { change, .. }, ModelingOperation::Sketch(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditExtrude { change, .. }, ModelingOperation::Extrude(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditFillet { change, .. }, ModelingOperation::Fillet(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditDatum { change, .. }, ModelingOperation::Datum(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditChamfer { change, .. }, ModelingOperation::Chamfer(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditHole { change, .. }, ModelingOperation::Hole(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditShell { change, .. }, ModelingOperation::Shell(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditRevolve { change, .. }, ModelingOperation::Revolve(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditSweep { change, .. }, ModelingOperation::Sweep(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditLoft { change, .. }, ModelingOperation::Loft(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditPattern { change, .. }, ModelingOperation::Pattern(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditInsert { change, .. }, ModelingOperation::Insert(op)) => {
                op.apply_change(change);
            }
            (ModelingTransaction::EditJoint { change, .. }, ModelingOperation::Joint(op)) => {
                op.apply_change(change);
            }
            _ => {}
        }
    }

    /// The edit transactions that turn this step's operation into `target`,
    /// empty when the kinds differ.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "one arm per operation kind")]
    pub fn edits_to(&self, target: &ModelingOperation) -> Vec<ModelingTransaction> {
        let step_id = self.id;
        match (&self.operation, target) {
            (ModelingOperation::Extrude(a), ModelingOperation::Extrude(b)) => {
                let mut changes = vec![];
                if a.sketch_id != b.sketch_id {
                    changes.push(ExtrudeChange::SetSketchId(b.sketch_id));
                }
                if a.extent != b.extent {
                    changes.push(ExtrudeChange::SetExtent(b.extent.clone()));
                }
                if a.mode != b.mode {
                    changes.push(ExtrudeChange::SetMode(b.mode));
                }
                if a.regions != b.regions {
                    changes.push(ExtrudeChange::SetRegions(b.regions.clone()));
                }
                if a.faces != b.faces {
                    changes.push(ExtrudeChange::SetFaces(b.faces.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditExtrude { step_id, change })
                    .collect()
            }
            (ModelingOperation::Fillet(a), ModelingOperation::Fillet(b)) => {
                let mut changes = vec![];
                if a.radius.to_bits() != b.radius.to_bits() {
                    changes.push(FilletChange::SetRadius(b.radius));
                }
                if a.target != b.target {
                    changes.push(FilletChange::SetTarget(b.target.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditFillet { step_id, change })
                    .collect()
            }
            (ModelingOperation::Chamfer(a), ModelingOperation::Chamfer(b)) => {
                let mut changes = vec![];
                if a.distance.to_bits() != b.distance.to_bits() {
                    changes.push(ChamferChange::SetDistance(b.distance));
                }
                if a.target != b.target {
                    changes.push(ChamferChange::SetTarget(b.target.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditChamfer { step_id, change })
                    .collect()
            }
            (ModelingOperation::Shell(a), ModelingOperation::Shell(b)) => {
                let mut changes = vec![];
                if a.thickness.to_bits() != b.thickness.to_bits() {
                    changes.push(ShellChange::SetThickness(b.thickness));
                }
                if a.faces != b.faces {
                    changes.push(ShellChange::SetFaces(b.faces.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditShell { step_id, change })
                    .collect()
            }
            (ModelingOperation::Hole(a), ModelingOperation::Hole(b)) => {
                let mut changes = vec![];
                if a.plane != b.plane {
                    changes.push(HoleChange::SetPlane(b.plane.clone()));
                }
                if a.centers != b.centers {
                    changes.push(HoleChange::SetCenters(b.centers.clone()));
                }
                if a.kind != b.kind {
                    changes.push(HoleChange::SetKind(b.kind));
                }
                if a.extent != b.extent {
                    changes.push(HoleChange::SetExtent(b.extent.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditHole { step_id, change })
                    .collect()
            }
            (ModelingOperation::Revolve(a), ModelingOperation::Revolve(b)) => {
                let mut changes = vec![];
                if a.sketch_id != b.sketch_id {
                    changes.push(RevolveChange::SetSketchId(b.sketch_id));
                }
                if a.axis_entity != b.axis_entity {
                    changes.push(RevolveChange::SetAxisEntity(b.axis_entity));
                }
                if a.axis != b.axis {
                    changes.push(RevolveChange::SetAxis(b.axis.clone()));
                }
                if a.angle.to_bits() != b.angle.to_bits() {
                    changes.push(RevolveChange::SetAngle(b.angle));
                }
                if a.mode != b.mode {
                    changes.push(RevolveChange::SetMode(b.mode));
                }
                if a.regions != b.regions {
                    changes.push(RevolveChange::SetRegions(b.regions.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditRevolve { step_id, change })
                    .collect()
            }
            (ModelingOperation::Sweep(a), ModelingOperation::Sweep(b)) => {
                let mut changes = vec![];
                if a.profile_sketch != b.profile_sketch {
                    changes.push(SweepChange::SetProfileSketch(b.profile_sketch));
                }
                if a.regions != b.regions {
                    changes.push(SweepChange::SetRegions(b.regions.clone()));
                }
                if a.path_sketch != b.path_sketch {
                    changes.push(SweepChange::SetPathSketch(b.path_sketch));
                }
                if a.path_entity != b.path_entity {
                    changes.push(SweepChange::SetPathEntity(b.path_entity));
                }
                if a.mode != b.mode {
                    changes.push(SweepChange::SetMode(b.mode));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditSweep { step_id, change })
                    .collect()
            }
            (ModelingOperation::Loft(a), ModelingOperation::Loft(b)) => {
                let mut changes = vec![];
                if a.sections != b.sections {
                    changes.push(LoftChange::SetSections(b.sections.clone()));
                }
                if a.mode != b.mode {
                    changes.push(LoftChange::SetMode(b.mode));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditLoft { step_id, change })
                    .collect()
            }
            (ModelingOperation::Pattern(a), ModelingOperation::Pattern(b)) if a != b => {
                vec![ModelingTransaction::EditPattern {
                    step_id,
                    change: PatternChange::Set(b.clone()),
                }]
            }
            (ModelingOperation::Datum(a), ModelingOperation::Datum(b)) => {
                let mut changes = vec![];
                if a.base != b.base {
                    changes.push(DatumChange::SetBase(Box::new(b.base.clone())));
                }
                if a.offset.to_bits() != b.offset.to_bits() {
                    changes.push(DatumChange::SetOffset(b.offset));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditDatum { step_id, change })
                    .collect()
            }
            (ModelingOperation::Insert(a), ModelingOperation::Insert(b)) => {
                let mut changes = vec![];
                if a.source != b.source {
                    changes.push(InsertChange::SetSource(b.source));
                }
                if a.placement != b.placement {
                    changes.push(InsertChange::SetPlacement(b.placement));
                }
                if a.grounded != b.grounded {
                    changes.push(InsertChange::SetGrounded(b.grounded));
                }
                if a.target != b.target {
                    changes.push(InsertChange::SetTarget(b.target.clone()));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditInsert { step_id, change })
                    .collect()
            }
            (ModelingOperation::Joint(a), ModelingOperation::Joint(b)) => {
                let mut changes = vec![];
                if a.kind != b.kind {
                    changes.push(JointChange::SetKind(b.kind));
                }
                if a.moving != b.moving {
                    changes.push(JointChange::SetMoving(b.moving.clone()));
                }
                if a.fixed != b.fixed {
                    changes.push(JointChange::SetFixed(b.fixed.clone()));
                }
                if a.offset.map(f64::to_bits) != b.offset.map(f64::to_bits) {
                    changes.push(JointChange::SetOffset(b.offset));
                }
                if a.angle_deg.to_bits() != b.angle_deg.to_bits() {
                    changes.push(JointChange::SetAngle(b.angle_deg));
                }
                if a.flip != b.flip {
                    changes.push(JointChange::SetFlip(b.flip));
                }
                changes
                    .into_iter()
                    .map(|change| ModelingTransaction::EditJoint { step_id, change })
                    .collect()
            }
            _ => vec![],
        }
    }
}
