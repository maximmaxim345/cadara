//! The numbers of an assembly, typed as plain values or as expressions reading its parameters.

use crate::assembly::{Instance, InstanceChange};
use crate::joint::{Joint, JointAxis, JointChange};
use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::number::Unit;
use modeling_module::placement::{differs, MovedNumbers, Placement};
use modeling_module::step_error::InputError;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Number {
    /// Shift of the placement along a world axis.
    Position(usize),
    /// Turn of the placement about a world axis.
    Rotation(usize),
    /// Shift along the joint axis.
    Offset,
    /// Turn about the joint axis.
    Angle,
}

impl Number {
    pub const PLACEMENT: [Self; 6] = [
        Self::Position(0),
        Self::Position(1),
        Self::Position(2),
        Self::Rotation(0),
        Self::Rotation(1),
        Self::Rotation(2),
    ];

    pub const JOINT: [Self; 2] = [Self::Offset, Self::Angle];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Position(0) => "X",
            Self::Position(1) => "Y",
            Self::Position(_) => "Z",
            Self::Rotation(0) => "Rotate X",
            Self::Rotation(1) => "Rotate Y",
            Self::Rotation(_) => "Rotate Z",
            Self::Offset => "Offset",
            Self::Angle => "Angle",
        }
    }

    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Position(_) | Self::Offset => Unit::Millimeter,
            Self::Rotation(_) | Self::Angle => Unit::Degree,
        }
    }
}

#[must_use]
pub const fn axis_index(axis: JointAxis) -> usize {
    match axis {
        JointAxis::X => 0,
        JointAxis::Y => 1,
        JointAxis::Z => 2,
    }
}

/// The numbers of an instance or joint typed as expressions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Expressions(Vec<(Number, Expression)>);

impl Expressions {
    #[must_use]
    pub fn get(&self, number: Number) -> Option<&Expression> {
        self.0.iter().find(|(n, _)| *n == number).map(|(_, e)| e)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &(Number, Expression)> {
        self.0.iter()
    }

    /// Puts `to` in place of parameter `from` in every expression.
    pub fn replace_name(&mut self, from: &str, to: &str) {
        for (_, expression) in &mut self.0 {
            expression.text = expression::replace_name(&expression.text, from, to);
        }
    }

    /// Whether an expression reads one of `names`.
    #[must_use]
    pub fn reads_any(&self, names: &[String]) -> bool {
        self.0
            .iter()
            .any(|(_, e)| expression::names(&e.text).iter().any(|n| names.contains(n)))
    }
}

/// An instance or joint whose numbers can be typed as expressions.
pub trait Numbered: Clone {
    fn value(&self, number: Number) -> Option<f64>;

    fn set_value(&mut self, number: Number, value: f64);

    fn expressions(&self) -> &Expressions;

    fn expressions_mut(&mut self) -> &mut Expressions;

    /// Types `number` as `expression`, storing the value of a plain one, `None` keeping the value.
    fn set_expression(&mut self, number: Number, expression: Option<Expression>) {
        self.expressions_mut().0.retain(|(n, _)| *n != number);
        let Some(expression) = expression else {
            return;
        };
        match expression.evaluate(number.unit(), &[]) {
            Ok(value) if expression.is_plain() => self.set_value(number, value),
            _ => self.expressions_mut().0.push((number, expression)),
        }
    }

    /// Stores the values of the expressions that read no parameter in place of them.
    fn settle(&mut self) {
        let plain: Vec<(Number, Expression)> = self
            .expressions()
            .iter()
            .filter(|(_, e)| e.is_plain())
            .cloned()
            .collect();
        for (number, expression) in plain {
            self.set_expression(number, Some(expression));
        }
    }

    /// Stores the values its expressions have in `parameters`, keeping the value of each that does not evaluate.
    fn sync(&mut self, parameters: &[Parameter]) {
        let (resolved, _) = self.resolved(parameters);
        if let Cow::Owned(resolved) = resolved {
            *self = resolved;
        }
    }

