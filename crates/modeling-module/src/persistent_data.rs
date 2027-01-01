use crate::body::{BodyId, PieceMark};
use crate::expression::{check_name, Expression, Units};
use crate::flat_pattern::FlatPattern;
use crate::number::{Input, Number};
use crate::operation::{
    chamfer::{ChamferChange, ChamferTarget},
    coil::CoilChange,
    combine::CombineChange,
    fillet::FilletChange,
    hole::HoleChange,
    loft::{LoftChange, LoftEnd},
    move_body::MoveBodyChange,
    on_cylinder::AxisEnd,
    sketch::SketchChange,
    thread_step::ThreadChange,
    ModelingChange, ModelingOperation, Operation,
};
use crate::parameters::Parameters;
use crate::topo::name::TopoName;
use module::{CheckError, DataSection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod expressions;
mod folders;
mod plain_parameters;
mod settled;
mod transaction;

pub use crate::built_model::{
    BuiltModel, Derive, Derived, HandleAnchor, Lookups, ModelBounds, ModelProjection, NextSide,
    PlacedImage, RoundSeat, Snapped, ToolPreview, Turned, WallThread,
};
pub use crate::step_error::{LostPick, StepError, StepNote, StepWarning};
pub use crate::walk::CylinderSeat;
pub use crate::walk::{WalkCache, Walking};
pub use folders::Folder;
pub use plain_parameters::{Fitted, Formulas, InnerFormulas, ParameterReads, TypedNote};
pub use settled::{Settled, SettledPoint, SettledRadius, SettledStep};
pub use transaction::{
    BodyEntry, ClearBody, Create, Delete, ModelingTransaction, Rename, RenameBody, Reorder,
    SetBodyMaterial,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Step {
    pub id: Uuid,
    pub name: String,
    pub operation: ModelingOperation,
    /// Number of the first `Part N` this step creates, later ones count up from it.
    pub part_number: Option<u32>,
    /// Inputs typed as expressions, which the walk evaluates over the operation's values.
    pub expressions: Vec<(Input, Expression)>,
    /// Whether the walk skips this step.
    pub suppressed: bool,
    /// Whether edits made apart met in this sketch, so the walk solves it. Replay sets it, no
    /// transaction or project file holds it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub merged: bool,
    /// Leaves no wall between bodies that touch each other where this step adds to them, which steps
    /// saved before it can keep inside the solid.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins_touching: bool,
    /// What tells the picked pieces of cut bodies from the pieces beside them, none for a body
    /// picked before version 26 stored it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub piece_marks: Vec<PieceMark>,
}

impl Step {
    /// Whether a walk applies `other` as it does this step, both with the values of their
    /// expressions put in, or both without. A name only shows in its messages, and what an
    /// expression reads decides just its value and the error of the step.
    pub(crate) fn applies_like(&self, other: &Self) -> bool {
        let Self {
            id,
            name: _,
            operation,
            part_number,
            expressions,
            suppressed,
            merged,
            joins_touching,
            piece_marks,
        } = self;
        *id == other.id
            && *part_number == other.part_number
            && *suppressed == other.suppressed
            && *merged == other.merged
            && *joins_touching == other.joins_touching
            && *piece_marks == other.piece_marks
            && (expressions.iter().map(|(input, _)| input))
                .eq(other.expressions.iter().map(|(input, _)| input))
            && *operation == other.operation
    }
}

/// The part of the data a walk reads ([`DataSection::part_eq`]): all of it but names and materials.
///
/// So a build holds through a rename and a material change. A walk whose messages name a step or
/// body reads [`NAMES`] too.
pub const WALKED: &str = "walked";

/// What the steps and bodies are called ([`DataSection::part_eq`]).
pub const NAMES: &str = "names";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentData {
    pub(crate) steps: Vec<Step>,
    /// Names given to bodies, which otherwise show a default name.
    body_names: Vec<(BodyId, String)>,
    /// The material each body was given, `None` for no material on purpose
    /// (`docs/specs/materials.md` section 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    body_materials: Vec<(BodyId, Option<Uuid>)>,
    parameters: Parameters,
    units: Units,
    /// How bodies are laid flat, those laid flat in some other way than by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flat_patterns: Vec<(BodyId, FlatPattern)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    folders: Vec<Folder>,
}

/// The entry of `entries` for the body `id` of `model`, also under an id a reorder changed.
fn entry_of<'a, T>(
    entries: &'a [(BodyId, T)],
    model: &BuiltModel,
    id: &BodyId,
) -> Option<&'a (BodyId, T)> {
    entries.iter().find(|(named, _)| named == id).or_else(|| {
        let stored_as = |named| model.body(named).is_some_and(|body| body.id == *id);
        entries.iter().find(|(named, _)| stored_as(named))
    })
}

