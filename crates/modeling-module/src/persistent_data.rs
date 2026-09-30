use crate::body::{BodyId, PartId};
use crate::expression::{Expression, Parameter, Units};
use crate::joint_solver::{self, JointConstraint};
use crate::number::Input;
use crate::occurrence::Occurrence;
use crate::operation::chamfer::{Chamfer, ChamferChange, ChamferTarget};
use crate::operation::datum::{DatumChange, DatumPlane};
use crate::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use crate::operation::fillet::{Fillet, FilletChange, FilletTarget};
use crate::operation::hole::{Hole, HoleChange, HoleKind};
use crate::operation::insert::{Insert, InsertChange, InsertError, InsertSource, NoInserts};
use crate::operation::joint::{Joint, JointChange, PartRef, Snap};
use crate::operation::loft::{Loft, LoftChange};
use crate::operation::pattern::{AxisRef, Pattern, PatternChange, WorldAxis};
use crate::operation::revolve::{Revolve, RevolveChange};
use crate::operation::shell::{Shell, ShellChange};
use crate::operation::sketch::{
    compute_regions, merge_regions, PlaneFrame, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchEntity, SketchPlane, SketchPoint, SketchRegion,
};
use crate::operation::sweep::{Sweep, SweepChange};
use crate::operation::{ModelingOperation, Operation};
use crate::profile::{best_boundary_overlap, RegionRef};
use crate::snap::{snap_frame, SnapError};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Compound, Edge, Face, Shape, ShapeHistory, ShapeOperation};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Step {
    pub id: Uuid,
    pub name: String,
    pub operation: ModelingOperation,
    /// Number of the first `Part N` this step creates, later ones count up from it.
    #[serde(default)]
    pub part_number: Option<u32>,
    /// Inputs typed as expressions, which the walk evaluates over the operation's values.
    pub expressions: Vec<(Input, Expression)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentData {
    steps: Vec<Step>,
    /// Names given to bodies, which otherwise show a default name.
    #[serde(default)]
    body_names: Vec<(BodyId, String)>,
    parameters: Vec<Parameter>,
    units: Units,
}

impl PersistentData {
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    #[must_use]
    pub fn body_name(&self, id: &BodyId) -> Option<&str> {
        self.body_names
            .iter()
            .find(|(named, _)| named == id)
            .map(|(_, name)| name.as_str())
    }

    #[must_use]
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    #[must_use]
    pub const fn units(&self) -> Units {
        self.units
    }

    /// The step with the values of its expressions, or why one does not evaluate.
    ///
    /// # Errors
    ///
    /// Names the first input whose expression does not evaluate or is out of range.
    pub fn resolve(&self, step: &Step) -> Result<Step, String> {
        let (resolved, error) = self.resolved(step);
        error.map_or_else(|| Ok(resolved.into_owned()), Err)
    }

    /// The step with the values of the expressions that evaluate, and the first that does not.
    fn resolved<'a>(&self, step: &'a Step) -> (Cow<'a, Step>, Option<String>) {
        if step.expressions.is_empty() {
            return (Cow::Borrowed(step), None);
        }
        let mut resolved = step.clone();
        let mut error = None;
        for (input, expression) in step.live_expressions() {
            if let Err(message) =
                resolve_input(input, expression, &mut resolved.operation, &self.parameters)
            {
                error.get_or_insert(message);
            }
        }
        (Cow::Owned(resolved), error)
    }

    /// Every expression of the document: parameters first, then step inputs.
    fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        self.parameters.iter_mut().map(|p| &mut p.expression).chain(
            self.steps
                .iter_mut()
                .flat_map(|s| s.expressions.iter_mut().map(|(_, e)| e)),
        )
    }

    /// Steps using parameter `name` directly or through other parameters, with `draft` in place of its step.
    #[must_use]
    pub fn parameter_uses(&self, name: &str, draft: Option<&Step>) -> Vec<Uuid> {
        let mut using = vec![name.to_string()];
        loop {
            let more: Vec<String> = self
                .parameters
                .iter()
                .filter(|p| !using.contains(&p.name))
                .filter(|p| {
                    crate::expression::names(&p.expression.text)
                        .iter()
                        .any(|n| using.contains(n))
                })
                .map(|p| p.name.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            using.extend(more);
        }
        let new_draft = draft.filter(|d| self.steps.iter().all(|s| s.id != d.id));
        self.steps
            .iter()
            .map(|s| draft.filter(|d| d.id == s.id).unwrap_or(s))
            .chain(new_draft)
            .filter(|s| {
                s.live_expressions().any(|(_, e)| {
                    crate::expression::names(&e.text)
                        .iter()
                        .any(|n| using.contains(n))
                })
            })
            .map(|s| s.id)
            .collect()
    }
}

