//! Patterns of placed parts: copies the build places in a line or around an axis.

use crate::joint::{Joint, Snap};
use crate::number::{Expressions, Number, Numbered};
use modeling_module::expression::Expression;
use modeling_module::holes::{like_holes, HoleError, HoleKey, LikeHoles};
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::operation::sketch_pattern::MAX_INSTANCES;
use modeling_module::step_error::AxisError;
use nalgebra::{Isometry3, Point3, Translation3, Unit, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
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
    /// Fills the holes like the one `joint` holds a copied part in, `None` until one is picked.
    Holes { joint: Option<Uuid> },
}

impl Eq for InstancePatternKind {}

impl Hash for InstancePatternKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Linear {
                direction: axis,
                count,
                spacing: value,
            }
            | Self::Circular {
                axis,
                count,
                angle_deg: value,
            } => (axis, count, value.to_bits()).hash(state),
            Self::Holes { joint } => joint.hash(state),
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
    Hole(HoleKey),
}

/// The id of the copy `pattern` makes of the placed `part` at `key`. Joints, picks and hidden
/// parts keep it, so it stays the same forever.
///
/// # Panics
/// Never, as a key holds no map with other keys than text.
#[must_use]
pub fn copy_id(pattern: Uuid, key: &CopyKey, part: Uuid) -> Uuid {
    let mut name = part.as_bytes().to_vec();
    match key {
        CopyKey::Index(index) => {
            name.push(0);
            name.extend(index.to_le_bytes());
        }
        CopyKey::Hole(hole) => {
            name.push(1);
            // The saved form of a name never changes (`docs/specs/saved-format.md`, section 11).
            name.extend(project::deep::to_vec(hole).expect("a key holds no map with other keys"));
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
    /// The part its pattern moved here: `of`, or the copy of another pattern.
    pub from: Uuid,
    /// The part holding the axis or the holes of its pattern, `None` for an origin axis.
    pub on: Option<Uuid>,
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
    #[error("Join a copied part to one of the holes first.")]
    NoJoint,
    #[error(
        "The joint that held the copied part in this hole is gone. Edit the pattern to pick other holes, or join the part again."
    )]
    JointGone,
    #[error("The joint this pattern follows failed. Repair it or pick another one.")]
    JointFailed,
    #[error(transparent)]
    Hole(#[from] HoleError),
    #[error(
        "A pattern makes at most {MAX_COPIES} copies. Enter a smaller count or copy fewer parts."
    )]
    TooMany,
    #[error("There are {holes} holes like this one. Filling them takes {copies} copies, and a pattern holds at most {MAX_COPIES}.")]
    TooManyHoles { holes: usize, copies: usize },
}

impl InstancePatternKind {
    /// The line it runs along or turns about, `None` for one that fills holes.
    #[must_use]
    pub const fn axis(&self) -> Option<&PatternAxis> {
        match self {
            Self::Linear {
                direction: axis, ..
            }
            | Self::Circular { axis, .. } => Some(axis),
            Self::Holes { .. } => None,
        }
    }

    pub const fn axis_mut(&mut self) -> Option<&mut PatternAxis> {
        match self {
            Self::Linear {
                direction: axis, ..
            }
            | Self::Circular { axis, .. } => Some(axis),
            Self::Holes { .. } => None,
        }
    }

    /// The typed count, `None` for one that fills as many holes as there are.
    #[must_use]
    pub const fn count(&self) -> Option<u32> {
        match self {
            Self::Linear { count, .. } | Self::Circular { count, .. } => Some(*count),
            Self::Holes { .. } => None,
        }
    }

    pub const fn count_mut(&mut self) -> Option<&mut u32> {
        match self {
            Self::Linear { count, .. } | Self::Circular { count, .. } => Some(count),
            Self::Holes { .. } => None,
        }
    }

    /// Degrees from one place of a circular pattern to the next, `None` for another kind.
    #[must_use]
    pub fn step_deg(&self) -> Option<f64> {
        match self {
            Self::Circular {
                count, angle_deg, ..
            } => Some(angle_deg / f64::from(gaps(*angle_deg, (*count).max(2)))),
            Self::Linear { .. } | Self::Holes { .. } => None,
        }
    }