    /// The item with the values of its expressions in `parameters`, and the first that does not evaluate.
    fn resolved(&self, parameters: &[Parameter]) -> (Cow<'_, Self>, Option<InputError>) {
        if self.expressions().0.is_empty() {
            return (Cow::Borrowed(self), None);
        }
        let mut resolved = self.clone();
        let mut error = None;
        for (number, expression) in &self.expressions().0 {
            match expression.evaluate(number.unit(), parameters) {
                Ok(value) => resolved.set_value(*number, value),
                Err(e) => {
                    if error.is_none() {
                        error = Some(InputError::Expression {
                            label: number.label(),
                            error: e,
                        });
                    }
                }
            }
        }
        (Cow::Owned(resolved), error)
    }
}

impl Numbered for Instance {
    fn value(&self, number: Number) -> Option<f64> {
        match number {
            Number::Position(i) => Some(self.placement.translation[i]),
            Number::Rotation(i) => Some(self.placement.rotation_deg[i]),
            Number::Offset | Number::Angle => None,
        }
    }

    fn set_value(&mut self, number: Number, value: f64) {
        match number {
            Number::Position(i) => self.placement.translation[i] = value,
            Number::Rotation(i) => self.placement.rotation_deg[i] = value,
            Number::Offset | Number::Angle => {}
        }
    }

    fn expressions(&self) -> &Expressions {
        &self.expressions
    }

    fn expressions_mut(&mut self) -> &mut Expressions {
        &mut self.expressions
    }
}

impl Numbered for Joint {
    fn value(&self, number: Number) -> Option<f64> {
        match number {
            Number::Offset => Some(self.offset[axis_index(self.axis)]),
            Number::Angle => Some(self.angle_deg),
            Number::Position(_) | Number::Rotation(_) => None,
        }
    }

    fn set_value(&mut self, number: Number, value: f64) {
        match number {
            Number::Offset => self.offset[axis_index(self.axis)] = value,
            Number::Angle => self.angle_deg = value,
            Number::Position(_) | Number::Rotation(_) => {}
        }
        self.hold_limits();
    }

    fn expressions(&self) -> &Expressions {
        &self.expressions
    }

    fn expressions_mut(&mut self) -> &mut Expressions {
        &mut self.expressions
    }
}

impl Instance {
    /// The changes moving the instance to `placement`, each number with an expression it moves storing its new value in place of the expression.
    #[must_use]
    pub fn moved_to(&self, placement: Placement) -> Vec<InstanceChange> {
        let moved = MovedNumbers::between(&self.placement, &placement);
        self.unbound_at(placement)
            .chain((!moved.is_empty()).then_some(InstanceChange::MoveNumbers(moved)))
            .collect()
    }

    /// Like [`Self::moved_to`], storing the whole placement, for a part fixed where it shows.
    #[must_use]
    pub fn placed_at(&self, placement: Placement) -> Vec<InstanceChange> {
        self.unbound_at(placement)
            .chain([InstanceChange::SetPlacement(placement)])
            .collect()
    }

    /// The changes dropping the expression of each number that differs in `placement`.
    fn unbound_at(&self, placement: Placement) -> impl Iterator<Item = InstanceChange> + '_ {
        let mut moved = self.clone();
        moved.placement = placement;
        Number::PLACEMENT.into_iter().filter_map(move |n| {
            self.expressions.get(n)?;
            differs(self.value(n)?, moved.value(n)?)
                .then_some(InstanceChange::SetExpression(n, None))
        })
    }
}

impl Joint {
    /// `changes`, after the changes storing the new value in place of the expression of each number they move.
    #[must_use]
    pub fn unbinding(&self, changes: Vec<JointChange>) -> Vec<JointChange> {
        let mut moved = self.clone();
        for change in &changes {
            moved.apply_change(change.clone());
        }
        Number::JOINT
            .into_iter()
            .filter(|n| self.expressions.get(*n).is_some() && self.value(*n) != moved.value(*n))
            .map(|n| JointChange::SetExpression(n, None))
            .chain(changes)
            .collect()
    }
}