fn resolve_input(
    input: &Input,
    expression: &Expression,
    operation: &mut ModelingOperation,
    parameters: &[Parameter],
) -> Result<(), String> {
    let label = input.label();
    let value = expression
        .evaluate(input.unit(operation), parameters)
        .map_err(|e| format!("{label}: {e}"))?;
    match (input, operation) {
        (Input::Number(number), operation) => {
            if !number.accepts(value) {
                return Err(format!("{label}: {}", number.hint()));
            }
            number.set(operation, value);
        }
        (Input::Dimension(id), ModelingOperation::Sketch(sketch)) => {
            if value <= 0.0 {
                return Err(format!("{label}: Enter a value above 0."));
            }
            sketch.set_dimension(*id, value);
        }
        (Input::SketchOffset, ModelingOperation::Sketch(sketch)) => {
            if let Some(plane) = sketch.plane.with_offset(value) {
                sketch.plane = plane;
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelingTransaction {
    Create(Create),
    Delete(Delete),
    Rename(Rename),
    Reorder(Reorder),
    RenameBody(RenameBody),
    EditSketch {
        step_id: Uuid,
        change: SketchChange,
    },
    EditExtrude {
        step_id: Uuid,
        change: ExtrudeChange,
    },
    EditFillet {
        step_id: Uuid,
        change: FilletChange,
    },
    EditDatum {
        step_id: Uuid,
        change: DatumChange,
    },
    EditChamfer {
        step_id: Uuid,
        change: ChamferChange,
    },
    EditHole {
        step_id: Uuid,
        change: HoleChange,
    },
    EditShell {
        step_id: Uuid,
        change: ShellChange,
    },
    EditRevolve {
        step_id: Uuid,
        change: RevolveChange,
    },
    EditSweep {
        step_id: Uuid,
        change: SweepChange,
    },
    EditLoft {
        step_id: Uuid,
        change: LoftChange,
    },
    EditPattern {
        step_id: Uuid,
        change: PatternChange,
    },
    EditInsert {
        step_id: Uuid,
        change: InsertChange,
    },
    EditJoint {
        step_id: Uuid,
        change: JointChange,
    },
    /// Types an input of a step as an expression, `None` keeps only its value.
    SetExpression {
        step_id: Uuid,
        input: Input,
        expression: Option<Expression>,
    },
    /// Adds a parameter, or changes the expression of the one with its name.
    SetParameter(Parameter),
    /// Renames a parameter and every use of it.
    RenameParameter {
        from: String,
        to: String,
    },
    /// Removes a parameter, putting `value` where it was used.
    DeleteParameter {
        name: String,
        /// Text of the parameter's value when deleted, `None` leaves its uses unresolved.
        value: Option<String>,
    },
    SetUnits(Units),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Create {
    pub id: Uuid,
    pub before: Option<Uuid>,
    pub name: String,
    pub operation: ModelingOperation,
    #[serde(default)]
    pub part_number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Delete {
    pub id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rename {
    pub id: Uuid,
    pub new_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RenameBody {
    pub id: BodyId,
    pub new_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Reorder {
    pub id: Uuid,
    pub before: Option<Uuid>,
}

impl DataSection for PersistentData {
    type Args = ModelingTransaction;

    fn apply(&mut self, args: Self::Args) {
        match args {
            ModelingTransaction::Create(c) => {
                if self.steps.iter().any(|s| s.id == c.id) {
                    return;
                }
                let pos = c
                    .before
                    .and_then(|a| self.steps.iter().position(|s| s.id == a))
                    .unwrap_or(self.steps.len());
                self.steps.insert(
                    pos,
                    Step {
                        id: c.id,
                        name: c.name,
                        operation: c.operation,
                        part_number: c.part_number,
                        expressions: vec![],
                    },
                );
            }
            ModelingTransaction::Delete(Delete { id }) => {
                self.steps.retain(|s| s.id != id);
            }
            ModelingTransaction::Rename(Rename { id, new_name }) => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == id) {
                    s.name = new_name;
                }
            }
            ModelingTransaction::RenameBody(RenameBody { id, new_name }) => {
                self.body_names.retain(|(named, _)| *named != id);
                self.body_names.push((id, new_name));
            }
            ModelingTransaction::Reorder(Reorder { id, before }) => {
                let Some(from) = self.steps.iter().position(|s| s.id == id) else {
                    return;
                };
                let item = self.steps.remove(from);
                let to = before
                    .and_then(|a| self.steps.iter().position(|s| s.id == a))
                    .unwrap_or(self.steps.len());
                self.steps.insert(to, item);
            }
            ModelingTransaction::SetParameter(parameter) => {
                if let Some(slot) = self
                    .parameters
                    .iter_mut()
                    .find(|p| p.name == parameter.name)
                {
                    *slot = parameter;
                } else {
                    self.parameters.push(parameter);
                }
            }
            ModelingTransaction::RenameParameter { from, to } => {
                if !crate::expression::valid_name(&to)
                    || self.parameters.iter().any(|p| p.name == to)
                {
                    return;
                }
                for parameter in &mut self.parameters {
                    if parameter.name == from {
                        parameter.name.clone_from(&to);
                    }
                }
                for expression in self.expressions_mut() {
                    expression.text = crate::expression::replace_name(&expression.text, &from, &to);
                }
            }
            ModelingTransaction::DeleteParameter { name, value } => {
                self.parameters.retain(|p| p.name != name);
                if let Some(value) = value {
                    for expression in self.expressions_mut() {
                        expression.text =
                            crate::expression::replace_name(&expression.text, &name, &value);
                    }
                    for step in &mut self.steps {
                        step.settle_plain_expressions();
                    }
                }
            }
            ModelingTransaction::SetUnits(units) => self.units = units,
            edit => {
                if let Some(step) = self.steps.iter_mut().find(|s| Some(s.id) == edit.step_id()) {
                    step.apply_edit(edit);
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        undo_name(args)
    }
}

impl Step {
    /// Expressions of the inputs the operation has now.
    pub fn live_expressions(&self) -> impl Iterator<Item = (&Input, &Expression)> {
        self.expressions
            .iter()
            .filter(|(input, _)| input.is_in(&self.operation))
            .map(|(input, expression)| (input, expression))
    }

    /// Whether the walk solves this sketch again for projected edges or dimension expressions.
    #[must_use]
    pub fn solves_in_walk(&self) -> bool {
        let ModelingOperation::Sketch(sketch) = &self.operation else {
            return false;
        };
        sketch.has_projections()
            || self
                .live_expressions()
                .any(|(input, _)| matches!(input, Input::Dimension(_)))
    }

    /// Stores the value of each live expression without parameter names in place of it.
    pub fn settle_plain_expressions(&mut self) {
        let before = self.expressions.len();
        let operation = &mut self.operation;
        self.expressions.retain(|(input, expression)| {
            !(expression.is_plain()
                && input.is_in(operation)
                && resolve_input(input, expression, operation, &[]).is_ok())
        });
        if self.expressions.len() == before {
            return;
        }
        if let ModelingOperation::Sketch(sketch) = &mut self.operation {
            if !sketch.has_projections() {
                for change in crate::operation::sketch_solve::converged_moves(sketch) {
                    sketch.apply_change(change);
                }
            }
        }
    }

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
}

impl Step {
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

impl ModelingTransaction {
    /// The step a per-step edit transaction targets.
    #[must_use]
    pub const fn step_id(&self) -> Option<Uuid> {
        match self {
            Self::EditSketch { step_id, .. }
            | Self::EditExtrude { step_id, .. }
            | Self::EditFillet { step_id, .. }
            | Self::EditDatum { step_id, .. }
            | Self::EditChamfer { step_id, .. }
            | Self::EditHole { step_id, .. }
            | Self::EditShell { step_id, .. }
            | Self::EditRevolve { step_id, .. }
            | Self::EditSweep { step_id, .. }
            | Self::EditLoft { step_id, .. }
            | Self::EditPattern { step_id, .. }
            | Self::EditInsert { step_id, .. }
            | Self::EditJoint { step_id, .. }
            | Self::SetExpression { step_id, .. } => Some(*step_id),
            Self::Create(_)
            | Self::Delete(_)
            | Self::Rename(_)
            | Self::Reorder(_)
            | Self::RenameBody(_)
            | Self::SetParameter(_)
            | Self::RenameParameter { .. }
            | Self::DeleteParameter { .. }
            | Self::SetUnits(_) => None,
        }
    }
}

fn undo_name(args: &ModelingTransaction) -> String {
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

/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    /// The inserted documents inside `shape`, each with its placement.
    pub occurrences: Vec<Occurrence>,
    pub names: NameRegistry,
    pub errors: Vec<StepError>,
    /// Steps that applied but likely not as meant.
    pub warnings: Vec<StepError>,
    /// The same failures as `errors`, with repairability context.
    pub problems: Vec<StepProblem>,
    /// Resolved world frame of every sketch step, for viewport display.
    pub sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked sketch step with its projected edges resolved and followed.
    pub sketches: Vec<(Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Whether each walked joint's parts were tied to ground when it was applied.
    pub joint_grounding: Vec<JointGrounding>,
    /// The connected solids of the own body with their identities, oldest
    /// first. Inserted parts are in `occurrences` instead.
    pub bodies: Vec<crate::body::Body>,
}

impl BuiltModel {
    /// The snap's frame in the document, `None` when its geometry or part is gone.
    #[must_use]
    pub fn snap_frame(&self, snap: &Snap) -> Option<Isometry3<f64>> {
        match snap.part {
            PartRef::Own => snap_frame(&self.names, &self.shape, snap).ok(),
            PartRef::Insert(step) => {
                let occurrence = self.occurrences.iter().find(|o| o.step == step)?;
                let local =
                    snap_frame(&occurrence.source.names, &occurrence.source.shape, snap).ok()?;
                Some(occurrence.placement * local)
            }
        }
    }

    /// References to the named edges bounding a face, outer and inner loops.
    #[must_use]
    pub fn face_edge_refs(&self, face: &TopoRef) -> Vec<TopoRef> {
        let Some(face) = self
            .names
            .resolve_ref(face, REF_TOLERANCE)
            .first()
            .and_then(|s| s.as_face())
        else {
            return Vec::new();
        };
        face.edges()
            .filter_map(|edge| {
                let sub = Shape::from_edge(&edge);
                let name = self
                    .names
                    .name_of(&sub)
                    .filter(|n| !matches!(n.tag, NameTag::UnnamedDiagnostic { .. }))?;
                Some(TopoRef {
                    name: name.clone(),
                    selector: crate::topo::name::RefSelector::Single,
                    fingerprint: NameRegistry::fingerprint(&sub),
                    adjacency: vec![],
                })
            })
            .collect()
    }

    /// Why `edge` cannot be projected into sketch `sketch`, `None` when it can.
    #[must_use]
    pub fn projection_error(&self, edge: &TopoRef, sketch: Uuid) -> Option<&'static str> {
        let (_, frame) = self.sketch_frames.iter().find(|(id, _)| *id == sketch)?;
        let edge = self
            .names
            .resolve_ref(edge, REF_TOLERANCE)
            .first()?
            .as_edge()?;
        project_edge(&edge, frame, Uuid::nil()).err()
    }

    /// The sketch frame on a planar face, as a face sketch plane resolves it.
    #[must_use]
    pub fn face_frame(&self, reference: &TopoRef, hint: &PlaneFrame) -> Option<ResolvedFrame> {
        face_frame(&self.names, reference, hint)
    }

    /// Semantic references to the boundary edges of the given faces.
    #[must_use]
    pub fn face_boundary_edges(&self, faces: &[crate::topo::name::Fingerprint]) -> Vec<TopoRef> {
        let mut refs: Vec<TopoRef> = Vec::new();
        for face in self.shape.faces() {
            let sub = Shape::from_face(&face);
            if !faces.contains(&NameRegistry::fingerprint(&sub)) {
                continue;
            }
            for edge in sub.edges() {
                let esub = Shape::from_edge(&edge);
                let Some(name) = self
                    .names
                    .name_of(&esub)
                    .filter(|n| !matches!(n.tag, NameTag::UnnamedDiagnostic { .. }))
                else {
                    continue;
                };
                let fingerprint = NameRegistry::fingerprint(&esub);
                if refs.iter().all(|r| r.fingerprint != fingerprint) {
                    refs.push(TopoRef {
                        name: name.clone(),
                        selector: crate::topo::name::RefSelector::Single,
                        fingerprint,
                        adjacency: vec![],
                    });
                }
            }
        }
        refs
    }

    /// A semantic reference to one face made by `step`, `None` when none is left.
    #[must_use]
    pub fn face_of_step(&self, step: Uuid) -> Option<TopoRef> {
        self.shape.faces().into_iter().find_map(|face| {
            let sub = Shape::from_face(&face);
            let name = self.names.name_of(&sub).filter(|n| {
                n.step == step && !matches!(n.tag, NameTag::UnnamedDiagnostic { .. })
            })?;
            Some(TopoRef {
                name: name.clone(),
                selector: crate::topo::name::RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
    }

    /// The own body holding faces `steps` named.
    #[must_use]
    pub fn body_of_steps(&self, steps: &[Uuid]) -> Option<&Shape> {
        self.bodies.iter().map(|b| &b.shape).find(|shape| {
            shape.faces().any(|face| {
                self.names
                    .name_of(&Shape::from_face(&face))
                    .is_some_and(|n| steps.contains(&n.step))
            })
        })
    }

    /// Bounding box of the faces `steps` named, `None` when they named none.
    #[must_use]
    pub fn steps_bounds(&self, steps: &[Uuid]) -> Option<([f64; 3], [f64; 3])> {
        self.shape
            .faces()
            .map(|face| Shape::from_face(&face))
            .filter(|sub| {
                self.names
                    .name_of(sub)
                    .is_some_and(|n| steps.contains(&n.step))
            })
            .filter_map(|sub| sub.bounding_box())
            .reduce(|(min, max), (lo, hi)| {
                (
                    std::array::from_fn(|i| min[i].min(lo[i])),
                    std::array::from_fn(|i| max[i].max(hi[i])),
                )
            })
    }
}

/// Whether a joint's moving and fixed parts were grounded, directly or
/// through earlier joints, when the walk reached it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JointGrounding {
    pub step: Uuid,
    pub moving: bool,
    pub fixed: bool,
}

/// A step that could not be applied. The walk skips it and continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    pub step: Uuid,
    pub message: String,
}

/// A step failure, distinguishing broken references the UI can repair by
/// reselecting from plain errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepProblem {
    Error(StepError),
    RepairableReference {
        step: Uuid,
        transaction_hint: RepairTransactionHint,
        message: String,
    },
}

/// Which reselect flow repairs a broken reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairTransactionHint {
    FilletTarget,
    ChamferTarget,
    ShellFaces,
    SketchPlaneFace,
    ExtrudeUpToFace,
    ExtrudeRegions,
    ProjectedEdge,
    JointSnap,
}

/// A feature that turns sketch profiles into a tool solid.
#[derive(Debug, Clone, Copy)]
enum ProfileFeature {
    Extrude,
    Revolve,
    Sweep,
    Loft,
}

impl std::fmt::Display for ProfileFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Extrude => "extrude",
            Self::Revolve => "revolve",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
        })
    }
}

impl PersistentData {
    #[must_use]
    pub fn build(&self) -> BuiltModel {
        self.build_with(&NoInserts)
    }

    /// Replays every step, taking inserted documents from `sources`.
    #[must_use]
    pub fn build_with(&self, sources: &dyn InsertSource) -> BuiltModel {
        self.build_until_with(crate::session_data::Rollback::End, sources)
    }

    /// Replays steps up to the session's rollback bar.
    #[must_use]
    pub fn build_until(&self, rollback: crate::session_data::Rollback) -> BuiltModel {
        self.build_until_with(rollback, &NoInserts)
    }

    /// Replays steps up to `rollback`, taking inserted documents from `sources`.
    #[must_use]
    pub fn build_until_with(
        &self,
        rollback: crate::session_data::Rollback,
        sources: &dyn InsertSource,
    ) -> BuiltModel {
        self.build_hiding(rollback, sources, &BTreeSet::new())
    }

    /// Replays steps up to `rollback`, leaving the `hidden` parts out of the shape.
    #[must_use]
    pub fn build_hiding(
        &self,
        rollback: crate::session_data::Rollback,
        sources: &dyn InsertSource,
        hidden: &BTreeSet<PartId>,
    ) -> BuiltModel {
        use crate::session_data::Rollback;
        let mut state = WalkState::new(sources, &self.steps);
        if rollback != Rollback::Start {
            for step in &self.steps {
                state.apply(&self.resolved(step));
                if rollback == Rollback::After(step.id) {
                    break;
                }
            }
        }
        state.into_built(hidden)
    }

    /// Replays steps as this session sees them, up to an open draft or else the rollback bar.
    #[must_use]
    pub fn build_session(&self, session: &crate::session_data::SessionData) -> BuiltModel {
        self.build_session_with(session, &NoInserts)
    }

    /// Replays steps as this session sees them, taking inserted documents
    /// from `sources`. Hidden parts are left out of the shape.
    #[must_use]
    pub fn build_session_with(
        &self,
        session: &crate::session_data::SessionData,
        sources: &dyn InsertSource,
    ) -> BuiltModel {
        let Some(draft) = &session.draft else {
            return self.build_hiding(session.rollback, sources, &session.hidden_parts);
        };
        let mut steps = self.steps.clone();
        draft.splice_into(&mut steps);
        let mut state = WalkState::new(sources, &steps);
        for step in &steps {
            if step.id == draft.step.id && !draft.preview {
                break;
            }
            state.apply(&self.resolved(step));
            if step.id == draft.step.id {
                break;
            }
        }
        state.into_built(&session.hidden_parts)
    }

    /// Convenience for callers that only need geometry.
    #[must_use]
    pub fn shape(&self) -> Shape {
        self.build().shape
    }
}

/// What a pattern step adds and removes per copy.
struct PatternDeltas {
    add: Shape,
    sub: Shape,
    sub_mass: f64,
}

/// Measures of the body kept between pattern copies, `None` once stale.
#[derive(Default)]
struct BodyMeasure {
    mass: Option<f64>,
    solids: Option<usize>,
}

struct InstanceFit {
    cuts_fully: bool,
    touches: bool,
}

/// Whether a pattern copy lands on its original, as a mirror through the feature does.
fn coincides(copy: &Shape, original: &Shape) -> bool {
    match (copy.bounding_box(), original.bounding_box()) {
        (Some((a_min, a_max)), Some((b_min, b_max))) => {
            (0..3).all(|i| (a_min[i] - b_min[i]).abs() < 1e-6 && (a_max[i] - b_max[i]).abs() < 1e-6)
        }
        _ => false,
    }
}

/// Centroid tolerance for fingerprint repair when resolving user references.
pub(crate) const REF_TOLERANCE: f64 = 0.1;

/// Why a joint's snap has no frame in the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum JointSnapError {
    #[error("The part this joint uses is not inserted before it.")]
    NotInserted,
    #[error(transparent)]
    Snap(#[from] SnapError),
}

/// Edge feature kind shared by the fillet and chamfer walk path.
#[derive(Debug, Clone, Copy)]
enum EdgeFeature {
    Fillet { radius: f64 },
    Chamfer { distance: f64 },
}

impl EdgeFeature {
    const fn face_tag(self) -> NameTag {
        match self {
            Self::Fillet { .. } => NameTag::FilletFace,
            Self::Chamfer { .. } => NameTag::ChamferFace,
        }
    }

    const fn boundary_edge_tag(self, side: u8) -> NameTag {
        match self {
            Self::Fillet { .. } => NameTag::FilletBoundaryEdge { side },
            Self::Chamfer { .. } => NameTag::ChamferBoundaryEdge { side },
        }
    }

    const fn kernel_error(self) -> &'static str {
        match self {
            Self::Fillet { .. } => "The fillet failed in the kernel.",
            Self::Chamfer { .. } => "The chamfer failed in the kernel.",
        }
    }
}

/// Concrete distances an extent resolved to.
#[derive(Debug, Clone, Copy)]
enum ExtentSpan {
    /// One prism along the normal (negative goes backward).
    OneSided(f64),
    /// Prisms behind (`start`) and in front (`end`) of the sketch plane.
    TwoSided { start: f64, end: f64 },
}

struct SketchOutput {
    /// Resolved world-space frame the sketch lives on.
    frame: ResolvedFrame,
    /// The sketch as built (projected edges resolved), for region merging.
    sketch: Sketch,
    /// All enclosed regions of the sketch, deterministically ordered.
    regions: Vec<SketchRegion>,
    /// Endpoint positions of line entities, for revolve axes.
    lines: HashMap<Uuid, (Point2D, Point2D)>,
    /// World-space edge of each entity, for sweep paths.
    entity_edges: HashMap<Uuid, Edge>,
}

struct WalkState<'a> {
    sources: &'a dyn InsertSource,
    body: Shape,
    /// Inserted documents placed so far, kept apart from the own body.
    occurrences: Vec<Occurrence>,
    /// Parts joined so far, each pointing towards its rigid group's root.
    joined: HashMap<PartRef, PartRef>,
    /// Name and constraint of every joint applied so far.
    joints: Vec<(String, JointConstraint)>,
    joint_grounding: Vec<JointGrounding>,
    names: NameRegistry,
    errors: Vec<StepError>,
    warnings: Vec<StepError>,
    sketch_outputs: HashMap<Uuid, SketchOutput>,
    /// Resolved frames of datum plane steps walked so far.
    datum_frames: HashMap<Uuid, ResolvedFrame>,
    /// Body after each step walked so far, in step order, for patterns.
    snapshots: Vec<(Uuid, Shape)>,
    problems: Vec<StepProblem>,
    bodies: crate::body::BodyTracker,
}

impl<'a> WalkState<'a> {
    fn new(sources: &'a dyn InsertSource, steps: &[Step]) -> Self {
        Self {
            sources,
            body: Compound::builder().build(),
            occurrences: Vec::new(),
            joined: HashMap::new(),
            joints: Vec::new(),
            joint_grounding: Vec::new(),
            names: NameRegistry::default(),
            errors: Vec::new(),
            warnings: Vec::new(),
            sketch_outputs: HashMap::new(),
            datum_frames: HashMap::new(),
            snapshots: Vec::new(),
            problems: Vec::new(),
            bodies: crate::body::BodyTracker::new(
                steps.iter().filter_map(|s| s.part_number).collect(),
            ),
        }
    }

    fn into_built(mut self, hidden: &BTreeSet<PartId>) -> BuiltModel {
        let bodies = self.bodies.bodies();
        if bodies
            .iter()
            .any(|b| hidden.contains(&PartId::Body(b.id.clone())))
        {
            let mut visible = Compound::builder();
            for body in &bodies {
                if !hidden.contains(&PartId::Body(body.id.clone())) {
                    visible.add(&body.shape);
                }
            }
            self.body = visible.build();
        }
        let mut placed = Vec::new();
        let occurrences = std::mem::take(&mut self.occurrences);
        for occurrence in occurrences
            .iter()
            .filter(|o| !hidden.contains(&PartId::Insert(o.step)))
        {
            match occurrence.placed() {
                Some(shape_and_names) => placed.push(shape_and_names),
                None => self.fail(
                    occurrence.step,
                    "Placing the inserted document failed in the kernel.",
                ),
            }
        }
        let shape = if placed.is_empty() {
            self.body
        } else {
            let mut compound = Compound::builder();
            if !body_is_empty(&self.body) {
                compound.add(&self.body);
            }
            for (shape, names) in placed {
                compound.add(&shape);
                self.names.merge(names);
            }
            compound.build()
        };
        BuiltModel {
            shape,
            occurrences,
            names: self.names,
            errors: self.errors,
            warnings: self.warnings,
            problems: self.problems,
            sketch_frames: self
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.frame.clone()))
                .collect(),
            sketches: self
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.sketch.clone()))
                .collect(),
            datum_frames: self
                .datum_frames
                .iter()
                .map(|(id, frame)| (*id, frame.clone()))
                .collect(),
            joint_grounding: self.joint_grounding,
            bodies,
        }
    }

    fn fail(&mut self, step: Uuid, message: &str) {
        self.errors.push(StepError {
            step,
            message: message.into(),
        });
        self.problems.push(StepProblem::Error(StepError {
            step,
            message: message.into(),
        }));
    }

    /// A reference-resolution failure the UI can repair by reselecting.
    fn fail_repairable(&mut self, step: Uuid, message: &str, hint: RepairTransactionHint) {
        self.errors.push(StepError {
            step,
            message: message.into(),
        });
        self.problems.push(StepProblem::RepairableReference {
            step,
            transaction_hint: hint,
            message: message.into(),
        });
    }

    /// Applies `step`, failing it with `error` but still walking a failed sketch so it stays visible.
    fn apply(&mut self, (step, error): &(Cow<'_, Step>, Option<String>)) {
        if let Some(message) = error {
            self.fail(step.id, message);
            if !matches!(step.operation, ModelingOperation::Sketch(_)) {
                self.snapshots.push((step.id, self.body.clone()));
                return;
            }
        }
        match &step.operation {
            ModelingOperation::Sketch(s) => self.apply_sketch(step.id, s, step.solves_in_walk()),
            ModelingOperation::Extrude(e) => self.apply_extrude(step.id, e),
            ModelingOperation::Fillet(f) => self.apply_fillet(step.id, f),
            ModelingOperation::Chamfer(c) => self.apply_chamfer(step.id, c),
            ModelingOperation::Datum(d) => self.apply_datum(step.id, d),
            ModelingOperation::Hole(h) => self.apply_hole(step.id, h),
            ModelingOperation::Shell(s) => self.apply_shell(step.id, s),
            ModelingOperation::Revolve(r) => self.apply_revolve(step.id, r),
            ModelingOperation::Sweep(s) => self.apply_sweep(step.id, s),
            ModelingOperation::Loft(l) => self.apply_loft(step.id, l),
            ModelingOperation::Pattern(p) => self.apply_pattern(step.id, p),
            ModelingOperation::Insert(i) => self.apply_insert(step.id, i),
            ModelingOperation::Joint(j) => self.apply_joint(step, j),
        }
        if self
            .snapshots
            .last()
            .is_none_or(|(_, before)| !before.is_same(&self.body))
        {
            self.bodies
                .update(step.id, step.part_number, &self.body, &self.names);
        }
        self.snapshots.push((step.id, self.body.clone()));
    }

    fn apply_datum(&mut self, step_id: Uuid, datum: &DatumPlane) {
        match self.resolve_sketch_plane(&datum.base) {
            Ok(frame) => {
                self.datum_frames
                    .insert(step_id, frame.offset(datum.offset));
            }
            Err(message) => self.fail(step_id, &message),
        }
    }

    /// Resolves a sketch plane against the model walked so far.
    fn resolve_sketch_plane(&self, plane: &SketchPlane) -> Result<ResolvedFrame, String> {
        match plane {
            SketchPlane::World(p) => Ok(ResolvedFrame::world(*p)),
            SketchPlane::Offset { base, distance } => {
                Ok(ResolvedFrame::world(*base).offset(*distance))
            }
            SketchPlane::Datum(id) => {
                self.datum_frames.get(id).cloned().ok_or_else(|| {
                    "The sketch references a datum plane that does not exist.".into()
                })
            }
            SketchPlane::Face {
                reference,
                frame_hint,
            } => self.resolve_face_frame(reference, frame_hint),
        }
    }

    fn resolve_face_frame(
        &self,
        reference: &crate::topo::name::TopoRef,
        hint: &PlaneFrame,
    ) -> Result<ResolvedFrame, String> {
        face_frame(&self.names, reference, hint).ok_or_else(|| {
            "A sketch plane face reference could not be resolved after rebuilding.".into()
        })
    }

    // Empty sketches still resolve their frame: the viewport needs it to
    // place the very first entity.
    fn apply_sketch(&mut self, step_id: Uuid, sketch: &Sketch, solve: bool) {
        let frame = match self.resolve_sketch_plane(&sketch.plane) {
            Ok(frame) => frame,
            Err(message) => {
                if matches!(sketch.plane, SketchPlane::Face { .. }) {
                    self.fail_repairable(step_id, &message, RepairTransactionHint::SketchPlaneFace);
                } else {
                    self.fail(step_id, &message);
                }
                return;
            }
        };
        let sketch = &self.resolve_projected_edges(step_id, sketch, &frame, solve);
        // A failed region build still outputs the sketch, so the drawn
        // curves stay visible while the user repairs them.
        let regions = match compute_regions(step_id, sketch, &frame) {
            Ok(regions) => regions,
            Err(e) => {
                self.fail(step_id, &e.to_string());
                Vec::new()
            }
        };
        let lines = sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| {
                let SketchEntity::Line { start, end } = entity else {
                    return None;
                };
                let a = sketch.points.iter().find(|(pid, _)| pid == start)?.1.pos;
                let b = sketch.points.iter().find(|(pid, _)| pid == end)?.1.pos;
                Some((*id, (a, b)))
            })
            .collect();
        let entity_edges = sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| Some((*id, entity_edge(entity, &sketch.points, &frame)?)))
            .collect();
        // A sketch without enclosed areas (open curves) is normal.
        self.sketch_outputs.insert(
            step_id,
            SketchOutput {
                frame,
                sketch: sketch.clone(),
                regions,
                lines,
                entity_edges,
            },
        );
    }

    /// Fixes projected edges at their projected positions, then re-solves the sketch when `solve`.
    fn resolve_projected_edges(
        &mut self,
        step: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        solve: bool,
    ) -> Sketch {
        let mut out = sketch.clone();
        for i in 0..out.entities.len() {
            let (id, SketchEntity::ProjectedEdge { reference }) = &out.entities[i] else {
                continue;
            };
            let id = *id;
            let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
            let edge = match resolved.as_slice() {
                [single] => single.as_edge(),
                _ => None,
            };
            let Some(edge) = edge else {
                self.fail_repairable(
                    step,
                    "A projected edge reference could not be resolved after rebuilding.",
                    RepairTransactionHint::ProjectedEdge,
                );
                continue;
            };
            match project_edge(&edge, frame, id) {
                Ok(Some((points, entity))) => {
                    out.points.extend(
                        points
                            .into_iter()
                            .map(|(pid, pos)| (pid, SketchPoint { pos, fixed: true })),
                    );
                    out.entities[i].1 = entity;
                }
                // An edge seen end-on projects to a single point and draws nothing.
                Ok(None) => {}
                Err(message) => self.fail(step, message),
            }
        }
        if solve && !out.constraints.is_empty() {
            let solved = crate::operation::sketch_solve::solve_sketch(&out, None);
            if solved.status == sketch_solver::SolveStatus::Converged {
                for (id, pos) in solved.positions {
                    out.apply_change(SketchChange::MovePoint { id, pos });
                }
                for (id, radius) in solved.radii {
                    out.apply_change(SketchChange::SetCircleRadius { id, radius });
                }
            } else if sketch.has_projections() {
                self.fail(
                    step,
                    "The sketch constraints no longer solve with its projected geometry.",
                );
            } else {
                self.fail(
                    step,
                    "The sketch constraints do not solve with these dimension values.",
                );
            }
        }
        out
    }

    fn apply_extrude(&mut self, step: Uuid, e: &Extrude) {
        if !e.faces.is_empty() {
            self.apply_face_extrude(step, e);
            return;
        }
        let Some(sketch) = self.sketch_outputs.get(&e.sketch_id) else {
            self.fail(
                step,
                "Extrude references a sketch step that does not exist.",
            );
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            sketch.frame.clone(),
            sketch.regions.clone(),
            sketch.sketch.clone(),
        );
        let selected = self.select_regions(
            step,
            ProfileFeature::Extrude,
            &e.regions,
            e.sketch_id,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(e.regions, RegionSelection::All) {
                self.fail(step, "Extrude has no sketch regions to extrude.");
            }
            return;
        }
        // Resolve the extent to concrete distances behind/in front of the
        // sketch plane before touching the kernel.
        let span = match self.resolve_extent(e, &frame, &selected) {
            Ok(span) => span,
            Err(message) => {
                if matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                    self.fail_repairable(step, &message, RepairTransactionHint::ExtrudeUpToFace);
                } else {
                    self.fail(step, &message);
                }
                return;
            }
        };
        let normal = frame.normal_dir();
        let span = self.subtract_span_into_body(e.mode, span, &normal, &selected[0].face);
        // Build and name each region's prism, fusing in deterministic order.
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let built = match span {
                ExtentSpan::OneSided(depth) => {
                    extrude_region(region, step, &scaled_vector(&normal, depth))
                }
                ExtentSpan::TwoSided { start, end } => {
                    extrude_region_two_sided(region, step, &normal, start, end)
                }
            };
            let Ok(part) = built else {
                self.fail(step, "The extrude failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, e.mode, ProfileFeature::Extrude);
    }

    /// Extrudes planar body faces along their outward normals, one prism per face.
    fn apply_face_extrude(&mut self, step: Uuid, e: &Extrude) {
        if matches!(e.extent, ExtrudeExtent::UpToNext) {
            self.fail(step, "An up-to-next extrude needs sketch regions.");
            return;
        }
        let mut profiles: Vec<FaceProfile> = Vec::new();
        for reference in &e.faces {
            let Some(profile) = self.face_profile(reference) else {
                self.fail_repairable(
                    step,
                    "An extrude face could not be found after rebuilding.",
                    RepairTransactionHint::ExtrudeRegions,
                );
                continue;
            };
            let sub = Shape::from_face(&profile.face);
            if profiles
                .iter()
                .all(|p| !Shape::from_face(&p.face).is_same(&sub))
            {
                profiles.push(profile);
            }
        }
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for profile in &profiles {
            let span = match self.resolve_extent(e, &profile.frame, &[]) {
                Ok(span) => span,
                Err(message) => {
                    if matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                        self.fail_repairable(
                            step,
                            &message,
                            RepairTransactionHint::ExtrudeUpToFace,
                        );
                    } else {
                        self.fail(step, &message);
                    }
                    return;
                }
            };
            let normal = profile.frame.normal_dir();
            let span = self.subtract_span_into_body(e.mode, span, &normal, &profile.face);
            let Ok(part) = extrude_face_profile(profile, step, &normal, span) else {
                self.fail(step, "The extrude failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, e.mode, ProfileFeature::Extrude);
    }

    /// Resolves a planar body face and names its edges and vertices by their neighbor faces.
    fn face_profile(&self, reference: &TopoRef) -> Option<FaceProfile> {
        let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
        let [single] = resolved.as_slice() else {
            return None;
        };
        // The body's own copy carries the orientation the outward normal needs.
        let faces: Vec<Face> = self.body.faces().collect();
        let face = faces
            .iter()
            .find(|f| Shape::from_face(f).is_same(single))?
            .clone();
        let normal = crate::snap::outward_normal(&face)?;
        let centroid = face.centroid();
        let centroid = [centroid.x(), centroid.y(), centroid.z()];
        let frame = ResolvedFrame::on_plane(
            centroid,
            normal.into(),
            &PlaneFrame {
                origin_hint: centroid,
                x_hint: [1.0, 0.0, 0.0],
            },
        );
        let face_sub = Shape::from_face(&face);
        let source = self
            .names
            .name_of(&face_sub)
            .cloned()
            .unwrap_or_else(|| reference.name.clone());
        let mut edges: Vec<(TopoName, Edge)> = face
            .edges()
            .map(|edge| {
                let sub = Shape::from_edge(&edge);
                let neighbor = faces
                    .iter()
                    .find(|f| !Shape::from_face(f).is_same(&face_sub) && face_has_edge(f, &sub))
                    .and_then(|f| self.names.name_of(&Shape::from_face(f)))
                    .cloned()
                    .unwrap_or_else(|| source.clone());
                (neighbor, edge)
            })
            .collect();
        edges.sort_by_key(|(_, edge)| NameRegistry::fingerprint(&Shape::from_edge(edge)));
        let edges = with_indices(edges, |(neighbor, _)| {
            vec![source.clone(), neighbor.clone()]
        });
        let mut vertices: Vec<(Vec<TopoName>, Shape)> = face_sub
            .vertices()
            .map(|vertex| {
                let vertex = Shape::from_vertex(&vertex);
                let mut neighbors: Vec<TopoName> = edges
                    .iter()
                    .filter(|(_, _, (_, e))| edge_touches_vertex(e, &vertex))
                    .map(|(parents, _, _)| parents[1].clone())
                    .collect();
                neighbors.sort();
                neighbors.dedup();
                neighbors.insert(0, source.clone());
                (neighbors, vertex)
            })
            .collect();
        vertices.sort_by_key(|(_, vertex)| NameRegistry::fingerprint(vertex));
        let vertices = with_indices(vertices, |(parents, _)| parents.clone())
            .into_iter()
            .map(|(parents, index, (_, vertex))| (parents, index, vertex))
            .collect();
        Some(FaceProfile {
            source,
            face,
            frame,
            edges: edges
                .into_iter()
                .map(|(parents, index, (_, edge))| (parents, index, edge))
                .collect(),
            vertices,
        })
    }

    /// Flips a blind subtract whose tool would miss the body entirely, so
    /// a positive depth cuts into the material regardless of which way the
    /// sketch plane faces.
    fn subtract_span_into_body(
        &self,
        mode: ExtrudeMode,
        span: ExtentSpan,
        normal: &Direction,
        profile: &Face,
    ) -> ExtentSpan {
        let (ExtrudeMode::Subtract, ExtentSpan::OneSided(depth)) = (mode, span) else {
            return span;
        };
        if body_is_empty(&self.body) {
            return span;
        }
        let cuts = |depth: f64| {
            profile
                .extrude_op(&scaled_vector(normal, depth))
                .shape()
                .and_then(|tool| self.body.intersect_op(&tool).shape())
                .is_ok_and(|common| common.mass() > 1e-9)
        };
        if !cuts(depth) && cuts(-depth) {
            ExtentSpan::OneSided(-depth)
        } else {
            span
        }
    }

    /// Fuses per-region solids and applies the add/subtract mode to the
    /// body, remapping names through every boolean.
    fn merge_feature_tool(
        &mut self,
        step: Uuid,
        parts: Vec<(Shape, NameRegistry)>,
        mode: ExtrudeMode,
        feature: ProfileFeature,
    ) {
        let boolean_error = format!("The {feature} boolean failed in the kernel.");
        let mut combined: Option<(Shape, NameRegistry)> = None;
        for (solid, names) in parts {
            combined = Some(match combined {
                None => (solid, names),
                Some((acc, mut acc_names)) => {
                    let op = acc.fuse_op(&solid);
                    let Ok(result) = op.shape() else {
                        self.fail(step, &boolean_error);
                        return;
                    };
                    acc_names.merge(names);
                    acc_names.apply_history(&op, &result);
                    (result, acc_names)
                }
            });
        }
        let Some((tool, new_names)) = combined else {
            return;
        };
        self.body = match mode {
            ExtrudeMode::Add => {
                if body_is_empty(&self.body) {
                    self.names.merge(new_names);
                    self.names.name_unclaimed_diagnostics(step, &tool);
                    tool
                } else {
                    let op = self.body.fuse_op(&tool);
                    let Ok(result) = op.shape() else {
                        self.fail(step, &boolean_error);
                        return;
                    };
                    self.names.merge(new_names);
                    self.names.apply_operation(&op, step, &result);
                    result
                }
            }
            ExtrudeMode::Subtract => {
                if body_is_empty(&self.body) {
                    self.fail(
                        step,
                        &format!("Subtract {feature} has no body to cut from."),
                    );
                    return;
                }
                let op = self.body.subtract_op(&tool);
                let Ok(result) = op.shape() else {
                    self.fail(step, &boolean_error);
                    return;
                };
                self.names.merge(new_names);
                self.names.apply_operation(&op, step, &result);
                result
            }
            // Places the tool as a separate solid: no boolean touches the
            // existing body, so both name sets carry over unchanged.
            ExtrudeMode::NewBody => {
                if body_is_empty(&self.body) {
                    self.names.merge(new_names);
                    self.names.name_unclaimed_diagnostics(step, &tool);
                    tool
                } else {
                    let combined = Compound::builder().add(&self.body).add(&tool).build();
                    self.names.merge(new_names);
                    combined
                }
            }
        };
    }

    /// Turns an [`ExtrudeExtent`] into concrete distances along the normal.
    fn resolve_extent(
        &self,
        e: &Extrude,
        frame: &ResolvedFrame,
        regions: &[SketchRegion],
    ) -> Result<ExtentSpan, String> {
        const ZERO: &str = "Extrude depth is zero.";
        match &e.extent {
            ExtrudeExtent::Blind { depth } => {
                if depth.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::OneSided(*depth))
            }
            ExtrudeExtent::Symmetric { depth } => {
                if depth.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::TwoSided {
                    start: depth / 2.0,
                    end: depth / 2.0,
                })
            }
            ExtrudeExtent::TwoSides { start, end } => {
                if start.abs() <= 1e-12 && end.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::TwoSided {
                    start: *start,
                    end: *end,
                })
            }
            ExtrudeExtent::ThroughAll => {
                if body_is_empty(&self.body) {
                    return Err("A through-all extrude has no body to pass through.".into());
                }
                // A prism long enough to pass the whole body in both
                // directions. ponytail: bbox-diagonal bound via mesh vertices
                let reach = self.body_reach(frame);
                Ok(ExtentSpan::TwoSided {
                    start: reach,
                    end: reach,
                })
            }
            ExtrudeExtent::UpToFace(reference) => {
                const ERROR: &str = "The extrude end face could not be resolved after rebuilding.";
                let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
                let [single] = resolved.as_slice() else {
                    return Err(ERROR.into());
                };
                let face = single.as_face().ok_or_else(|| ERROR.to_string())?;
                let plane = face.surface().as_plane().ok_or_else(|| ERROR.to_string())?;
                // Distance from the sketch plane to the target along the normal.
                let location = plane.location();
                let target_normal = plane.normal().get_components();
                let to_target = [
                    location.x() - frame.origin[0],
                    location.y() - frame.origin[1],
                    location.z() - frame.origin[2],
                ];
                let target_n: [f64; 3] = target_normal.into();
                let denom = frame.normal[0].mul_add(
                    target_n[0],
                    frame.normal[1].mul_add(target_n[1], frame.normal[2] * target_n[2]),
                );
                if denom.abs() < 1e-9 {
                    return Err(ERROR.into());
                }
                let numerator = to_target[0].mul_add(
                    target_n[0],
                    to_target[1].mul_add(target_n[1], to_target[2] * target_n[2]),
                );
                let depth = numerator / denom;
                if depth.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::OneSided(depth))
            }
            ExtrudeExtent::UpToNext => {
                if body_is_empty(&self.body) {
                    return Err("An up-to-next extrude has no body to reach.".into());
                }
                // Farthest first-hit over the selected regions, so every
                // region reaches its next face.
                let depth = regions
                    .iter()
                    .filter_map(|region| self.first_hit_along_normal(frame, region))
                    .fold(f64::NAN, f64::max);
                if !depth.is_finite() || depth.abs() <= 1e-12 {
                    return Err(
                        "An up-to-next extrude does not hit the body along the normal.".into(),
                    );
                }
                Ok(ExtentSpan::OneSided(depth))
            }
        }
    }

    /// Distance from a region's centroid to the first body triangle along
    /// the sketch normal (backward hits count negative).
    fn first_hit_along_normal(&self, frame: &ResolvedFrame, region: &SketchRegion) -> Option<f64> {
        let c = region.face.centroid();
        let origin = [c.x(), c.y(), c.z()];
        let mesh = self.body.mesh();
        let vertices = mesh.vertices();
        let indices = mesh.indices();
        let mut best: Option<f64> = None;
        for triangle in indices.as_chunks::<3>().0 {
            let corner = |i: usize| {
                let v = &vertices[triangle[i]];
                [v.x(), v.y(), v.z()]
            };
            for direction in [1.0, -1.0] {
                let dir = [
                    frame.normal[0] * direction,
                    frame.normal[1] * direction,
                    frame.normal[2] * direction,
                ];
                if let Some(t) = ray_triangle_f64(origin, dir, corner(0), corner(1), corner(2)) {
                    let signed = t * direction;
                    if best.is_none_or(|b: f64| t < b.abs()) {
                        best = Some(signed);
                    }
                }
            }
        }
        best
    }

    /// A distance guaranteed to span the whole body from the sketch plane.
    fn body_reach(&self, frame: &ResolvedFrame) -> f64 {
        let mut reach: f64 = 1.0;
        for v in self.body.mesh().vertices() {
            let rel = [
                v.x() - frame.origin[0],
                v.y() - frame.origin[1],
                v.z() - frame.origin[2],
            ];
            let along = rel[0].mul_add(
                frame.normal[0],
                rel[1].mul_add(frame.normal[1], rel[2] * frame.normal[2]),
            );
            reach = reach.max(along.abs() * 2.0);
        }
        reach
    }

    /// Resolves a region selection against the sketch's regions.
    #[allow(clippy::too_many_arguments)]
    fn select_regions(
        &mut self,
        step: Uuid,
        feature: ProfileFeature,
        selection: &RegionSelection,
        sketch_id: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        all_regions: Vec<SketchRegion>,
    ) -> Vec<SketchRegion> {
        let chosen = match selection {
            RegionSelection::All => all_regions,
            RegionSelection::Regions(refs) => {
                let mut chosen: Vec<SketchRegion> = Vec::new();
                for r in refs {
                    if let Some(hit) = resolve_region(&all_regions, r, frame) {
                        if chosen.iter().all(|c| c.key != hit.key) {
                            chosen.push(hit.clone());
                        }
                    } else {
                        self.fail_repairable(
                            step,
                            &format!(
                                "A region of the {feature} could not be found after rebuilding."
                            ),
                            RepairTransactionHint::ExtrudeRegions,
                        );
                    }
                }
                chosen
            }
        };
        // Adjacent picks union into one profile: no interior seams to
        // split faces and hinder later fillets/chamfers.
        merge_regions(sketch_id, sketch, frame, chosen)
    }

    fn apply_revolve(&mut self, step: Uuid, r: &Revolve) {
        let Some(sketch) = self.sketch_outputs.get(&r.sketch_id) else {
            self.fail(
                step,
                "Revolve references a sketch step that does not exist.",
            );
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            sketch.frame.clone(),
            sketch.regions.clone(),
            sketch.sketch.clone(),
        );
        if r.angle.abs() <= 1e-9 {
            self.fail(step, "Revolve angle is zero.");
            return;
        }
        let axis = if let Some(axis) = &r.axis {
            match self.resolve_axis(axis) {
                Ok(axis) => axis,
                Err(message) => {
                    self.fail(step, &message);
                    return;
                }
            }
        } else {
            // A revolve without an axis yet builds nothing.
            if r.axis_entity.is_nil() {
                return;
            }
            let Some((a, b)) = sketch.lines.get(&r.axis_entity).copied() else {
                self.fail(step, "The revolve axis line is not in the sketch.");
                return;
            };
            let origin = frame.lift(a);
            let tip = frame.lift(b);
            let axis_vec = [
                tip.x() - origin.x(),
                tip.y() - origin.y(),
                tip.z() - origin.z(),
            ];
            let length = axis_vec[0]
                .mul_add(
                    axis_vec[0],
                    axis_vec[1].mul_add(axis_vec[1], axis_vec[2] * axis_vec[2]),
                )
                .sqrt();
            if length <= 1e-12 {
                self.fail(step, "The revolve axis line is degenerate.");
                return;
            }
            geom::Axis::new(
                &origin,
                &Direction::new(axis_vec[0], axis_vec[1], axis_vec[2]),
            )
        };
        let selected = self.select_regions(
            step,
            ProfileFeature::Revolve,
            &r.regions,
            r.sketch_id,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(r.regions, RegionSelection::All) {
                self.fail(step, "Revolve has no sketch regions to revolve.");
            }
            return;
        }
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let Ok(part) = revolve_region(region, step, &axis, r.angle) else {
                self.fail(step, "The revolve failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, r.mode, ProfileFeature::Revolve);
    }

    fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles or path builds nothing.
        if s.path_entity.is_nil()
            || matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty())
        {
            return;
        }
        let Some(profile) = self.sketch_outputs.get(&s.profile_sketch) else {
            self.fail(
                step,
                "Sweep references a profile sketch that does not exist.",
            );
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            profile.frame.clone(),
            profile.regions.clone(),
            profile.sketch.clone(),
        );
        let Some(path) = self.sketch_outputs.get(&s.path_sketch) else {
            self.fail(step, "Sweep references a path sketch that does not exist.");
            return;
        };
        let Some(path_edge) = path.entity_edges.get(&s.path_entity).cloned() else {
            self.fail(step, "The sweep path entity is not in the path sketch.");
            return;
        };
        let Ok(spine) = occara::shape::Wire::new(&[&path_edge]) else {
            self.fail(step, "The sweep path could not form a spine wire.");
            return;
        };
        let selected = self.select_regions(
            step,
            ProfileFeature::Sweep,
            &s.regions,
            s.profile_sketch,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(s.regions, RegionSelection::All) {
                self.fail(step, "Sweep has no sketch regions to sweep.");
            }
            return;
        }
        let path_key = CurveFragmentKey {
            entity: s.path_entity,
            fragment: 0,
        };
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let Ok(part) = sweep_region(region, step, &spine, &path_edge, path_key) else {
                self.fail(step, "The sweep failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, s.mode, ProfileFeature::Sweep);
    }

    #[allow(clippy::cast_possible_truncation)]
    fn apply_loft(&mut self, step: Uuid, l: &Loft) {
        // A loft still missing its second section builds nothing.
        if l.sections.len() < 2 {
            return;
        }
        let mut sections: Vec<SketchRegion> = Vec::new();
        for sketch_id in &l.sections {
            let Some(output) = self.sketch_outputs.get(sketch_id) else {
                self.fail(step, "Loft references a sketch step that does not exist.");
                return;
            };
            let [region] = output.regions.as_slice() else {
                self.fail(
                    step,
                    "Each loft section sketch must contain exactly one region.",
                );
                return;
            };
            sections.push(region.clone());
        }
        let mut loft = occara::shape::Loft::new_solid();
        let wires: Vec<&occara::shape::Wire> = sections.iter().map(|r| &r.outer).collect();
        loft.add_wires(&wires).ensure_wire_compatibility(true);
        let Ok(solid) = loft.build() else {
            self.fail(
                step,
                "The loft sections are incompatible or failed in the kernel.",
            );
            return;
        };
        let mut names = NameRegistry::default();
        if let Some(cap) = loft.first_shape() {
            names.insert(cap_name(step, &sections[0], CapSide::Start), cap);
        }
        if let Some(cap) = loft.last_shape() {
            let last = sections.len() - 1;
            names.insert(cap_name(step, &sections[last], CapSide::End), cap);
        }
        // The kernel remakes lateral edges, so lateral faces are attributed
        // geometrically: a lateral face has corners at both endpoints of the
        // section fragment it was skinned from.
        for face in solid.faces() {
            let sub = Shape::from_face(&face);
            if names.name_of(&sub).is_some() {
                continue;
            }
            'sections: for (ordinal, region) in sections.iter().enumerate() {
                for (key, edge) in &region.boundary_edges {
                    if face_touches_edge_endpoints(&sub, edge) {
                        names.insert(
                            TopoName {
                                step,
                                kind: SubshapeKind::Face,
                                tag: NameTag::LoftSide {
                                    section: ordinal as u32,
                                    boundary: *key,
                                },
                                parents: vec![],
                            },
                            sub.clone(),
                        );
                        break 'sections;
                    }
                }
            }
        }
        self.merge_feature_tool(step, vec![(solid, names)], l.mode, ProfileFeature::Loft);
    }

    /// Places the source document's model and names its faces and edges
    /// after the source's names.
    fn apply_insert(&mut self, step: Uuid, insert: &Insert) {
        let source = match self
            .sources
            .built(insert.source)
            .and_then(|built| insert.target.select(built))
        {
            Ok(built) => built,
            Err(e) => {
                self.fail(step, &e.to_string());
                return;
            }
        };
        if body_is_empty(&source.shape) {
            self.fail(step, &InsertError::Empty.to_string());
            return;
        }
        self.occurrences.push(Occurrence {
            step,
            source,
            placement: crate::occurrence::isometry(&insert.placement),
            grounded: insert.grounded,
        });
    }

    fn group_of(&self, mut part: PartRef) -> PartRef {
        while let Some(parent) = self.joined.get(&part) {
            part = *parent;
        }
        part
    }

    fn group_grounded(&self, group: PartRef) -> bool {
        group == PartRef::Own
            || self
                .occurrences
                .iter()
                .any(|o| o.grounded && self.group_of(PartRef::Insert(o.step)) == group)
    }

    fn snap_world_frame(&self, snap: &Snap) -> Result<Isometry3<f64>, JointSnapError> {
        match snap.part {
            PartRef::Own => Ok(snap_frame(&self.names, &self.body, snap)?),
            PartRef::Insert(step) => {
                let occurrence = self
                    .occurrences
                    .iter()
                    .find(|o| o.step == step)
                    .ok_or(JointSnapError::NotInserted)?;
                let local = snap_frame(&occurrence.source.names, &occurrence.source.shape, snap)?;
                Ok(occurrence.placement * local)
            }
        }
    }

    fn apply_joint(&mut self, joint_step: &Step, joint: &Joint) {
        let step = joint_step.id;
        let (Some(moving), Some(fixed)) = (&joint.moving, &joint.fixed) else {
            return;
        };
        if moving.part == fixed.part {
            self.fail(step, "Both snaps of this joint are on the same part.");
            return;
        }
        let frames = self
            .snap_world_frame(moving)
            .and_then(|m| Ok((m, self.snap_world_frame(fixed)?)));
        let (moving_frame, fixed_frame) = match frames {
            Ok(frames) => frames,
            Err(JointSnapError::NotInserted) => {
                self.fail(step, &JointSnapError::NotInserted.to_string());
                return;
            }
            Err(JointSnapError::Snap(e)) => {
                self.fail_repairable(step, &e.to_string(), RepairTransactionHint::JointSnap);
                return;
            }
        };
        let facing = if joint.flip {
            UnitQuaternion::identity()
        } else {
            UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        };
        let rest = Isometry3::from_parts(
            Translation3::from(Vector3::from(joint.offset)),
            UnitQuaternion::from_axis_angle(&Vector3::z_axis(), joint.angle_deg.to_radians()),
        );
        let parts = [moving.part, fixed.part];
        let constraint = JointConstraint {
            kind: joint.kind,
            parts,
            frames: [
                self.pose(moving.part).inverse() * moving_frame,
                self.pose(fixed.part).inverse() * fixed_frame,
            ],
            rest,
            facing,
        };
        let (mut moving_group, mut fixed_group) =
            (self.group_of(moving.part), self.group_of(fixed.part));
        let grounded = [
            self.group_grounded(moving_group),
            self.group_grounded(fixed_group),
        ];
        self.joint_grounding.push(JointGrounding {
            step,
            moving: grounded[0],
            fixed: grounded[1],
        });
        if moving_group != fixed_group && !(grounded[0] && grounded[1]) {
            let mut delta = fixed_frame * rest * facing * moving_frame.inverse();
            if grounded[0] {
                std::mem::swap(&mut moving_group, &mut fixed_group);
                delta = delta.inverse();
            }
            for index in 0..self.occurrences.len() {
                if self.group_of(PartRef::Insert(self.occurrences[index].step)) == moving_group {
                    let occurrence = &mut self.occurrences[index];
                    occurrence.placement = delta * occurrence.placement;
                }
            }
        } else if !constraint.holds(&self.poses()) {
            if parts.iter().all(|p| self.part_grounded(*p)) {
                self.fail(
                    step,
                    "Both parts are grounded, so the joint can't move either.",
                );
                return;
            }
            let groups = [moving_group, fixed_group];
            if !self.solve_joints(&constraint, groups) {
                let (holding, _) = self
                    .joints
                    .iter()
                    .rev()
                    .find(|(_, held)| {
                        groups.contains(&self.group_of(held.parts[0]))
                            && held
                                .parts
                                .iter()
                                .any(|p| parts.contains(p) && !self.part_grounded(*p))
                    })
                    .expect(
                        "a part of the pair that is not grounded was joined by an earlier joint",
                    );
                self.fail(step, &format!("This joint conflicts with {holding}."));
                return;
            }
        }
        if moving_group != fixed_group {
            self.joined.insert(moving_group, fixed_group);
        }
        self.joints.push((joint_step.name.clone(), constraint));
    }

    fn part_grounded(&self, part: PartRef) -> bool {
        match part {
            PartRef::Own => true,
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .any(|o| o.step == step && o.grounded),
        }
    }

    fn pose(&self, part: PartRef) -> Isometry3<f64> {
        match part {
            PartRef::Own => Isometry3::identity(),
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .find(|o| o.step == step)
                .map_or_else(Isometry3::identity, |o| o.placement),
        }
    }

    fn poses(&self) -> BTreeMap<PartRef, Isometry3<f64>> {
        std::iter::once(PartRef::Own)
            .chain(self.occurrences.iter().map(|o| PartRef::Insert(o.step)))
            .map(|p| (p, self.pose(p)))
            .collect()
    }

    /// Solves `added` with every joint already holding the parts of `groups`,
    /// moving their parts that are not grounded. Leaves the placements as
    /// they were when the joints can't all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [PartRef; 2]) -> bool {
        let joints: Vec<&JointConstraint> = self
            .joints
            .iter()
            .map(|(_, j)| j)
            .filter(|j| groups.contains(&self.group_of(j.parts[0])))
            .chain([added])
            .collect();
        let free: Vec<PartRef> = self
            .occurrences
            .iter()
            .map(|o| PartRef::Insert(o.step))
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.part_grounded(*p))
            .collect();
        let mut poses = self.poses();
        if !joint_solver::solve(&joints, &mut poses, &free) {
            return false;
        }
        for occurrence in &mut self.occurrences {
            occurrence.placement = poses[&PartRef::Insert(occurrence.step)];
        }
        true
    }

    fn apply_pattern(&mut self, step: Uuid, p: &Pattern) {
        if p.source_steps().is_empty() {
            return;
        }
        let mut indices: Vec<usize> = Vec::new();
        for id in p.source_steps() {
            let Some(i) = self.snapshots.iter().position(|(s, _)| s == id) else {
                self.fail(
                    step,
                    "A pattern source step does not exist before the pattern.",
                );
                return;
            };
            indices.push(i);
        }
        let first = *indices.iter().min().expect("sources checked non-empty");
        let last = *indices.iter().max().expect("sources checked non-empty");
        let before = if first == 0 {
            Compound::builder().build()
        } else {
            self.snapshots[first - 1].1.clone()
        };
        let after = self.snapshots[last].1.clone();
        // Material the source range added and removed.
        let empty = || Compound::builder().build();
        let delta_add = if body_is_empty(&before) {
            after.clone()
        } else {
            let op = after.subtract_op(&before);
            let Ok(delta) = op.shape() else {
                self.fail(step, "The pattern delta boolean failed in the kernel.");
                return;
            };
            delta
        };
        let delta_sub = if body_is_empty(&before) || body_is_empty(&after) {
            empty()
        } else {
            let op = before.subtract_op(&after);
            let Ok(delta) = op.shape() else {
                self.fail(step, "The pattern delta boolean failed in the kernel.");
                return;
            };
            delta
        };
        if body_is_empty(&delta_add) && body_is_empty(&delta_sub) {
            self.fail(step, "The pattern source steps changed no material.");
            return;
        }
        let Some(transforms) = self.pattern_transforms(step, p) else {
            return;
        };
        let deltas = PatternDeltas {
            sub_mass: delta_sub.mass(),
            add: delta_add,
            sub: delta_sub,
        };
        let mut body = BodyMeasure::default();
        let (mut short_cuts, mut loose_joins) = (Vec::new(), Vec::new());
        for (offset, transformation) in transforms.iter().enumerate() {
            let index = u32::try_from(offset).unwrap_or(u32::MAX).saturating_add(1);
            let Some(fit) =
                self.apply_pattern_instance(step, index, transformation, &deltas, &mut body)
            else {
                return;
            };
            if !fit.cuts_fully {
                short_cuts.push((index + 1).to_string());
            }
            if !fit.touches {
                loose_joins.push((index + 1).to_string());
            }
        }
        let plural = |list: &[String]| list.len() > 1;
        if !short_cuts.is_empty() {
            let verb = if plural(&short_cuts) { "cut" } else { "cuts" };
            self.warn_instances(step, &short_cuts, &format!("{verb} less than the original"));
        }
        if !loose_joins.is_empty() {
            let verb = if plural(&loose_joins) {
                "don't"
            } else {
                "doesn't"
            };
            self.warn_instances(step, &loose_joins, &format!("{verb} touch the body"));
        }
    }

    fn warn_instances(&mut self, step: Uuid, instances: &[String], what: &str) {
        let noun = if instances.len() > 1 {
            "Instances"
        } else {
            "Instance"
        };
        self.warnings.push(StepError {
            step,
            message: format!("{noun} {} {what}.", instances.join(", ")),
        });
    }

    /// Applies one transformed copy of the pattern deltas to the body,
    /// `None` when a kernel boolean failed.
    fn apply_pattern_instance(
        &mut self,
        step: Uuid,
        index: u32,
        transformation: &geom::Transformation,
        deltas: &PatternDeltas,
        body: &mut BodyMeasure,
    ) -> Option<InstanceFit> {
        let mut fit = InstanceFit {
            cuts_fully: true,
            touches: true,
        };
        for (delta, subtract) in [(&deltas.add, false), (&deltas.sub, true)] {
            if body_is_empty(delta) {
                continue;
            }
            let op = delta.transform_op(transformation);
            let Ok(copy) = op.shape() else {
                self.fail(step, "The pattern transform failed in the kernel.");
                return None;
            };
            if coincides(&copy, delta) {
                continue;
            }
            // Copied faces inherit their source subshape's name as parent.
            let mut names = NameRegistry::default();
            for face in delta.faces() {
                let sub = Shape::from_face(&face);
                let Some(source) = self.names.name_of(&sub).cloned() else {
                    continue;
                };
                for moved in op.modified(&sub) {
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::PatternInstance { index },
                            parents: vec![source.clone()],
                        },
                        moved,
                    );
                }
            }
            if subtract {
                if body_is_empty(&self.body) {
                    continue;
                }
                let bop = self.body.subtract_op(&copy);
                let Ok(result) = bop.shape() else {
                    self.fail(step, "The pattern boolean failed in the kernel.");
                    return None;
                };
                let before = body.mass.unwrap_or_else(|| self.body.mass());
                let after = result.mass();
                fit.cuts_fully &= before - after >= deltas.sub_mass * (1.0 - 1e-3);
                *body = BodyMeasure {
                    mass: Some(after),
                    solids: None,
                };
                self.names.merge(names);
                self.names.apply_operation(&bop, step, &result);
                self.body = result;
            } else if body_is_empty(&self.body) {
                self.names.merge(names);
                self.names.name_unclaimed_diagnostics(step, &copy);
                self.body = copy;
                *body = BodyMeasure::default();
            } else {
                let bop = self.body.fuse_op(&copy);
                let Ok(result) = bop.shape() else {
                    self.fail(step, "The pattern boolean failed in the kernel.");
                    return None;
                };
                let before = body.solids.unwrap_or_else(|| self.body.solids().len());
                let after = result.solids().len();
                fit.touches &= after <= before;
                *body = BodyMeasure {
                    mass: None,
                    solids: Some(after),
                };
                self.names.merge(names);
                self.names.apply_operation(&bop, step, &result);
                self.body = result;
            }
        }
        Some(fit)
    }

    /// Instance transforms of a pattern, without the identity instance.
    fn pattern_transforms(&mut self, step: Uuid, p: &Pattern) -> Option<Vec<geom::Transformation>> {
        match p {
            Pattern::Mirror { plane, .. } => match self.resolve_sketch_plane(plane) {
                Ok(frame) => {
                    let origin = Point::new(frame.origin[0], frame.origin[1], frame.origin[2]);
                    let normal = frame.normal_dir();
                    let mirror_plane = origin.plane_axis_with(&normal);
                    Some(vec![geom::Transformation::plane_mirror(&mirror_plane)])
                }
                Err(message) => {
                    self.fail(step, &message);
                    None
                }
            },
            Pattern::Linear {
                direction,
                along,
                flip,
                count,
                spacing,
                ..
            } => {
                if *count < 2 {
                    self.fail(step, "Pattern count must be at least two.");
                    return None;
                }
                let direction = match along.as_ref().map(|a| self.resolve_axis(a)) {
                    None => *direction,
                    Some(Ok(axis)) => {
                        let (x, y, z) = axis.direction().get_components();
                        let side = if *flip { -1.0 } else { 1.0 };
                        [x * side, y * side, z * side]
                    }
                    Some(Err(message)) => {
                        self.fail(step, &message);
                        return None;
                    }
                };
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    self.fail(step, "The pattern direction is degenerate.");
                    return None;
                }
                Some(
                    (1..*count)
                        .map(|i| {
                            let d = f64::from(i) * spacing / length;
                            geom::Transformation::translation(&Vector::new(
                                direction[0] * d,
                                direction[1] * d,
                                direction[2] * d,
                            ))
                        })
                        .collect(),
                )
            }
            Pattern::Circular {
                axis, count, angle, ..
            } => {
                if *count < 2 {
                    self.fail(step, "Pattern count must be at least two.");
                    return None;
                }
                let axis = match self.resolve_axis(axis) {
                    Ok(axis) => axis,
                    Err(message) => {
                        self.fail(step, &message);
                        return None;
                    }
                };
                let per_instance = angle / f64::from(*count);
                Some(
                    (1..*count)
                        .map(|i| geom::Transformation::rotation(&axis, per_instance * f64::from(i)))
                        .collect(),
                )
            }
        }
    }

    /// Resolves an [`AxisRef`] against the model walked so far.
    fn resolve_axis(&self, r: &AxisRef) -> Result<geom::Axis, String> {
        match r {
            AxisRef::World(axis) => {
                let (x, y, z) = match axis {
                    WorldAxis::X => (1.0, 0.0, 0.0),
                    WorldAxis::Y => (0.0, 1.0, 0.0),
                    WorldAxis::Z => (0.0, 0.0, 1.0),
                };
                Ok(geom::Axis::new(
                    &Point::new(0.0, 0.0, 0.0),
                    &Direction::new(x, y, z),
                ))
            }
            AxisRef::PlaneNormal(plane) => {
                let frame = self.resolve_sketch_plane(plane)?;
                Ok(geom::Axis::new(
                    &Point::new(frame.origin[0], frame.origin[1], frame.origin[2]),
                    &frame.normal_dir(),
                ))
            }
            AxisRef::Datum(id) => {
                let frame = self
                    .datum_frames
                    .get(id)
                    .ok_or("The pattern axis references a datum plane that does not exist.")?;
                Ok(geom::Axis::new(
                    &Point::new(frame.origin[0], frame.origin[1], frame.origin[2]),
                    &frame.normal_dir(),
                ))
            }
            AxisRef::SketchLine { sketch, entity } => {
                let output = self
                    .sketch_outputs
                    .get(sketch)
                    .ok_or("The pattern axis references a sketch that does not exist.")?;
                let (a, b) = output
                    .lines
                    .get(entity)
                    .copied()
                    .ok_or("The pattern axis line is not in the sketch.")?;
                let origin = output.frame.lift(a);
                let tip = output.frame.lift(b);
                let direction = [
                    tip.x() - origin.x(),
                    tip.y() - origin.y(),
                    tip.z() - origin.z(),
                ];
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    return Err("The pattern axis line is degenerate.".into());
                }
                Ok(geom::Axis::new(
                    &origin,
                    &Direction::new(direction[0], direction[1], direction[2]),
                ))
            }
            AxisRef::Edge(reference) => {
                const ERROR: &str = "The pattern axis edge could not be resolved.";
                let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
                let [single] = resolved.as_slice() else {
                    return Err(ERROR.into());
                };
                let edge = single.as_edge().ok_or_else(|| ERROR.to_string())?;
                if let Some(axis) = edge.circle_axis() {
                    return Ok(axis);
                }
                let (a, b) = edge.endpoints();
                let (a, b) = (a.point(), b.point());
                let direction = [b.x() - a.x(), b.y() - a.y(), b.z() - a.z()];
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    return Err(ERROR.into());
                }
                Ok(geom::Axis::new(
                    &a,
                    &Direction::new(direction[0], direction[1], direction[2]),
                ))
            }
        }
    }

    fn apply_fillet(&mut self, step: Uuid, f: &Fillet) {
        let mut unresolved = false;
        let chosen: Vec<Edge> = match &f.target {
            FilletTarget::WholeBody => self.body.edges().collect(),
            FilletTarget::Face(r) => {
                // A face ref must resolve to exactly one live face, which is
                // then expanded to its boundary edges.
                let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
                match resolved.as_slice() {
                    [single] => single.as_face().map(|face| face.edges().collect()),
                    _ => None,
                }
                .unwrap_or_else(|| {
                    unresolved = true;
                    Vec::new()
                })
            }
            FilletTarget::Edges(refs) => {
                let mut edges = Vec::new();
                for r in refs {
                    let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
                    let live: Vec<Edge> = resolved.iter().filter_map(|s| s.as_edge()).collect();
                    // Resolved shapes of any other kind count as unresolved.
                    if live.is_empty() || live.len() != resolved.len() {
                        unresolved = true;
                        continue;
                    }
                    edges.extend(live);
                }
                edges
            }
        };
        if unresolved {
            self.fail_repairable(
                step,
                "A fillet reference could not be resolved after rebuilding.",
                RepairTransactionHint::FilletTarget,
            );
        }
        // An empty pick list is a fillet still being set up, not an error.
        if chosen.is_empty() {
            return;
        }
        self.apply_edge_feature(step, &chosen, EdgeFeature::Fillet { radius: f.radius });
    }

    fn apply_chamfer(&mut self, step: Uuid, c: &Chamfer) {
        let mut unresolved = false;
        let ChamferTarget::Edges(refs) = &c.target;
        let mut chosen: Vec<Edge> = Vec::new();
        for r in refs {
            let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
            let live: Vec<Edge> = resolved.iter().filter_map(|s| s.as_edge()).collect();
            // Resolved shapes of any other kind count as unresolved.
            if live.is_empty() || live.len() != resolved.len() {
                unresolved = true;
                continue;
            }
            chosen.extend(live);
        }
        if unresolved {
            self.fail_repairable(
                step,
                "A chamfer reference could not be resolved after rebuilding.",
                RepairTransactionHint::ChamferTarget,
            );
        }
        // An empty pick list is a chamfer still being set up, not an error.
        if chosen.is_empty() {
            return;
        }
        self.apply_edge_feature(
            step,
            &chosen,
            EdgeFeature::Chamfer {
                distance: c.distance,
            },
        );
    }

    #[allow(clippy::cast_possible_truncation)]
    fn apply_hole(&mut self, step: Uuid, hole: &Hole) {
        if hole.centers.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, "A hole has no body to cut from.");
            return;
        }
        let frame = match self.resolve_sketch_plane(&hole.plane) {
            Ok(frame) => frame,
            Err(message) => {
                self.fail(step, &message);
                return;
            }
        };
        let span = match self.resolve_hole_extent(hole, &frame) {
            Ok(span) => span,
            Err(message) => {
                self.fail(step, &message);
                return;
            }
        };
        // Build one cutting tool per center and name its wall faces.
        let mut names = NameRegistry::default();
        let mut tool: Option<Shape> = None;
        for (index, center) in hole.centers.iter().enumerate() {
            let sections = hole_tool_sections(&frame, *center, hole.kind, span);
            for (section, solid) in sections.iter().enumerate() {
                for face in solid.faces() {
                    // Curved faces are the drilled walls.
                    if face.surface().as_plane().is_some() {
                        continue;
                    }
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::HoleWall {
                                center: index as u32,
                                section: section as u8,
                            },
                            parents: vec![],
                        },
                        Shape::from_face(&face),
                    );
                }
                tool = Some(tool.map_or_else(|| solid.clone(), |acc| acc.fuse(solid)));
            }
        }
        let Some(tool) = tool else {
            return;
        };
        let op = self.body.subtract_op(&tool);
        let Ok(result) = op.shape() else {
            self.fail(step, "The hole cut failed in the kernel.");
            return;
        };
        self.names.merge(names);
        self.names.apply_history(&op, &result);
        self.name_hole_rims(step, &result);
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }

    /// Rim edges: edges of a hole wall shared with another named face.
    #[allow(clippy::cast_possible_truncation)]
    fn name_hole_rims(&mut self, step: Uuid, result: &Shape) {
        let walls: Vec<(u32, Shape)> = result
            .faces()
            .filter_map(|f| {
                let sub = Shape::from_face(&f);
                match self.names.name_of(&sub) {
                    Some(TopoName {
                        step: s,
                        tag: NameTag::HoleWall { center, .. },
                        ..
                    }) if *s == step => Some((*center, sub)),
                    _ => None,
                }
            })
            .collect();
        for (center, wall) in &walls {
            let Some(wall_face) = wall.as_face() else {
                continue;
            };
            let mut boundary: Vec<Shape> =
                wall_face.edges().map(|e| Shape::from_edge(&e)).collect();
            boundary.sort_by_key(NameRegistry::fingerprint);
            for (side, edge) in boundary.into_iter().enumerate() {
                if self.names.name_of(&edge).is_some() {
                    continue;
                }
                let adjacent = result.faces().any(|f| {
                    let candidate = Shape::from_face(&f);
                    !candidate.is_same(wall)
                        && face_has_edge(&f, &edge)
                        && self.names.name_of(&candidate).is_some()
                });
                if !adjacent {
                    continue;
                }
                self.names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Edge,
                        tag: NameTag::HoleRim {
                            center: *center,
                            side: side as u8,
                        },
                        parents: vec![],
                    },
                    edge,
                );
            }
        }
    }

    /// Hole extents resolve like extrudes, without region context.
    fn resolve_hole_extent(
        &self,
        hole: &Hole,
        frame: &ResolvedFrame,
    ) -> Result<ExtentSpan, String> {
        let stand_in = Extrude {
            sketch_id: Uuid::nil(),
            extent: hole.extent.clone(),
            mode: ExtrudeMode::Subtract,
            regions: RegionSelection::All,
            faces: Vec::new(),
        };
        self.resolve_extent(&stand_in, frame, &[])
    }

    fn apply_shell(&mut self, step: Uuid, shell: &Shell) {
        if shell.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, "A shell has no body to hollow.");
            return;
        }
        let mut unresolved = false;
        let mut chosen: Vec<Face> = Vec::new();
        for r in &shell.faces {
            let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
            let live: Vec<Face> = resolved.iter().filter_map(|s| s.as_face()).collect();
            // Resolved shapes of any other kind count as unresolved.
            if live.is_empty() || live.len() != resolved.len() {
                unresolved = true;
                continue;
            }
            chosen.extend(live);
        }
        if unresolved {
            self.fail_repairable(
                step,
                "A shell reference could not be resolved after rebuilding.",
                RepairTransactionHint::ShellFaces,
            );
        }
        if chosen.is_empty() {
            return;
        }
        let picked: Vec<&Face> = chosen.iter().collect();
        let hollow = |thickness: f64| {
            let mut builder = self.body.shell();
            builder.faces_to_remove(&picked).offset(thickness);
            let result = builder.build().ok()?;
            // OCCT falls back to a zero offset without an error when it cannot offset, keeping the face count.
            (result.faces().count() != self.body.faces().count()).then_some((builder, result))
        };
        let Some((builder, result)) = hollow(shell.thickness) else {
            // Thin walls that do build mean the thickness is the input to change.
            let message = if hollow(shell.thickness / 10.0).is_some() {
                "The walls are too thick for this body. Try a smaller thickness."
            } else {
                "The shell failed for this body. Try a smaller thickness or other faces."
            };
            self.fail(step, message);
            return;
        };
        // Capture source face names before the remap.
        let sources: Vec<(Shape, Option<TopoName>)> = self
            .body
            .faces()
            .map(|f| {
                let sub = Shape::from_face(&f);
                let name = self.names.name_of(&sub).cloned();
                (sub, name)
            })
            .collect();
        // Removed faces are reported as modified into the opening rim, so
        // the history remap carries their names onto the rim faces.
        self.names.apply_history(&builder, &result);
        // Kept faces generate their inner offset counterpart.
        for (face, name) in &sources {
            let parents: Vec<TopoName> = name.clone().into_iter().collect();
            for generated in builder.generated(face) {
                if generated.as_face().is_some() {
                    self.names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::ShellInnerFace,
                            parents: parents.clone(),
                        },
                        generated,
                    );
                }
            }
        }
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }

    /// Shared fillet/chamfer path: build, remap names through kernel
    /// history, and name the created faces and their boundary edges.
    fn apply_edge_feature(&mut self, step: Uuid, chosen: &[Edge], feature: EdgeFeature) {
        let built: Result<(Shape, Box<dyn occara::shape::ShapeHistory>), ()> = match feature {
            EdgeFeature::Fillet { radius } => {
                let mut builder = self.body.fillet();
                for edge in chosen {
                    builder.add(radius, edge);
                }
                builder
                    .build()
                    .map(|shape| {
                        (
                            shape,
                            Box::new(builder) as Box<dyn occara::shape::ShapeHistory>,
                        )
                    })
                    .map_err(|_| ())
            }
            EdgeFeature::Chamfer { distance } => {
                let mut builder = self.body.chamfer();
                for edge in chosen {
                    builder.add(distance, edge);
                }
                builder
                    .build()
                    .map(|shape| {
                        (
                            shape,
                            Box::new(builder) as Box<dyn occara::shape::ShapeHistory>,
                        )
                    })
                    .map_err(|_| ())
            }
        };
        let Ok((result, history)) = built else {
            self.fail(step, feature.kernel_error());
            return;
        };
        // Capture target names and body vertices before the remap.
        let targets: Vec<(Edge, Option<TopoName>)> = chosen
            .iter()
            .map(|e| (e.clone(), self.names.name_of(&Shape::from_edge(e)).cloned()))
            .collect();
        let old_vertices: Vec<Shape> = self
            .body
            .vertices()
            .map(|v| Shape::from_vertex(&v))
            .collect();
        self.names.apply_history(&*history, &result);

        // Created faces: rolled/flattened faces from each target edge, plus
        // corner patches generated from vertices where target edges meet.
        let mut created_faces: Vec<(Shape, Vec<TopoName>)> = Vec::new();
        for (edge, target_name) in &targets {
            let parents: Vec<TopoName> = target_name.clone().into_iter().collect();
            for generated in history.generated(&Shape::from_edge(edge)) {
                if generated.as_face().is_some() {
                    created_faces.push((generated, parents.clone()));
                }
            }
        }
        for vertex in &old_vertices {
            let mut parents: Vec<TopoName> = targets
                .iter()
                .filter(|(e, _)| edge_touches_vertex(e, vertex))
                .filter_map(|(_, n)| n.clone())
                .collect();
            parents.sort_unstable();
            for generated in history.generated(vertex) {
                if generated.as_face().is_some() {
                    created_faces.push((generated, parents.clone()));
                }
            }
        }
        for (face, parents) in &created_faces {
            self.names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: feature.face_tag(),
                    parents: parents.clone(),
                },
                face.clone(),
            );
        }
        // Boundary edges only after every created face carries its name, an
        // edge between two created faces needs both to be named.
        for (face, parents) in &created_faces {
            self.name_feature_boundary_edges(step, face, parents, &result, feature);
        }
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }

    /// Names each boundary edge of a created face after the adjacent named
    /// face it runs along.
    fn name_feature_boundary_edges(
        &mut self,
        step: Uuid,
        created_face: &Shape,
        target_parents: &[TopoName],
        result: &Shape,
        feature: EdgeFeature,
    ) {
        let Some(face) = created_face.as_face() else {
            return;
        };
        let mut boundary: Vec<Shape> = face.edges().map(|e| Shape::from_edge(&e)).collect();
        boundary.sort_by_key(NameRegistry::fingerprint);
        for (side, edge) in boundary.into_iter().enumerate() {
            let adjacent = result.faces().find(|f| {
                let candidate = Shape::from_face(f);
                !candidate.is_same(created_face)
                    && face_has_edge(f, &edge)
                    && self.names.name_of(&candidate).is_some()
            });
            let Some(adjacent) = adjacent else { continue };
            let mut parents = target_parents.to_vec();
            if let Some(n) = self.names.name_of(&Shape::from_face(&adjacent)) {
                parents.push(n.clone());
            }
            self.names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: feature.boundary_edge_tag(u8::try_from(side).unwrap_or(u8::MAX)),
                    parents,
                },
                edge,
            );
        }
    }
}

