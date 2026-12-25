//! The numbers of an assembly, typed as plain values or as expressions reading its parameters.

use crate::assembly::{Instance, InstanceChange};
use crate::joint::{Joint, JointAxis, JointChange};
use crate::pattern::{InstancePattern, InstancePatternKind, MAX_COPIES};
use modeling_module::expression::{self, Expression, Values};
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
    /// Turn about the joint axis, or the whole sweep of a circular pattern.
    Angle,
    /// Shift of a Planar joint along one of the two axes across the joint axis, see [`JointAxis::across`].
    Across(usize),
    /// How far a Ball joint tilts its part off the joint axis.
    Tilt,
    /// Which way about the joint axis a Ball joint tilts its part.
    Direction,
    /// Places of a pattern, with the one its parts lie at.
    Count,
    /// Distance from one place of a linear pattern to the next.
    Spacing,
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

    pub const JOINT: [Self; 6] = [
        Self::Offset,
        Self::Angle,
        Self::Across(0),
        Self::Across(1),
        Self::Tilt,
        Self::Direction,
    ];

    /// What the number is called on a joint about `axis`, which names the shifts across it.
    #[must_use]
    pub const fn label(self, axis: JointAxis) -> &'static str {
        match self {
            Self::Position(0) => "X",
            Self::Position(1) => "Y",
            Self::Position(_) => "Z",
            Self::Rotation(0) => "Rotate X",
            Self::Rotation(1) => "Rotate Y",
            Self::Rotation(_) => "Rotate Z",
            Self::Offset => "Offset",
            Self::Angle => "Angle",
            Self::Tilt => "Tilt",
            Self::Direction => "Direction",
            Self::Across(i) => match axis.across()[if i == 0 { 0 } else { 1 }] {
                JointAxis::X => "X offset",
                JointAxis::Y => "Y offset",
                JointAxis::Z => "Z offset",
            },
            Self::Count => "Count",
            Self::Spacing => "Spacing",
        }
    }

    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Position(_) | Self::Offset | Self::Across(_) | Self::Spacing => Unit::Millimeter,
            Self::Rotation(_) | Self::Angle | Self::Tilt | Self::Direction => Unit::Degree,
            Self::Count => Unit::Count,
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