/// Where the material of a body comes from (`docs/specs/materials.md` section 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyMaterial {
    /// Its own entry, `None` for no material on purpose.
    Own(Option<Uuid>),
    /// The entry of `from`, the nearest body it was cut or copied from that has one.
    Inherited {
        from: BodyId,
        material: Option<Uuid>,
    },
    /// Neither it nor a body it came from has an entry.
    None,
}

impl BodyMaterial {
    /// The material it resolves to, `None` for no material.
    #[must_use]
    pub const fn material(&self) -> Option<Uuid> {
        match self {
            Self::Own(material) | Self::Inherited { material, .. } => *material,
            Self::None => None,
        }
    }
}

/// The transaction recording `change` of the sketch in step `step_id`.
fn settle((step_id, change): (Uuid, SketchChange)) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    }
}

impl Step {
    /// The picked edge `error` names, when the step picks edges.
    #[must_use]
    pub fn named_edge(&self, error: &crate::step_error::WalkError) -> Option<&TopoName> {
        let edges = match &self.operation {
            ModelingOperation::Fillet(f) => f.edges_of_set(error.fillet_set().unwrap_or(0))?,
            ModelingOperation::Chamfer(c) => {
                let ChamferTarget::Edges(edges) = &c.target;
                edges.as_slice()
            }
            ModelingOperation::Flange(f) => &f.edges,
            ModelingOperation::ConvertToSheet(c) => &c.bends,
            _ => return None,
        };
        Some(&edges.get(error.named_edge()?)?.name)
    }

