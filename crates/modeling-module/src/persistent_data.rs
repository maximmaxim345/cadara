use crate::body::BodyId;
use crate::expression::{Expression, Units};
use crate::number::{Input, Number};
use crate::operation::{
    chamfer::ChamferTarget, coil::CoilChange, fillet::FilletTarget, hole::HoleChange,
    sketch::SketchChange, ModelingChange, ModelingOperation, Operation,
};
use crate::parameters::Parameters;
use crate::topo::name::TopoName;
use module::DataSection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod expressions;
mod settled;
mod transaction;

pub use crate::built_model::{
    BuiltModel, Derive, Derived, HandleAnchor, ModelProjection, PlacedImage, ToolPreview,
};
pub use crate::step_error::{StepError, StepNote, StepWarning};
pub use crate::walk::{WalkCache, Walking};
pub use settled::{Settled, SettledPoint, SettledRadius, SettledStep};
pub use transaction::{Create, Delete, ModelingTransaction, Rename, RenameBody, Reorder};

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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentData {
    pub(crate) steps: Vec<Step>,
    /// Names given to bodies, which otherwise show a default name.
    body_names: Vec<(BodyId, String)>,
    parameters: Parameters,
    units: Units,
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
            ModelingOperation::Fillet(f) => match &f.target {
                FilletTarget::Edges(edges) => edges,
                FilletTarget::WholeBody | FilletTarget::Face(_) => return None,
            },
            ModelingOperation::Chamfer(c) => {
                let ChamferTarget::Edges(edges) = &c.target;
                edges
            }
            _ => return None,
        };
        Some(&edges.get(error.named_edge()?)?.name)
    }

    /// Applies an edit or expression transaction, ignoring every other transaction. What the
    /// sketch solve of an expression settled on, when it solved or took the stored one.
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
                let resized = matches!(
                    change,
                    crate::operation::ModelingChange::Coil(
                        CoilChange::SetSize(_) | CoilChange::SetSection(_)
                    )
                );
                let edges = self.hole_edges();
                self.operation.apply_change(change);
                self.follow_hole_edges(&edges);
                // Switching what sizes a coil or its section drops the expressions of the numbers that stop being typed.
                if resized {
                    let operation = &self.operation;
                    self.expressions.retain(|(input, _)| input.is_in(operation));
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
            }
            ModelingTransaction::ReplaceReferences { replacements, .. } => {
                for (from, to) in &replacements {
                    self.operation.replace_reference(from, to);
                }
            }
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

    /// The name of the body `id` of `model`, also when it was named under an id a reorder changed.
    #[must_use]
    pub fn body_name_in(&self, model: &BuiltModel, id: &BodyId) -> Option<&str> {
        self.named_as(model, id).map(|(_, name)| name)
    }

    /// The id the body `id` of `model` is named under, with that name.
    #[must_use]
    pub fn named_as(&self, model: &BuiltModel, id: &BodyId) -> Option<(&BodyId, &str)> {
        self.body_names
            .iter()
            .find(|(named, _)| named == id)
            .or_else(|| {
                self.body_names
                    .iter()
                    .find(|(named, _)| model.body(named).is_some_and(|body| body.id == *id))
            })
            .map(|(named, name)| (named, name.as_str()))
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
                let settled = self.delete_parameter(&name, value.as_deref(), None);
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

    /// Removes parameter `name`, putting `value` where it was used, and moves each sketch to
    /// what `stored` lists for it instead of solving it when given. What the solved sketches
    /// settled on, when any solved.
    fn delete_parameter(
        &mut self,
        name: &str,
        value: Option<&str>,
        stored: Option<&[SettledStep]>,
    ) -> Option<Vec<SettledStep>> {
        self.parameters.delete(name);
        let value = value?;
        for expression in self.expressions_mut() {
            expression.text = crate::expression::replace_name(&expression.text, name, value);
        }
        let mut settled = Vec::new();
        for step in &mut self.steps {
            let stored = stored.map(|stored| {
                stored
                    .iter()
                    .find(|s| s.step == step.id)
                    .map_or_else(Settled::default, SettledStep::settled)
            });
            if let Some(moved) = step.settle_plain_expressions_to(stored.as_ref()) {
                settled.push(SettledStep::new(step.id, moved));
            }
        }
        (!settled.is_empty()).then_some(settled)
    }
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
                        suppressed: false,
                    },
                );
            }
            ModelingTransaction::Delete(Delete { id, .. }) => {
                self.steps.retain(|s| s.id != id);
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
            ModelingTransaction::SetParameter(parameter) => self.parameters.set(parameter),
            ModelingTransaction::RenameParameter { from, to } => {
                if !self.parameters.rename(&from, &to) {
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
                self.delete_parameter(&name, value.as_deref(), settled.as_deref());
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
        args.undo_name()
    }
}