/// Resolves a stored region reference: exact key, then probe containment,
/// then unique best boundary overlap.
fn resolve_region<'a>(
    regions: &'a [SketchRegion],
    r: &RegionRef,
    frame: &ResolvedFrame,
) -> Option<&'a SketchRegion> {
    if let Some(hit) = regions.iter().find(|reg| reg.key == r.key) {
        return Some(hit);
    }
    let probe = frame.lift(r.probe);
    if let Some(hit) = regions.iter().find(|reg| reg.face.contains_point(&probe)) {
        return Some(hit);
    }
    best_boundary_overlap(regions.iter().map(|reg| (&reg.boundary, reg)), &r.boundary)
}

/// Extrudes one region and names its caps, side faces, cap edges, and spine edges.
fn extrude_region(
    region: &SketchRegion,
    step: Uuid,
    vector: &Vector,
) -> Result<(Shape, NameRegistry), ()> {
    let op = region.face.extrude_op(vector);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    name_prism_caps(&mut names, &op, step, region, CapSide::Start, CapSide::End);
    name_prism_sides_and_spines(&mut names, &op, step, region);
    Ok((solid, names))
}

/// A planar body face as an extrude profile, its edges and vertices keyed
/// by their name parents plus an index among equal parents.
struct FaceProfile {
    source: TopoName,
    face: Face,
    /// Frame on the face with the normal pointing out of the body.
    frame: ResolvedFrame,
    edges: Vec<(Vec<TopoName>, u32, Edge)>,
    vertices: Vec<(Vec<TopoName>, u32, Shape)>,
}