    /// The edits an edit draft of this step opens with when its dialog shows it as `opened`, the
    /// way such a step is made today.
    #[must_use]
    pub fn opening_edits(&self, opened: &ModelingOperation) -> Vec<ModelingTransaction> {
        let step_id = self.id;
        let mut edits: Vec<_> = self
            .operation
            .changes_to(opened)
            .into_iter()
            .map(|change| ModelingTransaction::Edit { step_id, change })
            .collect();
        let mut step = self.clone();
        for edit in &edits {
            step.apply_edit(edit.clone());
        }
        // A later edit of the same field replaces the one that moved an expression to another input or negated it.
        let set =
            |input: Input, expression: Option<Expression>| ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                settled: None,
            };
        let holds = |step: &Self, input| step.expressions.iter().any(|(i, _)| *i == input);
        let gone = self.expressions.iter().map(|(input, _)| *input);
        edits.extend(
            gone.filter(|input| !holds(&step, *input))
                .map(|input| set(input, None)),
        );
        let changed = step
            .expressions
            .iter()
            .filter(|typed| !self.expressions.contains(typed));
        edits.extend(changed.map(|(input, expression)| set(*input, Some(expression.clone()))));
        edits
    }

    /// Applies an edit or expression transaction, ignoring every other transaction. What the
    /// sketch solve of an expression settled on, when it solved or took the stored one.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_edit(&mut self, edit: ModelingTransaction) -> Option<Settled> {
        match edit {
            ModelingTransaction::Edit { change, .. } => {
                let renamed = match change {
                    crate::operation::ModelingChange::ToChamfer => {
                        Some((Number::Radius, Number::Distance))
                    }
                    crate::operation::ModelingChange::ToFillet => {
                        Some((Number::Distance, Number::Radius))
                    }
                    crate::operation::ModelingChange::Hole(HoleChange::SetDrill(Some(_))) => {
                        Some((Number::Depth, Number::HoleDepth))
                    }
                    _ => None,
                };
                // An old blind hole stored its depth signed along the normal, a drilled one along the drill.
                let negated = matches!(
                    (&change, &self.operation),
                    (
                        crate::operation::ModelingChange::Hole(HoleChange::SetDrill(Some(drill))),
                        ModelingOperation::Hole(hole),
                    ) if hole.drill.is_none() && !drill.flipped
                );
                let drops_numbers = matches!(
                    change,
                    crate::operation::ModelingChange::Coil(
                        CoilChange::SetSize(_) | CoilChange::SetSection(_)
                    ) | crate::operation::ModelingChange::Fillet(
                        FilletChange::RemoveSet(_) | FilletChange::SetEnd { end: None, .. }
                    ) | crate::operation::ModelingChange::Thread(
                        ThreadChange::SetKind(_)
                            | ThreadChange::SetSize(_)
                            | ThreadChange::SetLength(_)
                    ) | crate::operation::ModelingChange::Chamfer(ChamferChange::SetUneven(_))
                        | crate::operation::ModelingChange::ToFillet
                        | crate::operation::ModelingChange::Combine(CombineChange::SetMode(_))
                );
                let freed = freed_weight(&change);
                let edges = self.hole_edges();
                let end = self.hole_end();
                // Leaving Align drops its Offset, typed or as an expression.
                if matches!(
                    change,
                    crate::operation::ModelingChange::Move(MoveBodyChange::SetAlign(None))
                ) {
                    self.expressions
                        .retain(|(input, _)| *input != Input::Number(Number::Offset));
                }
                self.operation.apply_change(change);
                self.follow_hole_edges(&edges);
                // A free end has no weight, so a tangent one starts over however the old weight was typed.
                if let Some(weight) = freed {
                    self.expressions
                        .retain(|(input, _)| *input != Input::Number(weight));
                }
                // Another cylinder or end leaves nothing of what its numbers were typed for.
                if end.is_some() && self.hole_end() != end {
                    self.expressions.retain(|(input, _)| {
                        !matches!(input, Input::Number(Number::FromEnd | Number::Around))
                    });
                }
                // The converted size keeps the expression it was typed as.
                if let Some((from, to)) =
                    renamed.filter(|(_, to)| to.get(&self.operation).is_some())
                {
                    for (input, expression) in &mut self.expressions {
                        if *input == Input::Number(from) {
                            *input = Input::Number(to);
                            if negated {
                                *expression = expression.negated();
                            }
                        }
                    }
                }
                // Switching what sizes a coil, its section, a chamfer or a Combine's mode or taking a radius from a fillet drops the expressions of the numbers that stop being typed.
                if drops_numbers {
                    let operation = &self.operation;
                    self.expressions.retain(|(input, _)| input.is_in(operation));
                }
            }
            ModelingTransaction::ReplaceReferences { replacements, .. } => {
                self.operation.replace_references(&replacements);
            }
            ModelingTransaction::MarkPieces { marks, .. } => self.piece_marks = marks,
            ModelingTransaction::SetExpression {
                input,
                expression,
                settled,
                ..
            } => {
                self.expressions.retain(|(i, _)| *i != input);
                // Parameter changes never switch the mode, so a depth reading them keeps today's.
                if let (
                    Input::Number(Number::Depth),
                    ModelingOperation::Extrude(extrude),
                    Some(typed),
                ) = (input, &mut self.operation, &expression)
                {
                    if !typed.is_plain() {
                        extrude.pin_mode();
                    }
                }
                // A diameter read from an expression is no screw's any more, whatever it is now.
                if let (
                    Input::Number(Number::Diameter),
                    ModelingOperation::Hole(hole),
                    Some(typed),
                ) = (input, &mut self.operation, &expression)
                {
                    if !typed.is_plain() {
                        hole.size = None;
                    }
                }
                if let Some(expression) = expression {
                    self.expressions.push((input, expression));
                    return self.settle_plain_expressions_to(settled.as_ref());
                }
            }
            _ => {}
        }
        None
    }
}

