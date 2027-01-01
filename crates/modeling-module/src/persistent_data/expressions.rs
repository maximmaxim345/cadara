use super::{ModelingTransaction, PersistentData, Settled, SettledStep, Step};
use crate::expression::{
    names, parameter_value, Expression, ExpressionError, Parameter, ParameterOverrides, Quantity,
    Values,
};
use crate::number::words;
use crate::number::{Input, Number};
use crate::operation::sketch::{Sketch, SketchChange};
use crate::operation::sketch_commit::followed_changes;
use crate::operation::sketch_pattern::PatternValue;
use crate::operation::sketch_solve::{converged_moves, solve_sketch, typed_moves};
use crate::operation::sketch_text::{TextChange, TEXT_HEIGHT_HINT};
use crate::operation::{ModelingOperation, Operation};
use crate::step_error::InputError;
use sketch_solver::SolveStatus;
use std::borrow::Cow;
use std::collections::HashSet;
use uuid::Uuid;

impl PersistentData {
    /// The step with the values of its expressions, reading `outer` where no own parameter has the name, or why one does not evaluate.
    ///
    /// # Errors
    ///
    /// Names the first input whose expression does not evaluate or is out of range.
    pub fn resolve(&self, step: &Step, outer: &[Parameter]) -> Result<Step, InputError> {
        let (resolved, error) = self.resolved(step, outer);
        error.map_or_else(|| Ok(resolved.into_owned()), Err)
    }