/// Pairs each item with its parents and its index among items with the same parents, keeping order.
fn with_indices<T>(
    items: Vec<T>,
    parents: impl Fn(&T) -> Vec<TopoName>,
) -> Vec<(Vec<TopoName>, u32, T)> {
    let mut out: Vec<(Vec<TopoName>, u32, T)> = Vec::new();
    for item in items {
        let key = parents(&item);
        let index = u32::try_from(out.iter().filter(|(k, _, _)| *k == key).count())
            .expect("a face has fewer than u32::MAX subshapes");
        out.push((key, index, item));
    }
    out
}

/// Extrudes one body face and names its caps, side faces, cap edges, and spine edges.
fn extrude_face_profile(
    profile: &FaceProfile,
    step: Uuid,
    normal: &Direction,
    span: ExtentSpan,
) -> Result<(Shape, NameRegistry), ()> {
    let (start, end) = match span {
        ExtentSpan::OneSided(depth) => (0.0, depth),
        ExtentSpan::TwoSided { start, end } => (start, end),
    };
    let mut names = NameRegistry::default();
    let mut solids: Vec<Shape> = Vec::new();
    for (depth, side) in [(end, CapSide::End), (-start, CapSide::Start)] {
        if depth.abs() <= 1e-12 {
            continue;
        }
        let op = profile.face.extrude_op(&scaled_vector(normal, depth));
        solids.push(op.shape().map_err(|_| ())?);
        if let Some(cap) = op.last_shape() {
            name_face_cap(&mut names, &op, step, profile, &cap, side);
        }
        name_face_sides_and_spines(&mut names, &op, step, profile);
    }
    match solids.as_slice() {
        [single] => Ok((single.clone(), names)),
        [up, down] => {
            let fuse = up.fuse_op(down);
            let solid = fuse.shape().map_err(|_| ())?;
            names.apply_history(&fuse, &solid);
            Ok((solid, names))
        }
        _ => Err(()),
    }
}