    /// The numbers the kind has, in the order of its dialog.
    #[must_use]
    pub const fn numbers(&self) -> &'static [Number] {
        match self {
            Self::Linear { .. } => &[Number::Count, Number::Spacing],
            Self::Circular { .. } => &[Number::Count, Number::Angle],
            Self::Holes { .. } => &[],
        }
    }

    /// The part besides the copied `parts` the places depend on: the one holding the axis or the
    /// holes.
    pub(crate) fn reads(&self, joints: &[Joint], parts: &[Uuid]) -> Option<Uuid> {
        match self {
            Self::Linear {
                direction: axis, ..
            }
            | Self::Circular { axis, .. } => axis.on,
            Self::Holes { joint } => {
                let joint = joints.iter().find(|j| Some(j.id) == *joint)?;
                let mut snaps = [&joint.first, &joint.second].into_iter().flatten();
                let holder = snaps.find(|snap| !parts.contains(&snap.instance))?;
                Some(holder.instance)
            }
        }
    }

    /// The places of the copies of `parts`, each with how a copied part moves there. `joints` are
    /// those of the assembly.
    ///
    /// # Errors
    /// Returns [`PatternError`] when the axis or the joint is gone or the joint is in no hole.
    pub fn places(
        &self,
        occurrences: &[Occurrence],
        joints: &[Joint],
        parts: &[Uuid],
    ) -> Result<Vec<(CopyKey, Isometry3<f64>)>, PatternError> {
        let axis = match self {
            Self::Linear {
                direction: axis, ..
            }
            | Self::Circular { axis, .. } => axis,
            Self::Holes { joint } => {
                let joint = joint.ok_or(PatternError::NoJoint)?;
                let joint = joints
                    .iter()
                    .find(|j| j.id == joint)
                    .ok_or(PatternError::JointGone)?;
                return filled_holes(occurrences, joint, parts);
            }
        };
        let (origin, direction) = axis.line(occurrences)?;
        let count = self.count().unwrap_or(1).clamp(1, MAX_COPIES);
        let motion = |index: u32| match self {
            Self::Holes { .. } => Isometry3::identity(),
            Self::Linear { spacing, .. } => {
                Translation3::from(direction.into_inner() * (f64::from(index) * spacing)).into()
            }
            Self::Circular { angle_deg, .. } => {
                let gaps = f64::from(gaps(*angle_deg, count));
                let angle = (angle_deg * f64::from(index) / gaps).to_radians();
                Isometry3::rotation_wrt_point(
                    UnitQuaternion::from_axis_angle(&direction, angle),
                    origin,
                )
            }
        };
        Ok((1..count).map(|i| (CopyKey::Index(i), motion(i))).collect())
    }
}

/// How many steps `angle_deg` splits into for `count` places: a full turn closes on the first.
fn gaps(angle_deg: f64, count: u32) -> u32 {
    if angle_deg.abs() < 360.0 - 1e-9 {
        count - 1
    } else {
        count
    }
}

/// The part `joint` joins one of `parts` to, and where on it.
///
/// # Errors
/// Returns [`PatternError`] when `joint` joins none of `parts` to another part.
fn held_on<'a>(
    occurrences: &'a [Occurrence],
    joint: &'a Joint,
    parts: &[Uuid],
) -> Result<(&'a Occurrence, &'a Snap), PatternError> {
    let (Some(first), Some(second)) = (&joint.first, &joint.second) else {
        return Err(PatternError::JointFailed);
    };
    let snap = match [first, second].map(|s| parts.contains(&s.instance)) {
        [true, false] => second,
        [false, true] => first,
        _ => return Err(PatternError::NoJoint),
    };
    let holder = occurrences
        .iter()
        .find(|o| o.id == snap.instance)
        .ok_or(PatternError::JointFailed)?;
    Ok((holder, snap))
}

