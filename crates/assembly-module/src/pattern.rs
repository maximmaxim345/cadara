//! Patterns of placed parts: copies the build places in a line or around an axis.

use crate::number::{Expressions, Number, Numbered};
use modeling_module::expression::Expression;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::operation::sketch_pattern::MAX_INSTANCES;
use modeling_module::step_error::AxisError;
use nalgebra::{Isometry3, Point3, Translation3, Unit, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The most copies one pattern makes.
pub const MAX_COPIES: u32 = MAX_INSTANCES;

/// Copies of placed parts, computed by each build from where the parts lie.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InstancePattern {
    pub id: Uuid,
    pub name: String,
    /// Instances, or patterns earlier in the assembly's list, copied with all they place.
    pub parts: Vec<Uuid>,
    pub kind: InstancePatternKind,
    /// Places left empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<CopyKey>,
    /// Count, Spacing and Angle typed as expressions, which the build evaluates over the values.
    #[serde(default, skip_serializing_if = "Expressions::is_empty")]
    pub expressions: Expressions,
}

/// Where the copies go. `count` includes the place the copied parts lie at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InstancePatternKind {
    Linear {
        direction: PatternAxis,
        count: u32,
        spacing: f64,
    },
    Circular {
        axis: PatternAxis,
        count: u32,
        /// The whole sweep, divided evenly over the places, the last on its end below a full turn.
        angle_deg: f64,
    },
}

impl Eq for InstancePatternKind {}

impl Hash for InstancePatternKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        self.axis().hash(state);
        self.count().hash(state);
        match self {
            Self::Linear { spacing: value, .. }
            | Self::Circular {
                angle_deg: value, ..
            } => value.to_bits().hash(state),
        }
    }
}

/// The line a pattern runs along or turns about.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PatternAxis {
    /// The instance `reference` lies on, in its source's names and frame, `None` for a world axis.
    pub on: Option<Uuid>,
    pub reference: AxisRef,
    /// Runs the axis the other way.
    pub flip: bool,
}

impl PatternAxis {
    #[must_use]
    pub const fn world(axis: WorldAxis) -> Self {
        Self {
            on: None,
            reference: AxisRef::World(axis),
            flip: false,
        }
    }

    /// A point on the axis and its unit direction, `occurrences` holding the placed parts.
    ///
    /// # Errors
    /// Returns [`PatternError`] when the axis is gone.
    pub fn line(
        &self,
        occurrences: &[Occurrence],
    ) -> Result<(Point3<f64>, Unit<Vector3<f64>>), PatternError> {
        let (origin, direction) = match (self.on, &self.reference) {
            (None, AxisRef::World(axis)) => (Point3::origin(), axis.direction()),
            (on, reference) => {
                let on = occurrences
                    .iter()
                    .find(|o| Some(o.id) == on)
                    .ok_or(PatternError::AxisPart)?;
                let (origin, direction) = on.source.resolve_axis(&placed_axis(on, reference))?;
                (on.placement * origin, on.placement * direction)
            }
        };
        let direction = if self.flip { -direction } else { direction };
        Ok((origin, Unit::new_normalize(direction)))
    }

    /// Whether the edge or face is found by its position or its neighbors instead of its name, so
    /// it may be the wrong one.
    pub(crate) fn found_by_position(&self, occurrences: &[Occurrence]) -> bool {
        let (AxisRef::Edge(reference) | AxisRef::Face(reference)) = &self.reference else {
            return false;
        };
        occurrences
            .iter()
            .find(|o| Some(o.id) == self.on)
            .is_some_and(|on| {
                let (names, reference) = (&on.source.names, on.placed_reference(reference));
                names.found_by_fingerprint(&reference) || names.repaired_by_neighbors(&reference)
            })
    }
}

/// The stored `reference` where it lies in the source of `on`.
fn placed_axis(on: &Occurrence, reference: &AxisRef) -> AxisRef {
    match reference {
        AxisRef::Edge(reference) => AxisRef::Edge(Box::new(on.placed_reference(reference))),
        AxisRef::Face(reference) => AxisRef::Face(Box::new(on.placed_reference(reference))),
        other => other.clone(),
    }
}

/// Names one place of a pattern across changes of its numbers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CopyKey {
    /// How many steps the place is from the copied parts, from 1.
    Index(u32),
}

/// The id of the copy `pattern` makes of the placed `part` at `key`. Joints, picks and hidden
/// parts keep it, so it stays the same forever.
#[must_use]
pub fn copy_id(pattern: Uuid, key: &CopyKey, part: Uuid) -> Uuid {
    let mut name = part.as_bytes().to_vec();
    match key {
        CopyKey::Index(index) => {
            name.push(0);
            name.extend(index.to_le_bytes());
        }
    }
    Uuid::new_v5(&pattern, &name)
}

/// A copy a build placed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedCopy {
    pub id: Uuid,
    pub pattern: Uuid,
    pub key: CopyKey,
    /// The instance it copies, also when its pattern copies another pattern.
    pub of: Uuid,
}

/// Why a pattern places no copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum PatternError {
    #[error("The parts this pattern copies are gone or could not be placed.")]
    NoParts,
    #[error("The part holding the axis is gone or could not be placed. Pick another axis.")]
    AxisPart,
    #[error(transparent)]
    Axis(#[from] AxisError),
    #[error("A pattern makes at most 500 copies. Enter a smaller count or copy fewer parts.")]
    TooMany,
}

