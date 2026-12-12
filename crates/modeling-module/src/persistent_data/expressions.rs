use super::{PersistentData, Step};
use crate::expression::{Expression, Parameter};
use crate::number::{Input, Number, Unit};
use crate::operation::{ModelingOperation, Operation};
use crate::step_error::InputError;
use std::borrow::Cow;
use uuid::Uuid;

impl PersistentData {
    /// The step with the values of its expressions, or why one does not evaluate.
    ///
    /// # Errors
    ///
    /// Names the first input whose expression does not evaluate or is out of range.
    pub fn resolve(&self, step: &Step) -> Result<Step, InputError> {
        let (resolved, error) = self.resolved(step);
        error.map_or_else(|| Ok(resolved.into_owned()), Err)
    }

    /// The step with the values of the expressions that evaluate, and the first that does not.
    #[must_use]
    pub fn resolved<'a>(&self, step: &'a Step) -> (Cow<'a, Step>, Option<InputError>) {
        if step.expressions.is_empty() {
            return (Cow::Borrowed(step), None);
        }
        let mut resolved = step.clone();
        let mut error = None;
        for (input, expression) in step.live_expressions() {
            if let Err(e) =
                resolve_input(input, expression, &mut resolved.operation, &self.parameters)
            {
                error.get_or_insert(e);
            }
        }
        if let ModelingOperation::Revolve(revolve) = &resolved.operation {
            if let Some(hint) = revolve.refusal() {
                let label = step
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
        (Cow::Owned(resolved), error)
    }

    /// Every expression of the document: parameters first, then step inputs.
    pub(super) fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        self.parameters.iter_mut().map(|p| &mut p.expression).chain(
            self.steps
                .iter_mut()
                .flat_map(|s| s.expressions.iter_mut().map(|(_, e)| e)),
        )
    }

    /// `name` and the parameters reading it directly or through other parameters.
    fn reading(&self, name: &str) -> Vec<String> {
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
                return using;
            }
            using.extend(more);
        }
    }

    /// Steps using parameter `name` directly or through other parameters, with `draft` in place of its step.
    #[must_use]
    pub fn parameter_uses(&self, name: &str, draft: Option<&Step>) -> Vec<Uuid> {
        let using = self.reading(name);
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

    /// The units of the step inputs reading parameter `name` directly or through other
    /// parameters, with `draft` in place of its step.
    #[must_use]
    pub fn parameter_units(&self, name: &str, draft: Option<&Step>) -> Vec<Unit> {
        let using = self.reading(name);
        let new_draft = draft.filter(|d| self.steps.iter().all(|s| s.id != d.id));
        let mut units = vec![];
        for step in self
            .steps
            .iter()
            .map(|s| draft.filter(|d| d.id == s.id).unwrap_or(s))
            .chain(new_draft)
        {
            for (input, expression) in step.live_expressions() {
                let unit = input.unit(&step.operation);
                if !units.contains(&unit)
                    && crate::expression::names(&expression.text)
                        .iter()
                        .any(|n| using.contains(n))
                {
                    units.push(unit);
                }
            }
        }
        units
    }
}

fn resolve_input(
    input: &Input,
    expression: &Expression,
    operation: &mut ModelingOperation,
    parameters: &[Parameter],
) -> Result<(), InputError> {
    let label = input.label();
    let value = expression
        .evaluate(input.unit(operation), parameters)
        .map_err(|error| InputError::Expression { label, error })?;
    match (input, operation) {
        (Input::Number(number), operation) => {
            if !number.accepts(value) {
                return Err(InputError::OutOfRange {
                    label,
                    hint: number.hint(),
                });
            }
            number.set(operation, value);
        }
        (Input::Dimension(id), ModelingOperation::Sketch(sketch)) => {
            if value <= 0.0 {
                return Err(InputError::OutOfRange {
                    label,
                    hint: "Enter a value above 0.",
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
        (Input::SketchOffset, ModelingOperation::Sketch(sketch)) => {
            sketch.plane = sketch.plane.with_offset(value);
        }
        _ => {}
    }
    Ok(())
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
            || self.live_expressions().any(|(input, _)| {
                matches!(input, Input::Dimension(_) | Input::SketchPattern { .. })
            })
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
}