/// The part with the holes and the holes like the one `joint` holds one of `parts` in.
///
/// # Errors
/// Returns [`PatternError`] when `joint` joins none of `parts` to another part, or that one in no
/// hole.
pub fn holes_of<'a>(
    occurrences: &'a [Occurrence],
    joint: &'a Joint,
    parts: &[Uuid],
) -> Result<(&'a Occurrence, LikeHoles), PatternError> {
    let (holder, snap) = held_on(occurrences, joint, parts)?;
    let holes = like_holes(&holder.source, &snap.at, snap.face_normal())?;
    Ok((holder, holes))
}

/// The hole of `holder` that `joint` holds another part in, with that part.
pub(crate) fn held_in<'a>(joint: &Joint, holder: &'a Occurrence) -> Option<(Uuid, &'a HoleKey)> {
    let ends = [joint.first.as_deref()?, joint.second.as_deref()?];
    let (snap, part) = match ends.map(|snap| snap.instance == holder.id) {
        [true, false] => (ends[0], ends[1].instance),
        [false, true] => (ends[1], ends[0].instance),
        _ => return None,
    };
    let hole = holder.source.hole_at(&snap.at, snap.face_normal()).ok()?;
    Some((part, hole))
}

/// The parts among `parts` that a joint of `joints` holds in another hole like the one of `by`,
/// which don't go along with the part in that one, with their holes.
pub(crate) fn held_elsewhere<'a>(
    occurrences: &'a [Occurrence],
    joints: impl Iterator<Item = &'a Joint>,
    by: &Joint,
    parts: &[Uuid],
) -> Vec<(Uuid, HoleKey)> {
    let Ok((holder, holes)) = holes_of(occurrences, by, parts) else {
        return Vec::new();
    };
    let others: HashSet<&HoleKey> = holes.others.iter().map(|hole| &hole.key).collect();
    let moved = held_in(by, holder).map(|(part, _)| part);
    joints
        .filter(|joint| joint.id != by.id)
        .filter_map(|joint| held_in(joint, holder))
        .filter(|(part, hole)| {
            Some(*part) != moved && parts.contains(part) && others.contains(hole)
        })
        .map(|(part, hole)| (part, hole.clone()))
        .collect()
}

fn filled_holes(
    occurrences: &[Occurrence],
    joint: &Joint,
    parts: &[Uuid],
) -> Result<Vec<(CopyKey, Isometry3<f64>)>, PatternError> {
    let (holder, holes) = holes_of(occurrences, joint, parts)?;
    let own = holes.own.center;
    let places = holes.others.into_iter().map(|hole| {
        // Like holes open the same way, so a copy only shifts from hole to hole.
        let shift = holder.placement.rotation * (hole.center - own);
        (CopyKey::Hole(hole.key), Translation3::from(shift).into())
    });
    Ok(places.collect())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InstancePatternChange {
    Rename(String),
    SetParts(Vec<Uuid>),
    /// Switches the kind. Where both kinds have a count and an axis the pattern keeps its own,
    /// whatever the new kind holds. It loses the expression of a Count the new kind has not, and
    /// always its left out places and the expressions of Spacing and Angle, also of the number
    /// the new kind has.
    SetKind(InstancePatternKind),
    SetAxis(PatternAxis),
    SetCount(u32),
    SetSpacing(f64),
    SetAngle(f64),
    /// Fills the holes like the one this joint is in.
    SetJoint(Option<Uuid>),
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
            Self::SetJoint(joint) => joint.hash(state),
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
                if let (Some(new), Some(own)) = (kind.axis_mut(), self.kind.axis()) {
                    new.clone_from(own);
                }
                if let (Some(new), Some(own)) = (kind.count_mut(), self.kind.count()) {
                    *new = own;
                }
                self.kind = kind;
                self.skipped.clear();
                self.expressions.remove(Number::Spacing);
                self.expressions.remove(Number::Angle);
                if self.kind.count().is_none() {
                    self.expressions.remove(Number::Count);
                }
            }
            InstancePatternChange::SetAxis(axis) => {
                if let Some(own) = self.kind.axis_mut() {
                    *own = axis;
                }
            }
            InstancePatternChange::SetJoint(joint) => {
                if let InstancePatternKind::Holes { joint: own } = &mut self.kind {
                    *own = joint;
                }
            }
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