fn name_face_cap(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    profile: &FaceProfile,
    cap: &Shape,
    side: CapSide,
) {
    let Some(cap_face) = cap.as_face() else {
        return;
    };
    names.insert(
        TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::FaceExtrudeCap { side },
            parents: vec![profile.source.clone()],
        },
        cap.clone(),
    );
    for (parents, index, edge) in &profile.edges {
        for side_face in op.generated(&Shape::from_edge(edge)) {
            let Some(side_face) = side_face.as_face() else {
                continue;
            };
            for cap_edge in cap_face.edges() {
                let cap_edge = Shape::from_edge(&cap_edge);
                if face_has_edge(&side_face, &cap_edge) {
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Edge,
                            tag: NameTag::FaceExtrudeCapEdge {
                                side,
                                index: *index,
                            },
                            parents: parents.clone(),
                        },
                        cap_edge,
                    );
                }
            }
        }
    }
}

fn name_face_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    profile: &FaceProfile,
) {
    for (parents, index, edge) in &profile.edges {
        for face in op.generated(&Shape::from_edge(edge)) {
            if face.as_face().is_some() {
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Face,
                        tag: NameTag::FaceExtrudeSide { index: *index },
                        parents: parents.clone(),
                    },
                    face,
                );
            }
        }
    }
    for (parents, index, vertex) in &profile.vertices {
        for spine in op.generated(vertex) {
            if spine.as_edge().is_some() {
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Edge,
                        tag: NameTag::FaceExtrudeSpineEdge { index: *index },
                        parents: parents.clone(),
                    },
                    spine,
                );
            }
        }
    }
}