impl InstancePatternKind {
    #[must_use]
    pub const fn axis(&self) -> &PatternAxis {
        match self {
            Self::Linear {
                direction: axis, ..
            }
            | Self::Circular { axis, .. } => axis,
        }
    }

    pub const fn axis_mut(&mut self) -> &mut PatternAxis {
        match self {
            Self::Linear {
                direction: axis, ..
            }
            | Self::Circular { axis, .. } => axis,
        }
    }

    #[must_use]
    pub const fn count(&self) -> u32 {
        match self {
            Self::Linear { count, .. } | Self::Circular { count, .. } => *count,
        }
    }

    pub const fn count_mut(&mut self) -> &mut u32 {
        match self {
            Self::Linear { count, .. } | Self::Circular { count, .. } => count,
        }
    }

    /// The numbers the kind has, in the order of its dialog.
    #[must_use]
    pub const fn numbers(&self) -> [Number; 2] {
        match self {
            Self::Linear { .. } => [Number::Count, Number::Spacing],
            Self::Circular { .. } => [Number::Count, Number::Angle],
        }
    }

    /// The places of the copies, each with how a copied part moves there.
    ///
    /// # Errors
    /// Returns [`PatternError`] when the axis is gone.
    pub fn places(
        &self,
        occurrences: &[Occurrence],
    ) -> Result<Vec<(CopyKey, Isometry3<f64>)>, PatternError> {
        let (origin, direction) = self.axis().line(occurrences)?;
        let count = self.count().clamp(1, MAX_COPIES);
        let motion = |index: u32| match self {
            Self::Linear { spacing, .. } => {
                Translation3::from(direction.into_inner() * (f64::from(index) * spacing)).into()
            }
            Self::Circular { angle_deg, .. } => {
                let gaps = if angle_deg.abs() < 360.0 - 1e-9 {
                    count - 1
                } else {
                    count
                };
                let angle = (angle_deg * f64::from(index) / f64::from(gaps)).to_radians();
                Isometry3::rotation_wrt_point(
                    UnitQuaternion::from_axis_angle(&direction, angle),
                    origin,
                )
            }
        };
        Ok((1..count).map(|i| (CopyKey::Index(i), motion(i))).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InstancePatternChange {
    Rename(String),
    SetParts(Vec<Uuid>),
    /// Switches the kind. The pattern keeps its count and its axis, whatever the new kind holds,
    /// and loses its left out places and the expressions of Spacing and Angle, also of the number
    /// the new kind has.
    SetKind(InstancePatternKind),
    SetAxis(PatternAxis),
    SetCount(u32),
    SetSpacing(f64),
    SetAngle(f64),
    /// Leaves a place out, `false` filling it again.
    SetSkipped(CopyKey, bool),
    /// Types a number as an expression, `None` leaving it its stored value. Does nothing for a
    /// number the kind has not.
    SetExpression(Number, Option<Expression>),
}

impl InstancePatternChange {
    /// Whether this change and `earlier` set the same field.
    #[must_use]
    pub fn same_field(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetExpression(a, _), Self::SetExpression(b, _)) => a == b,
            (Self::SetSkipped(a, _), Self::SetSkipped(b, _)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }
}

impl Eq for InstancePatternChange {}

impl Hash for InstancePatternChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Rename(name) => name.hash(state),
            Self::SetParts(parts) => parts.hash(state),
            Self::SetKind(kind) => kind.hash(state),
            Self::SetAxis(axis) => axis.hash(state),
            Self::SetCount(count) => count.hash(state),
            Self::SetSpacing(value) | Self::SetAngle(value) => value.to_bits().hash(state),
            Self::SetSkipped(key, skipped) => (key, skipped).hash(state),
            Self::SetExpression(number, expression) => (number, expression).hash(state),
        }
    }
}

impl InstancePattern {
    pub fn apply_change(&mut self, change: InstancePatternChange) {
        match change {
            InstancePatternChange::Rename(name) => self.name = name,
            InstancePatternChange::SetParts(parts) => self.parts = parts,
            InstancePatternChange::SetKind(mut kind) => {
                kind.axis_mut().clone_from(self.kind.axis());
                *kind.count_mut() = self.kind.count();
                self.kind = kind;
                self.skipped.clear();
                self.expressions.remove(Number::Spacing);
                self.expressions.remove(Number::Angle);
            }
            InstancePatternChange::SetAxis(axis) => *self.kind.axis_mut() = axis,
            InstancePatternChange::SetCount(count) => {
                self.set_value(Number::Count, f64::from(count));
            }
            InstancePatternChange::SetSpacing(spacing) => self.set_value(Number::Spacing, spacing),
            InstancePatternChange::SetAngle(angle) => self.set_value(Number::Angle, angle),
            InstancePatternChange::SetSkipped(key, skipped) => {
                self.skipped.retain(|k| *k != key);
                if skipped {
                    self.skipped.push(key);
                }
            }
            InstancePatternChange::SetExpression(number, expression) => {
                self.set_expression(number, expression);
            }
        }
    }
}