impl Step {
    fn hole_edges(&self) -> Vec<TopoName> {
        match &self.operation {
            ModelingOperation::Hole(hole) => hole
                .references
                .iter()
                .map(|r| r.edge.name.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The cylinder a hole sits on, with the end its distance counts from.
    fn hole_end(&self) -> Option<(TopoName, AxisEnd)> {
        match &self.operation {
            ModelingOperation::Hole(hole) => hole
                .cylinder
                .as_ref()
                .map(|on| (on.face.name.clone(), on.end)),
            _ => None,
        }
    }

    /// Moves the From edge expressions with the edges they were typed for, dropping those of edges gone.
    fn follow_hole_edges(&mut self, before: &[TopoName]) {
        let after = self.hole_edges();
        let slots = [Number::FromEdge1, Number::FromEdge2];
        self.expressions.retain_mut(|(input, _)| {
            let Some(old) = slots.iter().position(|n| *input == Input::Number(*n)) else {
                return true;
            };
            let Some(new) = before
                .get(old)
                .and_then(|edge| after.iter().position(|a| a == edge))
            else {
                return false;
            };
            *input = Input::Number(slots[new]);
            true
        });
    }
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

    /// Whether the user named any body.
    #[must_use]
    pub const fn names_bodies(&self) -> bool {
        !self.body_names.is_empty()
    }

    /// The name of the body `id` of `model`, also when it was named under an id a reorder changed.
    #[must_use]
    pub fn body_name_in(&self, model: &BuiltModel, id: &BodyId) -> Option<&str> {
        self.named_as(model, id).map(|(_, name)| name)
    }

    /// The id the body `id` of `model` is named under, with that name.
    #[must_use]
    pub fn named_as(&self, model: &BuiltModel, id: &BodyId) -> Option<(&BodyId, &str)> {
        entry_of(&self.body_names, model, id).map(|(named, name)| (named, name.as_str()))
    }

    /// The id the flat pattern of the body `id` of `model` is stored under, with that pattern.
    #[must_use]
    pub fn flat_pattern_in(
        &self,
        model: &BuiltModel,
        id: &BodyId,
    ) -> Option<(&BodyId, &FlatPattern)> {
        entry_of(&self.flat_patterns, model, id).map(|(body, pattern)| (body, pattern))
    }

    /// The flat pattern of each body one was saved for, also of bodies not in the model now.
    #[must_use]
    pub fn flat_patterns(&self) -> &[(BodyId, FlatPattern)] {
        &self.flat_patterns
    }

    /// The flat pattern stored under exactly `id`.
    pub(crate) fn stored_flat_pattern(&self, id: &BodyId) -> Option<&FlatPattern> {
        let stored = self.flat_patterns.iter().find(|(body, _)| body == id);
        stored.map(|(_, pattern)| pattern)
    }

    /// The id the body `id` of `model` has its material entry under, with that entry, also when
    /// a reorder changed its id. The dialog writes under it, so a body never holds two entries.
    #[must_use]
    pub fn material_entry(
        &self,
        model: &BuiltModel,
        id: &BodyId,
    ) -> Option<(&BodyId, Option<Uuid>)> {
        self.body_materials
            .iter()
            .find(|(set, _)| set == id)
            .or_else(|| {
                self.body_materials
                    .iter()
                    .find(|(set, _)| model.current_id(set) == Some(id))
            })
            .map(|(set, material)| (set, *material))
    }

    /// The material the body `id` of `model` has by the rules of `docs/specs/materials.md`
    /// section 3, before the library says whether it holds that material.
    #[must_use]
    pub fn body_material(&self, model: &BuiltModel, id: &BodyId) -> BodyMaterial {
        if let Some((_, material)) = self.material_entry(model, id) {
            return BodyMaterial::Own(material);
        }
        let mut seen = vec![id];
        let mut from = model.came_from(id);
        while let Some(source) = from.filter(|source| !seen.contains(source)) {
            if let Some((_, material)) = self.material_entry(model, source) {
                return BodyMaterial::Inherited {
                    from: source.clone(),
                    material,
                };
            }
            seen.push(source);
            from = model.came_from(source);
        }
        BodyMaterial::None
    }

    /// The entry stored under exactly `id`.
    #[must_use]
    pub fn stored_material(&self, id: &BodyId) -> Option<Option<Uuid>> {
        self.body_materials
            .iter()
            .find(|(set, _)| set == id)
            .map(|(_, material)| *material)
    }

    /// The material set on each body, `None` for a body set to no material, also of bodies not in
    /// the model now.
    #[must_use]
    pub fn body_materials(&self) -> &[(BodyId, Option<Uuid>)] {
        &self.body_materials
    }

    /// Puts the material `now` gives for the one of each body entry in its place.
    pub fn replace_materials(&mut self, now: impl Fn(Uuid) -> Uuid) {
        for (_, material) in &mut self.body_materials {
            *material = material.map(&now);
        }
    }

    /// Whether a body entry names `material`.
    #[must_use]
    pub fn uses_material(&self, material: Uuid) -> bool {
        self.body_materials
            .iter()
            .any(|(_, set)| *set == Some(material))
    }

    /// The changes that give every body entry naming `material` no material, also the entry of a
    /// body not in the model now, as deleting the material does.
    #[must_use]
    pub fn clear_material(&self, material: Uuid) -> Vec<ModelingTransaction> {
        self.body_materials
            .iter()
            .filter(|(_, set)| *set == Some(material))
            .map(|(id, _)| {
                ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                    id: id.clone(),
                    material: None,
                })
            })
            .collect()
    }

    /// Whether `other` holds the same, in whatever order bodies were named and laid flat. A changed
    /// name or flat pattern goes to the end of its list, so that order only tells which came last.
    #[must_use]
    pub fn same_by_body(&self, other: &Self) -> bool {
        // No body has two entries in a list.
        fn alike<T: PartialEq>(entries: &[(BodyId, T)], others: &[(BodyId, T)]) -> bool {
            entries.len() == others.len() && entries.iter().all(|entry| others.contains(entry))
        }
        let Self {
            steps,
            body_names,
            body_materials,
            parameters,
            units,
            flat_patterns,
            folders,
        } = self;
        alike(body_names, &other.body_names)
            && alike(flat_patterns, &other.flat_patterns)
            && *body_materials == other.body_materials
            && *steps == other.steps
            && *parameters == other.parameters
            && *units == other.units
            && *folders == other.folders
    }

    /// The names the user gave bodies, by the id each had then.
    #[must_use]
    pub fn body_names(&self) -> &[(BodyId, String)] {
        &self.body_names
    }

    #[must_use]
    pub const fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    #[must_use]
    pub const fn units(&self) -> Units {
        self.units
    }

    /// `transactions` as they go into the log on top of this data, in order: each that solves a
    /// sketch stores what the solve settled on, so replay applies that instead of solving
    /// (`docs/specs/saved-format.md` section 13), and a sketch without [`Sketch::settles`] that
    /// needs it gets it in a change of its own.
    ///
    /// [`Sketch::settles`]: crate::operation::sketch::Sketch::settles
    #[must_use]
    pub fn settled(&self, transactions: Vec<ModelingTransaction>) -> Vec<ModelingTransaction> {
        let set: Vec<String> = transactions
            .iter()
            .filter_map(|tx| match tx {
                ModelingTransaction::SetParameter(set) => Some(set),
                _ => None,
            })
            .filter(|set| {
                let mut same = self.parameters.iter().filter(|p| p.name == set.name);
                same.all(|p| p.expression != set.expression)
            })
            .map(|set| set.name.clone())
            .collect();
        if set.is_empty() && !transactions.iter().any(ModelingTransaction::may_solve) {
            return transactions;
        }
        let mut data = self.clone();
        let mut recorded: Vec<_> = transactions.into_iter().map(|tx| data.record(tx)).collect();
        let mut settling = data.settling_readers(&set);
        for step in &data.steps {
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                continue;
            };
            if settling.iter().any(|(id, _)| *id == step.id) {
                continue;
            }
            let before = self.steps.iter().find(|s| s.id == step.id);
            let before = before.map(|before| &before.operation);
            if before == Some(&step.operation) {
                continue;
            }
            let before = match before {
                Some(ModelingOperation::Sketch(before)) => Some(before),
                _ => None,
            };
            settling.extend(
                sketch
                    .settling_change(before)
                    .map(|change| (step.id, change)),
            );
        }
        recorded.extend(settling.into_iter().map(settle));
        recorded
    }