/// Symmetric extrude: two half prisms fused. The outer caps carry the cap
/// names (down's far cap is `Start`, up's far cap is `End`), the coplanar
/// inner caps are consumed by the fuse.
/// Two prisms fused, `start` behind and `end` in front of the sketch plane.
/// The outer caps carry the cap names, the coplanar inner caps are consumed
/// by the fuse. One zero side degrades to a single prism.
fn extrude_region_two_sided(
    region: &SketchRegion,
    step: Uuid,
    normal: &Direction,
    start: f64,
    end: f64,
) -> Result<(Shape, NameRegistry), ()> {
    if start.abs() <= 1e-12 {
        return extrude_region(region, step, &scaled_vector(normal, end));
    }
    if end.abs() <= 1e-12 {
        return extrude_region(region, step, &scaled_vector(normal, -start));
    }
    let up_op = region.face.extrude_op(&scaled_vector(normal, end));
    let down_op = region.face.extrude_op(&scaled_vector(normal, -start));
    let up = up_op.shape().map_err(|_| ())?;
    let down = down_op.shape().map_err(|_| ())?;

    let mut names = NameRegistry::default();
    if let Some(cap) = down_op.last_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap.clone());
        name_cap_edges(&mut names, &down_op, step, region, &cap, CapSide::Start);
    }
    if let Some(cap) = up_op.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap.clone());
        name_cap_edges(&mut names, &up_op, step, region, &cap, CapSide::End);
    }
    name_prism_sides_and_spines(&mut names, &up_op, step, region);
    name_prism_sides_and_spines(&mut names, &down_op, step, region);

    let fuse = up.fuse_op(&down);
    let solid = fuse.shape().map_err(|_| ())?;
    names.apply_history(&fuse, &solid);
    Ok((solid, names))
}