    /// The step with the values of the expressions that evaluate, reading `outer` where no own
    /// parameter has the name, and the first that does not.
    #[must_use]
    pub fn resolved<'a>(
        &self,
        step: &'a Step,
        outer: &[Parameter],
    ) -> (Cow<'a, Step>, Option<InputError>) {
        step.resolved(&Values::new(&self.parameters.scoped(outer)))
    }

    /// The names the parameters and `steps` read that no own parameter holds.
    #[must_use]
    pub fn outer_names(&self, steps: &[Step]) -> Vec<String> {
        let texts = self
            .parameters
            .iter()
            .map(|p| p.expression.text.as_str())
            .chain(
                steps
                    .iter()
                    .flat_map(|s| s.live_expressions().map(|(_, e)| e.text.as_str())),
            );
        let mut names: Vec<String> = vec![];
        for name in texts.flat_map(crate::expression::names) {
            if !names.contains(&name) && self.parameters.iter().all(|p| p.name != name) {
                names.push(name);
            }
        }
        names
    }

    /// The overrides of `overrides` that change a parameter of this document.
    #[must_use]
    pub fn effective_overrides(&self, overrides: &ParameterOverrides) -> ParameterOverrides {
        overrides
            .iter()
            .filter(|(id, expression)| {
                self.parameters
                    .iter()
                    .any(|p| p.id == **id && p.expression != **expression)
            })
            .map(|(id, expression)| (*id, expression.clone()))
            .collect()
    }

    /// This document with the parameters of `overrides` reading their override.
    #[must_use]
    pub fn overridden(&self, overrides: &ParameterOverrides) -> Self {
        let mut overridden = self.clone();
        overridden.parameters.apply_overrides(overrides);
        overridden
    }

    /// Checks that `expression` can take the place of parameter `id`, with
    /// `overrides` in place of the others and `outer` read beside them.
    ///
    /// # Errors
    ///
    /// When it does not evaluate, or is another kind of value than the parameter's own.
    pub fn check_override(
        &self,
        id: Uuid,
        expression: &Expression,
        overrides: &ParameterOverrides,
        outer: &[Parameter],
    ) -> Result<(), ExpressionError> {
        let Some(parameter) = self.parameters.iter().find(|p| p.id == id) else {
            return Ok(());
        };
        let mut overridden = self.parameters.clone();
        overridden.apply_overrides(overrides);
        overridden.apply_overrides(&ParameterOverrides::from([(id, expression.clone())]));
        let value = parameter_value(&parameter.name, &overridden.scoped(outer))?;
        let own = parameter_value(&parameter.name, &self.parameters.scoped(outer));
        match own.map(Quantity::kind) {
            Ok(Some(kind)) if value.kind().is_some_and(|k| k != kind) => {
                Err(ExpressionError::WrongKind(kind))
            }
            _ => Ok(()),
        }
    }

    /// Whether `to` can take the place of parameter `from`, `false` when the expressions of the
    /// document would grow past what [`crate::expression::may_replace`] allows, which leaves it as it is.
    #[must_use]
    pub fn may_replace_parameter(&self, from: &str, to: &str) -> bool {
        let parameters = self.parameters.iter().map(|p| &p.expression);
        let steps = self
            .steps
            .iter()
            .flat_map(|s| s.expressions.iter().map(|(_, e)| e));
        let texts = parameters.chain(steps).map(|e| e.text.as_str());
        crate::expression::may_replace(texts, from, to)
    }

    /// The changes that put `to`, a name or the text of a value, in place of the parameter `name`
    /// of the assembly around this inline part, in each expression reading it. Empty
    /// when a parameter of its own has the name or the texts would get too long.
    ///
    /// They write the texts, as [`ModelingTransaction::RenameParameter`] and
    /// [`ModelingTransaction::DeleteParameter`] reach only the document's own parameters
    /// (`docs/specs/history-semantics.md` section 16). A number that reads no name any more is
    /// stored as its value like there, a sketch with all of its numbers at once. A formula kept
    /// of a deleted dimension stays as it is where writing it would hide that the sketch has no
    /// solution.
    #[must_use]
    pub fn outer_replaced(&self, name: &str, to: &str) -> Vec<ModelingTransaction> {
        let own = self.parameters.iter().any(|p| p.name == name);
        if own || !self.may_replace_parameter(name, to) {
            return Vec::new();
        }
        let parameters = self.parameters.iter().filter_map(|parameter| {
            let expression = parameter.expression.replaced(name, to)?;
            Some(ModelingTransaction::SetParameter(Parameter {
                expression,
                ..parameter.clone()
            }))
        });
        let mut changes: Vec<_> = parameters.collect();
        let is_value = names(to).is_empty();
        let settled = if is_value {
            self.settled_without(name, to)
        } else {
            Vec::new()
        };
        let mut numbers = Vec::new();
        for step in &self.steps {
            let moved = settled.iter().find(|settled| settled.step == step.id);
            let first = numbers.len();
            for (input, expression) in &step.expressions {
                let change = expression.replaced(name, to).map(|expression| {
                    ModelingTransaction::SetExpression {
                        step_id: step.id,
                        input: *input,
                        expression: Some(expression),
                        settled: moved.map(|_| Settled::default()),
                    }
                });
                numbers.extend(change.filter(|change| is_value || !step.hides_its_error(change)));
            }
            // The last number the sketch stores moves it there. One of a deleted dimension stores
            // nothing, and neither does one that still reads a name.
            let last = numbers[first..]
                .iter_mut()
                .rev()
                .find_map(|change| match change {
                    ModelingTransaction::SetExpression {
                        input,
                        expression: Some(expression),
                        settled,
                        ..
                    } if expression.is_plain() && input.is_in(&step.operation) => Some(settled),
                    _ => None,
                });
            if let (Some(moved), Some(settled)) = (moved, last) {
                *settled = Some(moved.settled());
            }
        }
        changes.extend(if is_value {
            self.settled(numbers)
        } else {
            numbers
        });
        changes
    }

    /// What each sketch settles on with all of its numbers in place, those reading `name` with
    /// `value` for it.
    fn settled_without(&self, name: &str, value: &str) -> Vec<SettledStep> {
        self.clone()
            .delete_parameter(name, Some(value), Step::settle_plain_expressions)
            .unwrap_or_default()
    }

    /// Whether a sketch reading the parameter `name` of the assembly around this inline part has
    /// no solution at `value`. [`Self::outer_replaced`] can't write that and would leave numbers
    /// the sketch does not have, without its error.
    #[must_use]
    pub fn unsolved_without_outer(&self, name: &str, value: &str) -> bool {
        self.parameters.iter().all(|p| p.name != name)
            && self.settled_without(name, value).iter().any(|settled| {
                let step = self.steps.iter().find(|step| step.id == settled.step);
                settled.unsolved
                    && step.is_some_and(|step| {
                        let mut formulas = step.expressions.iter();
                        formulas.any(|(_, formula)| formula.replaced(name, value).is_some())
                    })
            })
    }

    /// Every expression of the document: parameters first, then step inputs.
    pub(super) fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        self.parameters.expressions_mut().chain(
            self.steps
                .iter_mut()
                .flat_map(|s| s.expressions.iter_mut().map(|(_, e)| e)),
        )
    }

    /// Steps using parameter `name` directly or through other parameters, with `draft` in place of its step.
    #[must_use]
    pub fn parameter_uses(&self, name: &str, draft: Option<&Step>) -> Vec<Uuid> {
        let using = self.parameters.readers(name);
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
    parameters: &Values<'_>,
) -> Result<(), InputError> {
    let label = input.label_in(operation);
    let value = expression
        .evaluate_with(input.unit(operation), parameters)
        .map_err(|error| InputError::Expression { label, error })?;
    match (input, operation) {
        (Input::Number(number), operation) => {
            let loose = *number == Number::Play
                && matches!(operation, ModelingOperation::Thread(_))
                && number.refusal(operation, value).is_some();
            if loose || !number.accepts(value) {
                return Err(InputError::OutOfRange {
                    label,
                    hint: number.hint_in(operation),
                });
            }
            number.set(operation, value);
        }
        (Input::Dimension(id), ModelingOperation::Sketch(sketch)) => {
            if value <= 0.0 {
                return Err(InputError::OutOfRange {
                    label,
                    hint: words::fields_hint_dimension(),
                });
            }
            sketch.set_dimension(*id, value);
        }
        (
            Input::SketchPattern {
                pattern,
                value: field,
            },
            ModelingOperation::Sketch(sketch),
        ) => {
            let fits = sketch.pattern(*pattern).is_some_and(|p| {
                let mut kind = p.kind.clone();
                field.set(&mut kind, value);
                kind.fits()
            });
            if !field.accepts(value) || !fits {
                return Err(InputError::OutOfRange {
                    label,
                    hint: field.hint(),
                });
            }
            sketch.set_pattern_value(*pattern, *field, value);
        }
        (Input::TextHeight(text), ModelingOperation::Sketch(sketch)) => {
            if value <= 0.0 {
                return Err(InputError::OutOfRange {
                    label,
                    hint: TEXT_HEIGHT_HINT,
                });
            }
            sketch.apply_change(SketchChange::SetText {
                entity: *text,
                change: TextChange::Height(value),
            });
        }
        (Input::SketchOffset, ModelingOperation::Sketch(sketch)) => {
            sketch.plane = sketch.plane.with_offset(value);
        }
        _ => {}
    }
    Ok(())
}