    /// The changes that let the copies of this part follow when parameters `names` of the assembly
    /// around it change, in each sketch that reads one of them and needs it.
    #[must_use]
    pub fn settled_for_outer(&self, names: &[String]) -> Vec<ModelingTransaction> {
        let own = |name: &String| self.parameters.iter().any(|p| p.name == *name);
        let read: Vec<String> = names.iter().filter(|name| !own(name)).cloned().collect();
        self.settling_readers(&read)
            .into_iter()
            .map(settle)
            .collect()
    }

    /// The sketches with geometry placed from polygons or copies that the walk solves for parameters
    /// `names`, and does not let follow yet. What it leaves behind there does not show in the stored
    /// sketch.
    fn settling_readers(&self, names: &[String]) -> Vec<(Uuid, SketchChange)> {
        let read: Vec<String> = names
            .iter()
            .flat_map(|name| self.parameters.readers(name))
            .collect();
        if read.is_empty() {
            return vec![];
        }
        self.steps
            .iter()
            .filter(|step| step.solves_for(&read))
            .filter_map(|step| {
                let ModelingOperation::Sketch(sketch) = &step.operation else {
                    return None;
                };
                Some((step.id, sketch.settling_nested()?))
            })
            .collect()
    }

    /// Applies `tx`, giving it back with what its sketch solves settled on.
    fn record(&mut self, tx: ModelingTransaction) -> ModelingTransaction {
        match tx {
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                settled: None,
            } => {
                let settled = self
                    .steps
                    .iter_mut()
                    .find(|s| s.id == step_id)
                    .and_then(|step| {
                        step.apply_edit(ModelingTransaction::SetExpression {
                            step_id,
                            input,
                            expression: expression.clone(),
                            settled: None,
                        })
                    });
                ModelingTransaction::SetExpression {
                    step_id,
                    input,
                    expression,
                    settled,
                }
            }
            ModelingTransaction::DeleteParameter {
                name,
                value,
                settled: None,
            } => {
                let settled =
                    self.delete_parameter(&name, value.as_deref(), Step::settle_plain_expressions);
                ModelingTransaction::DeleteParameter {
                    name,
                    value,
                    settled,
                }
            }
            tx => {
                self.apply(tx.clone());
                tx
            }
        }
    }

    /// Removes parameter `name`, putting `value` where it was used, and stores the plain numbers
    /// of each step with `settle`. What the sketches settled on, when any did.
    fn delete_parameter(
        &mut self,
        name: &str,
        value: Option<&str>,
        settle: impl FnMut(&mut Step) -> Option<SettledStep>,
    ) -> Option<Vec<SettledStep>> {
        if value.is_some_and(|value| !self.may_replace_parameter(name, value)) {
            return None;
        }
        self.parameters.delete(name);
        let value = value?;
        for expression in self.expressions_mut() {
            expression.text = crate::expression::replace_name(&expression.text, name, value);
        }
        let settled: Vec<SettledStep> = self.steps.iter_mut().filter_map(settle).collect();
        (!settled.is_empty()).then_some(settled)
    }
}