/// A full revolution has no caps, so cap naming only happens on partial sweeps.
fn revolve_region(
    region: &SketchRegion,
    step: Uuid,
    axis: &geom::Axis,
    angle: f64,
) -> Result<(Shape, NameRegistry), ()> {
    let op = region.face.revolve_op(axis, angle);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    if angle.abs() < std::f64::consts::TAU - 1e-9 {
        name_prism_caps(&mut names, &op, step, region, CapSide::Start, CapSide::End);
    }
    name_prism_sides_and_spines(&mut names, &op, step, region);
    Ok((solid, names))
}

/// Sweeps one region along the spine, naming caps like extrudes and side
/// faces from (profile fragment, path fragment) pairs.
fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    spine: &occara::shape::Wire,
    path_edge: &Edge,
    path_key: CurveFragmentKey,
) -> Result<(Shape, NameRegistry), ()> {
    let op = region.face.pipe_op(spine);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap);
    }
    let spine_sub = Shape::from_edge(path_edge);
    for (boundary, edge) in &region.boundary_edges {
        for face in op.generated_pipe(&spine_sub, &Shape::from_edge(edge)) {
            if face.as_face().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::SweepSide {
                        profile: *boundary,
                        path: path_key,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    Ok((solid, names))
}

/// Fixed points and the entity a projected edge resolves to.
type Projection = (Vec<(Uuid, Point2D)>, SketchEntity);

/// What a model edge projects to, `None` when it degenerates to a point.
fn project_edge(
    edge: &Edge,
    frame: &ResolvedFrame,
    id: Uuid,
) -> Result<Option<Projection>, &'static str> {
    use crate::operation::sketch::projected_point_ids;
    let [start_id, end_id, center_id] = projected_point_ids(id);
    let world = |p: &Point| [p.x(), p.y(), p.z()];
    let (first, last) = edge.endpoints();
    let (first, last) = (first.point(), last.point());
    let (a, b) = (frame.project(world(&first)), frame.project(world(&last)));
    if edge.is_line() {
        if (a.x - b.x).hypot(a.y - b.y) < 1e-9 {
            return Ok(None);
        }
        return Ok(Some((
            vec![(start_id, a), (end_id, b)],
            SketchEntity::Line {
                start: start_id,
                end: end_id,
            },
        )));
    }
    let unsupported =
        "Only straight edges and circles parallel to the sketch plane can be projected.";
    let axis = edge.circle_axis().ok_or(unsupported)?;
    let (nx, ny, nz) = axis.direction().get_components();
    let [fx, fy, fz] = frame.normal;
    if nx.mul_add(fx, ny.mul_add(fy, nz * fz)).abs() < 1.0 - 1e-9 {
        return Err(unsupported);
    }
    let center = frame.project(world(&axis.location()));
    let radius = (a.x - center.x).hypot(a.y - center.y);
    if (a.x - b.x).hypot(a.y - b.y) < 1e-9 {
        return Ok(Some((
            vec![(center_id, center)],
            SketchEntity::Circle {
                center: center_id,
                radius,
            },
        )));
    }
    // An arc's centroid lies on the bisector of its sweep, so it tells the
    // counterclockwise order of the endpoints.
    let mid = frame.project(world(&edge.centroid()));
    let a0 = (a.y - center.y).atan2(a.x - center.x);
    let a1 = (b.y - center.y).atan2(b.x - center.x);
    let bisector = (a1 - a0).rem_euclid(std::f64::consts::TAU).mul_add(0.5, a0);
    let ccw = bisector
        .cos()
        .mul_add(mid.x - center.x, bisector.sin() * (mid.y - center.y))
        > 0.0;
    let (s, e) = if ccw { (a, b) } else { (b, a) };
    Ok(Some((
        vec![(center_id, center), (start_id, s), (end_id, e)],
        SketchEntity::Arc {
            center: center_id,
            start: start_id,
            end: end_id,
        },
    )))
}

/// World-space B-Rep edge of one raw sketch entity, `None` when degenerate.
fn entity_edge(
    entity: &SketchEntity,
    points: &[(Uuid, crate::operation::sketch::SketchPoint)],
    frame: &ResolvedFrame,
) -> Option<Edge> {
    use std::f64::consts::TAU;
    let pos = |id: &Uuid| points.iter().find(|(pid, _)| pid == id).map(|(_, p)| p.pos);
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            ((a.x - b.x).hypot(a.y - b.y) > 1e-12)
                .then(|| Edge::line(&frame.lift(a), &frame.lift(b)))
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            (*radius > 1e-12).then(|| Edge::circle(&frame.lift(c), &frame.normal_dir(), *radius))
        }
        SketchEntity::ProjectedEdge { .. } => None,
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = (s.x - c.x).hypot(s.y - c.y);
            if radius <= 1e-12 {
                return None;
            }
            let a0 = (s.y - c.y).atan2(s.x - c.x);
            let a1 = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (a1 - a0).rem_euclid(TAU);
            if sweep <= 1e-9 || sweep >= TAU - 1e-9 {
                return None;
            }
            let mid_angle = sweep.mul_add(0.5, a0);
            let m = Point2D::new(
                radius.mul_add(mid_angle.cos(), c.x),
                radius.mul_add(mid_angle.sin(), c.y),
            );
            Some(Edge::arc_of_circle(
                &frame.lift(s),
                &frame.lift(m),
                &frame.lift(e),
            ))
        }
    }
}