impl Step {
    /// When a count doesn't fit beside the old count of the other direction,
    /// try their two expressions together. Returns the other input already applied.
    fn resolve_counts(
        &self,
        input: Input,
        operation: &mut ModelingOperation,
        parameters: &Values<'_>,
    ) -> Option<Input> {
        let Input::SketchPattern { pattern, value } = input else {
            return None;
        };
        let other = match value {
            PatternValue::Count => PatternValue::SecondCount,
            PatternValue::SecondCount => PatternValue::Count,
            _ => return None,
        };
        let ModelingOperation::Sketch(sketch) = operation else {
            return None;
        };
        let mut both = sketch.pattern(pattern)?.clone();
        for field in [value, other] {
            let key = Input::SketchPattern {
                pattern,
                value: field,
            };
            let (_, expression) = self.live_expressions().find(|(i, _)| **i == key)?;
            let count = expression
                .evaluate_with(field.number().unit(), parameters)
                .ok()?;
            if !field.accepts(count) {
                return None;
            }
            field.set(&mut both.kind, count);
        }
        if !both.kind.fits() {
            return None;
        }
        sketch.apply_change(SketchChange::SetPattern {
            id: pattern,
            pattern: both,
        });
        Some(Input::SketchPattern {
            pattern,
            value: other,
        })
    }