impl DataSection for PersistentData {
    type Args = ModelingTransaction;

    #[allow(clippy::too_many_lines)]
    fn apply(&mut self, args: Self::Args) {
        match args {
            ModelingTransaction::Create(c) => {
                if self.steps.iter().any(|s| s.id == c.id) {
                    return;
                }
                let mut operation = c.operation;
                match &mut operation {
                    ModelingOperation::Flange(flange) => flange.number_edges(),
                    ModelingOperation::ConvertToSheet(convert) => convert.number_edges(),
                    _ => {}
                }
                let step = Step {
                    id: c.id,
                    name: c.name,
                    operation,
                    part_number: c.part_number,
                    expressions: vec![],
                    suppressed: false,
                    merged: false,
                    piece_marks: vec![],
                    joins_touching: c.joins_touching,
                };
                self.place(step, c.before, c.folder);
            }
            ModelingTransaction::Delete(Delete { id, .. }) => {
                self.steps.retain(|s| s.id != id);
                self.leave_folder(id);
            }
            ModelingTransaction::Rename(Rename { id, new_name }) => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == id) {
                    s.name = new_name;
                }
            }
            ModelingTransaction::Suppress {
                step_id,
                suppressed,
            } => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == step_id) {
                    s.suppressed = suppressed;
                }
            }
            ModelingTransaction::RenameBody(RenameBody { id, new_name }) => {
                self.body_names.retain(|(named, _)| *named != id);
                self.body_names.push((id, new_name));
            }
            ModelingTransaction::SetBodyMaterial(SetBodyMaterial { id, material }) => {
                match self.body_materials.iter_mut().find(|(set, _)| *set == id) {
                    Some((_, held)) => *held = material,
                    None => self.body_materials.push((id, material)),
                }
            }
            ModelingTransaction::ClearBody(ClearBody { id, entry }) => match entry {
                BodyEntry::Name => self.body_names.retain(|(named, _)| *named != id),
                BodyEntry::Material => self.body_materials.retain(|(set, _)| *set != id),
            },
            ModelingTransaction::Reorder(Reorder { id, before, folder }) => {
                let Some(from) = self.steps.iter().position(|s| s.id == id) else {
                    return;
                };
                let step = self.steps.remove(from);
                self.leave_folder(id);
                self.place(step, before, folder);
            }
            ModelingTransaction::Group { id, name, steps } => self.group(id, name, &steps),
            ModelingTransaction::RenameFolder { id, new_name } => {
                if let Some(folder) = self.folders.iter_mut().find(|f| f.id == id) {
                    folder.name = new_name;
                }
            }
            ModelingTransaction::Ungroup { id, .. } => self.folders.retain(|f| f.id != id),
            ModelingTransaction::MoveFolder { id, before, steps } => {
                self.move_folder(id, before, &steps);
            }
            ModelingTransaction::SetParameter(parameter) => self.parameters.set(parameter),
            ModelingTransaction::RenameParameter { from, to } => {
                if !self.may_replace_parameter(&from, &to) || !self.parameters.rename(&from, &to) {
                    return;
                }
                for step in &mut self.steps {
                    for (_, expression) in &mut step.expressions {
                        expression.text =
                            crate::expression::replace_name(&expression.text, &from, &to);
                    }
                }
            }
            ModelingTransaction::DeleteParameter {
                name,
                value,
                settled,
            } => {
                self.delete_parameter(&name, value.as_deref(), |step| {
                    let stored = settled
                        .as_ref()
                        .map(|s| s.iter().find(|s| s.step == step.id));
                    if stored.flatten().is_some_and(|s| s.unsolved) {
                        return None;
                    }
                    let stored =
                        stored.map(|s| s.map_or_else(Settled::default, SettledStep::settled));
                    step.settle_plain_expressions_to(stored.as_ref());
                    None
                });
            }
            ModelingTransaction::SetUnits(units) => self.units = units,
            ModelingTransaction::SetFlatPattern { body, pattern } => {
                self.flat_patterns.retain(|(stored, _)| *stored != body);
                self.flat_patterns
                    .extend(pattern.map(|pattern| (body, *pattern)));
            }
            edit => {
                if let Some(step) = self.steps.iter_mut().find(|s| Some(s.id) == edit.step_id()) {
                    step.apply_edit(edit);
                }
            }
        }
    }

    fn check(args: &Self::Args) -> Result<(), CheckError> {
        match args {
            ModelingTransaction::SetParameter(parameter) => check_name(&parameter.name),
            ModelingTransaction::RenameParameter { to, .. } => check_name(to),
            ModelingTransaction::DeleteParameter { value, .. } => {
                value.as_deref().map_or(Ok(()), check_name)
            }
            _ => Ok(()),
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        args.undo_name()
    }

    fn part_eq(&self, other: &Self, part: &str) -> bool {
        if part == NAMES {
            let names = |data: &'_ Self| -> Vec<_> {
                let steps = data.steps.iter();
                steps.map(|step| (step.id, step.name.clone())).collect()
            };
            return self.body_names == other.body_names && names(self) == names(other);
        }
        if part != WALKED {
            return self == other;
        }
        let Self {
            steps,
            body_names: _,
            body_materials: _,
            flat_patterns: _,
            parameters,
            units,
            folders: _,
        } = self;
        let same = |(a, b): (&Step, &Step)| a.applies_like(b) && a.expressions == b.expressions;
        steps.len() == other.steps.len()
            && steps.iter().zip(&other.steps).all(same)
            && *parameters == other.parameters
            && *units == other.units
    }
}

/// The weight a loft loses by `change`, which frees one of its ends.
const fn freed_weight(change: &ModelingChange) -> Option<Number> {
    match change {
        ModelingChange::Loft(LoftChange::SetStart(LoftEnd::Free)) => Some(Number::StartWeight),
        ModelingChange::Loft(LoftChange::SetEnd(LoftEnd::Free)) => Some(Number::EndWeight),
        _ => None,
    }
}