fn cap_name(step: Uuid, region: &SketchRegion, side: CapSide) -> TopoName {
    TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeCap {
            region: region.key.clone(),
            side,
        },
        parents: vec![],
    }
}

fn name_prism_caps(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
    first: CapSide,
    last: CapSide,
) {
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, region, first), cap.clone());
        name_cap_edges(names, op, step, region, &cap, first);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, region, last), cap.clone());
        name_cap_edges(names, op, step, region, &cap, last);
    }
}

/// Side faces from boundary fragments and spine edges from profile vertices.
fn name_prism_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
) {
    for (boundary, edge) in &region.boundary_edges {
        for face in op.generated(&Shape::from_edge(edge)) {
            if face.as_face().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::ExtrudeSide {
                        boundary: *boundary,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    for vertex in Shape::from_face(&region.face).vertices() {
        let vertex = Shape::from_vertex(&vertex);
        let mut incident: Vec<CurveFragmentKey> = region
            .boundary_edges
            .iter()
            .filter(|(_, e)| edge_touches_vertex(e, &vertex))
            .map(|(k, _)| *k)
            .collect();
        incident.sort_unstable();
        let pair = match incident.as_slice() {
            [] => continue,
            [only] => [*only, *only],
            [a, b, ..] => [*a, *b],
        };
        for spine in op.generated(&vertex) {
            if spine.as_edge().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: NameTag::ExtrudeSpineEdge {
                        point: Uuid::nil(),
                        incident: pair,
                    },
                    parents: vec![],
                },
                spine,
            );
        }
    }
}

/// Cap edges derived by adjacency: the edge shared by the cap face and the
/// side face swept from `boundary`. Cap edges must not fall back to
/// diagnostic names, everything pickable is semantically named.
fn name_cap_edges(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
    cap: &Shape,
    side: CapSide,
) {
    let Some(cap_face) = cap.as_face() else {
        return;
    };
    for (boundary, edge) in &region.boundary_edges {
        for side_face in op.generated(&Shape::from_edge(edge)) {
            let Some(side_face) = side_face.as_face() else {
                continue;
            };
            for cap_edge in cap_face.edges() {
                if face_has_edge(&side_face, &Shape::from_edge(&cap_edge)) {
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Edge,
                            tag: NameTag::ExtrudeCapEdge {
                                boundary: *boundary,
                                side,
                            },
                            parents: vec![],
                        },
                        Shape::from_edge(&cap_edge),
                    );
                }
            }
        }
    }
}

/// True when the face has corner vertices at both endpoints of the edge.
fn face_touches_edge_endpoints(face: &Shape, edge: &Edge) -> bool {
    let (a, b) = edge.endpoints();
    let close = |target: &occara::shape::Vertex| {
        let t = target.point();
        face.vertices().any(|v| {
            let p = v.point();
            (p.x() - t.x()).hypot(p.y() - t.y()).hypot(p.z() - t.z()) < 1e-7
        })
    };
    close(&a) && close(&b)
}

fn face_has_edge(face: &Face, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

fn edge_touches_vertex(edge: &Edge, vertex: &Shape) -> bool {
    let (a, b) = edge.endpoints();
    Shape::from_vertex(&a).is_same(vertex) || Shape::from_vertex(&b).is_same(vertex)
}

fn face_frame(
    names: &NameRegistry,
    reference: &TopoRef,
    hint: &PlaneFrame,
) -> Option<ResolvedFrame> {
    let resolved = names.resolve_ref(reference, REF_TOLERANCE);
    let [single] = resolved.as_slice() else {
        return None;
    };
    let plane = single.as_face()?.surface().as_plane()?;
    let location = plane.location();
    let normal = plane.normal().get_components();
    Some(ResolvedFrame::on_plane(
        [location.x(), location.y(), location.z()],
        normal.into(),
        hint,
    ))
}

/// Solid sections of one hole tool, ordered from the surface inward.
fn hole_tool_sections(
    frame: &ResolvedFrame,
    center: Point2D,
    kind: HoleKind,
    span: ExtentSpan,
) -> Vec<Shape> {
    let center_world = frame.lift(center);
    let world = [center_world.x(), center_world.y(), center_world.z()];
    let (behind, ahead) = match span {
        ExtentSpan::OneSided(depth) => {
            if depth >= 0.0 {
                (0.0, depth)
            } else {
                (-depth, 0.0)
            }
        }
        ExtentSpan::TwoSided { start, end } => (start, end),
    };
    let axis_at = |along: f64, flip: bool| {
        let sign = if flip { -1.0 } else { 1.0 };
        let base = Point::new(
            frame.normal[0].mul_add(along, world[0]),
            frame.normal[1].mul_add(along, world[1]),
            frame.normal[2].mul_add(along, world[2]),
        );
        let dir = Direction::new(
            frame.normal[0] * sign,
            frame.normal[1] * sign,
            frame.normal[2] * sign,
        );
        geom::PlaneAxis::new(&base, &dir)
    };
    let full = behind + ahead;
    if full <= 1e-12 {
        return Vec::new();
    }
    // Main bore spanning the whole extent, drilled from `behind` upward.
    let main_radius = match kind {
        HoleKind::Simple { diameter }
        | HoleKind::Counterbore { diameter, .. }
        | HoleKind::Countersink { diameter, .. } => diameter / 2.0,
    };
    let mut sections = vec![Shape::cylinder(&axis_at(-behind, false), main_radius, full)];
    // The counterbore/countersink opens at the sketch plane, into the
    // direction the hole is drilled.
    let flip = ahead <= 1e-12;
    match kind {
        HoleKind::Simple { .. } => {}
        HoleKind::Counterbore {
            bore_diameter,
            bore_depth,
            ..
        } => {
            sections.push(Shape::cylinder(
                &axis_at(0.0, flip),
                bore_diameter / 2.0,
                bore_depth.min(full),
            ));
        }
        HoleKind::Countersink {
            diameter,
            sink_diameter,
            angle,
        } => {
            let depth = ((sink_diameter - diameter) / 2.0) / (angle / 2.0).tan();
            if depth > 1e-12 {
                sections.push(Shape::cone(
                    &axis_at(0.0, flip),
                    sink_diameter / 2.0,
                    diameter / 2.0,
                    depth.min(full),
                ));
            }
        }
    }
    sections
}

/// Möller-Trumbore in f64, `None` on miss or grazing hits.
fn ray_triangle_f64(
    origin: [f64; 3],
    dir: [f64; 3],
    v0: [f64; 3],
    v1: [f64; 3],
    v2: [f64; 3],
) -> Option<f64> {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1].mul_add(b[2], -(a[2] * b[1])),
            a[2].mul_add(b[0], -(a[0] * b[2])),
            a[0].mul_add(b[1], -(a[1] * b[0])),
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]));
    let e1 = sub(v1, v0);
    let e2 = sub(v2, v0);
    let pvec = cross(dir, e2);
    let det = dot(e1, pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let svec = sub(origin, v0);
    let u = dot(svec, pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = cross(svec, e1);
    let v = dot(dir, qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, qvec) * inv_det;
    (t > 1e-9).then_some(t)
}

fn body_is_empty(shape: &Shape) -> bool {
    shape.faces().next().is_none()
}

fn scaled_vector(d: &Direction, s: f64) -> Vector {
    let (dx, dy, dz) = d.get_components();
    Vector::new(dx * s, dy * s, dz * s)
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