    /// Whether `to` can take the place of parameter `from` in the expressions of the step, see
    /// [`crate::expression::may_replace`].
    #[must_use]
    pub fn may_replace_parameter(&self, from: &str, to: &str) -> bool {
        let texts = self.expressions.iter().map(|(_, e)| e.text.as_str());
        crate::expression::may_replace(texts, from, to)
    }

    /// The step with the values of the expressions that evaluate, and the first that does not.
    pub(crate) fn resolved(&self, parameters: &Values<'_>) -> (Cow<'_, Self>, Option<InputError>) {
        let mut resolved = Cow::Borrowed(self);
        let mut error = None;
        let mut paired = HashSet::new();
        for (input, expression) in self.live_expressions() {
            if paired.remove(input) {
                continue;
            }
            let operation = &mut resolved.to_mut().operation;
            if let Err(e) = resolve_input(input, expression, operation, parameters) {
                // Preserve the order of successful builds, including placement of copies of copies.
                if let Some(other) = self.resolve_counts(*input, operation, parameters) {
                    paired.insert(other);
                    continue;
                }
                error.get_or_insert(e);
            }
        }
        if let ModelingOperation::Revolve(revolve) = &resolved.operation {
            if let Some(hint) = revolve.refusal() {
                let label = self
                    .live_expressions()
                    .filter_map(|(input, _)| match input {
                        Input::Number(number @ (Number::Angle | Number::SecondAngle)) => {
                            Some(number.label())
                        }
                        _ => None,
                    })
                    .last()
                    .unwrap_or_else(|| Number::SecondAngle.label());
                error.get_or_insert(InputError::OutOfRange { label, hint });
            }
        }
        (resolved, error)
    }

    /// Expressions of the inputs the operation has now.
    pub fn live_expressions(&self) -> impl Iterator<Item = (&Input, &Expression)> {
        self.expressions
            .iter()
            .filter(|(input, _)| input.is_in(&self.operation))
            .map(|(input, expression)| (input, expression))
    }

    /// The expression of `input` when it reads a parameter, which one kept after a delete does not.
    #[must_use]
    pub fn formula(&self, input: &Input) -> Option<&Expression> {
        self.expressions
            .iter()
            .find(|(i, expression)| i == input && !expression.is_plain())
            .map(|(_, expression)| expression)
    }

    /// The expressions of this sketch's circle diameters that `changes` turn into arc radii, halved to keep the size.
    #[must_use]
    pub fn halved_by(&self, changes: &[SketchChange]) -> Vec<(Input, Expression)> {
        let ModelingOperation::Sketch(before) = &self.operation else {
            return vec![];
        };
        if !self
            .live_expressions()
            .any(|(input, _)| matches!(input, Input::Dimension(_)))
        {
            return vec![];
        }
        let mut after = before.clone();
        for change in changes {
            after.apply_change(change.clone());
        }
        let kept = |id: Uuid| after.constraints.iter().any(|(i, _)| *i == id);
        self.live_expressions()
            .filter(|(input, _)| {
                matches!(input, Input::Dimension(id)
                    if before.shows_diameter(*id) && kept(*id) && !after.shows_diameter(*id))
            })
            .map(|(input, expression)| (*input, expression.halved()))
            .collect()
    }

    /// Whether the walk solves this sketch again for projected edges, dimension expressions or
    /// edits made apart.
    #[must_use]
    pub fn solves_in_walk(&self) -> bool {
        let ModelingOperation::Sketch(sketch) = &self.operation else {
            return false;
        };
        self.merged || sketch.has_projections() || self.solves_expressions()
    }

    /// The sketch whose stored points are what the walk shows once its constraints hold: one
    /// without projected edges and expressions.
    pub(crate) fn own_sketch(&self) -> Option<&Sketch> {
        let ModelingOperation::Sketch(sketch) = &self.operation else {
            return None;
        };
        (!sketch.has_projections() && !self.solves_expressions()).then_some(sketch)
    }