/// The numbers of an instance, joint or pattern typed as expressions.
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

    pub fn remove(&mut self, number: Number) {
        self.0.retain(|(n, _)| *n != number);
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

/// An instance, joint or pattern whose numbers can be typed as expressions.
pub trait Numbered: Clone {
    fn value(&self, number: Number) -> Option<f64>;

    fn set_value(&mut self, number: Number, value: f64);

    /// What `number` is called in the item's dialog.
    fn label(&self, number: Number) -> &'static str {
        number.label(JointAxis::Z)
    }

    fn expressions(&self) -> &Expressions;

    fn expressions_mut(&mut self) -> &mut Expressions;

    /// Why `number` does not take `value`, `None` when it does.
    fn refusal(&self, number: Number, value: f64) -> Option<&'static str> {
        let _ = (number, value);
        None
    }

    /// Types `number` as `expression`, storing the value of a plain one, `None` keeping the value.
    /// A number the item has not takes none, but loses the one it had, as after a change of the kind.
    fn set_expression(&mut self, number: Number, expression: Option<Expression>) {
        self.expressions_mut().remove(number);
        if self.value(number).is_none() {
            return;
        }
        let Some(expression) = expression else {
            return;
        };
        match expression.evaluate(number.unit(), &[]) {
            Ok(value) if expression.is_plain() && self.refusal(number, value).is_none() => {
                self.set_value(number, value);
            }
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
    fn sync(&mut self, parameters: &Values<'_>) {
        let (resolved, _) = self.resolved(parameters);
        if let Cow::Owned(resolved) = resolved {
            *self = resolved;
        }
    }

    /// The item with the values of its expressions in `parameters`, and the first that does not evaluate.
    fn resolved(&self, parameters: &Values<'_>) -> (Cow<'_, Self>, Option<InputError>) {
        if self.expressions().0.is_empty() {
            return (Cow::Borrowed(self), None);
        }
        let mut resolved = self.clone();
        let mut error = None;
        for (number, expression) in &self.expressions().0 {
            let label = self.label(*number);
            let refused = match expression.evaluate_with(number.unit(), parameters) {
                Ok(value) => {
                    let Some(hint) = self.refusal(*number, value) else {
                        resolved.set_value(*number, value);
                        continue;
                    };
                    InputError::OutOfRange { label, hint }
                }
                Err(error) => InputError::Expression { label, error },
            };
            error.get_or_insert(refused);
        }
        (Cow::Owned(resolved), error)
    }
}

impl Numbered for Instance {
    fn value(&self, number: Number) -> Option<f64> {
        match number {
            Number::Position(i) => self.placement.translation.get(i).copied(),
            Number::Rotation(i) => self.placement.rotation_deg.get(i).copied(),
            _ => None,
        }
    }

    fn set_value(&mut self, number: Number, value: f64) {
        let place = match number {
            Number::Position(i) => self.placement.translation.get_mut(i),
            Number::Rotation(i) => self.placement.rotation_deg.get_mut(i),
            _ => None,
        };
        if let Some(place) = place {
            *place = value;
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
            Number::Across(i) => self
                .across()
                .get(i)
                .copied()
                .filter(|_| self.kind.slides_across()),
            Number::Tilt => self.kind.swings().then_some(self.swing.tilt_deg),
            Number::Direction => self.kind.swings().then_some(self.swing.direction_deg),
            Number::Position(_) | Number::Rotation(_) | Number::Count | Number::Spacing => None,
        }
    }

    fn set_value(&mut self, number: Number, value: f64) {
        match number {
            Number::Offset => self.offset[axis_index(self.axis)] = value,
            Number::Angle => self.angle_deg = value,
            Number::Across(i) if self.kind.slides_across() => {
                if let Some(axis) = self.axis.across().get(i) {
                    self.offset[axis_index(*axis)] = value;
                }
            }
            Number::Tilt if self.kind.swings() => self.swing.tilt_deg = value,
            Number::Direction if self.kind.swings() => self.swing.direction_deg = value,
            _ => {}
        }
        self.hold_limits();
    }

    fn label(&self, number: Number) -> &'static str {
        number.label(self.axis)
    }

    fn expressions(&self) -> &Expressions {
        &self.expressions
    }

    fn expressions_mut(&mut self) -> &mut Expressions {
        &mut self.expressions
    }
}

impl Numbered for InstancePattern {
    fn value(&self, number: Number) -> Option<f64> {
        match (number, &self.kind) {
            (Number::Count, kind) => Some(f64::from(kind.count())),
            (Number::Spacing, InstancePatternKind::Linear { spacing, .. }) => Some(*spacing),
            (Number::Angle, InstancePatternKind::Circular { angle_deg, .. }) => Some(*angle_deg),
            _ => None,
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "refused values never get here and the build clamps a count to its range"
    )]
    fn set_value(&mut self, number: Number, value: f64) {
        match (number, &mut self.kind) {
            (
                Number::Count,
                InstancePatternKind::Linear { count, .. }
                | InstancePatternKind::Circular { count, .. },
            ) => *count = value as u32,
            (Number::Spacing, InstancePatternKind::Linear { spacing, .. }) => *spacing = value,
            (Number::Angle, InstancePatternKind::Circular { angle_deg, .. }) => *angle_deg = value,
            _ => {}
        }
    }

    fn expressions(&self) -> &Expressions {
        &self.expressions
    }

    fn expressions_mut(&mut self) -> &mut Expressions {
        &mut self.expressions
    }

    fn refusal(&self, number: Number, value: f64) -> Option<&'static str> {
        number.pattern_refusal(value)
    }
}

impl Number {
    /// Why this number of a pattern does not take `value`, `None` when it does.
    #[must_use]
    pub fn pattern_refusal(self, value: f64) -> Option<&'static str> {
        let as_in_a_part = match self {
            Self::Count if value > f64::from(MAX_COPIES) => {
                return Some("Enter a whole number from 2 to 500, like 3.");
            }
            Self::Count => modeling_module::number::Number::Count,
            Self::Spacing => modeling_module::number::Number::Spacing,
            Self::Angle => modeling_module::number::Number::Angle,
            Self::Position(_)
            | Self::Rotation(_)
            | Self::Offset
            | Self::Across(_)
            | Self::Tilt
            | Self::Direction => return None,
        };
        (!as_in_a_part.accepts(value)).then(|| as_in_a_part.hint())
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