    /// Whether this is a sketch with a dimension or pattern typed as an expression.
    pub(crate) fn solves_expressions(&self) -> bool {
        self.solved_expressions().next().is_some()
    }

    /// The expressions the walk solves this sketch for.
    fn solved_expressions(&self) -> impl Iterator<Item = &Expression> {
        self.live_expressions()
            .filter(|(input, _)| matches!(input, Input::Dimension(_) | Input::SketchPattern { .. }))
            .map(|(_, expression)| expression)
    }

    /// Whether the walk solves this sketch for an expression that reads one of `parameters`.
    pub(crate) fn solves_for(&self, parameters: &[String]) -> bool {
        self.solved_expressions().any(|expression| {
            let read = crate::expression::names(&expression.text);
            read.iter().any(|name| parameters.contains(name))
        })
    }

    /// Stores the value of each live expression without parameter names in place of it, except
    /// in a sketch those values don't solve. What a sketch settled on.
    pub(crate) fn settle_plain_expressions(&mut self) -> Option<SettledStep> {
        let mut settled = self.clone();
        let moved = settled.settle_plain_expressions_to(None);
        let fails = |moved: &Settled| {
            let radii = moved.radii.iter().map(|radius| (radius.0, radius.1));
            settled.contradicts_itself()
                || matches!(&self.operation, ModelingOperation::Sketch(sketch) if sketch.loses_circle(radii))
        };
        if !settled.solves_in_walk() && moved.as_ref().is_some_and(fails) {
            return Some(SettledStep::unsolved(self.id));
        }
        *self = settled;
        moved.map(|moved| SettledStep::new(self.id, moved))
    }

    /// Whether applying `change` stores numbers this sketch has no solution for, as every new
    /// expression stores the plain ones. The sketch would then keep its lines and say nothing.
    fn hides_its_error(&self, change: &ModelingTransaction) -> bool {
        if !self.solves_in_walk() {
            return false;
        }
        let mut changed = self.clone();
        changed.apply_edit(change.clone());
        !changed.solves_in_walk() && changed.contradicts_itself()
    }

    /// Whether this is a sketch whose stored values don't solve.
    fn contradicts_itself(&self) -> bool {
        let ModelingOperation::Sketch(sketch) = &self.operation else {
            return false;
        };
        solve_sketch(sketch, None).status != SolveStatus::Converged
    }

    /// Stores the value of each live expression without parameter names in place of it, moving a
    /// sketch to `stored` instead of solving it when given. A merged sketch solves from where the
    /// walk shows it. What the sketch settled on, unless it neither solved nor took `stored`.
    pub(crate) fn settle_plain_expressions_to(
        &mut self,
        stored: Option<&Settled>,
    ) -> Option<Settled> {
        let before = self.expressions.len();
        let operation = &mut self.operation;
        let shown = match operation {
            ModelingOperation::Sketch(sketch) if self.merged && stored.is_none() => {
                typed_moves(sketch)
            }
            _ => Vec::new(),
        };
        self.expressions.retain(|(input, expression)| {
            !(expression.is_plain()
                && input.is_in(operation)
                && resolve_input(input, expression, operation, &Values::new(&[])).is_ok())
        });
        if self.expressions.len() == before {
            return None;
        }
        let ModelingOperation::Sketch(sketch) = &mut self.operation else {
            return None;
        };
        if sketch.has_projections() {
            return None;
        }
        let settled = stored.cloned().unwrap_or_else(|| {
            if shown.is_empty() {
                return Settled::of(&converged_moves(sketch));
            }
            let mut solved = sketch.clone();
            for change in shown {
                solved.apply_change(change);
            }
            for change in converged_moves(&solved) {
                solved.apply_change(change);
            }
            Settled::of(&followed_changes(sketch, &solved))
        });
        for change in settled.moves() {
            sketch.apply_change(change);
        }
        Some(settled)
    }
}
