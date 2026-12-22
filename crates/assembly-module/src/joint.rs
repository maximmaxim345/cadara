//! Joints: one instance placed against another by matching two snap points.

use crate::number::{axis_index, Number, Numbered};
use modeling_module::expression::Parameter;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::{open_cylinder_end, FaceNormal, SnapGeometry};
use modeling_module::topo::name::TopoRef;
use nalgebra::{Isometry3, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// How much wider than its hole, relative to the hole's radius, a boss may be and still seat.
pub const FIT_TOLERANCE: f64 = 1e-6;

/// The largest difference, in degrees and millimeters, at which a joint stands at a value.
const STANDS: f64 = 1e-6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JointKind {
    #[default]
    Rigid,
    Revolute,
    Slider,
    Cylindrical,
}

impl JointKind {
    /// Whether the joint leaves the turn about its axis free.
    #[must_use]
    pub const fn turns(self) -> bool {
        matches!(self, Self::Revolute | Self::Cylindrical)
    }

    /// Whether the joint leaves the shift along its axis free.
    #[must_use]
    pub const fn slides(self) -> bool {
        matches!(self, Self::Slider | Self::Cylindrical)
    }
}

/// The axis of the second snap's frame a joint moves about or along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JointAxis {
    X,
    Y,
    #[default]
    Z,
}

impl JointAxis {
    #[must_use]
    pub fn direction(self) -> Vector3<f64> {
        match self {
            Self::X => Vector3::x(),
            Self::Y => Vector3::y(),
            Self::Z => Vector3::z(),
        }
    }

    /// The turn taking Z onto this axis.
    #[must_use]
    pub fn from_z(self) -> UnitQuaternion<f64> {
        let quarter = std::f64::consts::FRAC_PI_2;
        match self {
            Self::X => UnitQuaternion::from_axis_angle(&Vector3::y_axis(), quarter),
            Self::Y => UnitQuaternion::from_axis_angle(&Vector3::x_axis(), -quarter),
            Self::Z => UnitQuaternion::identity(),
        }
    }
}

/// Bounds on one value of a joint, each `None` while off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Limits {
    /// `value` moved inside the bounds that are on.
    #[must_use]
    pub fn clamp(self, value: f64) -> f64 {
        let value = self.max.map_or(value, |max| value.min(max));
        self.min.map_or(value, |min| value.max(min))
    }

    fn hash<H: Hasher>(self, state: &mut H) {
        for bound in [self.min, self.max] {
            bound.map(f64::to_bits).hash(state);
        }
    }
}

/// The limits of a joint's turn, in degrees, and of its slide along the axis, in millimeters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct JointLimits {
    pub angle: Limits,
    pub offset: Limits,
}

impl JointLimits {
    fn hash<H: Hasher>(self, state: &mut H) {
        self.angle.hash(state);
        self.offset.hash(state);
    }
}

/// A point with a full frame on one instance, named in the instance's source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Snap {
    pub instance: Uuid,
    pub at: SnapGeometry,
    /// The face an edge, vertex or circle snap was picked from, whose normal is then its Z axis.
    pub on: Option<TopoRef>,
    /// Reads the normals of flat faces out of the material, which snaps saved before it read
    /// from the face's plane axis, into the material on some revolved, mirrored and chamfered faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oriented: bool,
}

impl Snap {
    #[must_use]
    pub const fn new(instance: Uuid, at: SnapGeometry, on: Option<TopoRef>) -> Self {
        Self {
            instance,
            at,
            on,
            oriented: true,
        }
    }

    /// The normal the snap's flat faces read.
    #[must_use]
    pub const fn face_normal(&self) -> FaceNormal {
        FaceNormal::new(self.oriented)
    }

    /// The snap's frame in the assembly `model`, `None` when its instance or geometry is gone.
    #[must_use]
    pub fn frame(&self, model: &BuiltModel) -> Option<Isometry3<f64>> {
        model
            .occurrences
            .iter()
            .find(|o| o.id == self.instance)?
            .frame_at(&self.at, self.on.as_ref(), self.face_normal())
            .ok()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub id: Uuid,
    pub name: String,
    pub kind: JointKind,
    /// The joint holds `first`'s frame on `second`'s, turned to face it.
    pub first: Option<Box<Snap>>,
    pub second: Option<Box<Snap>>,
    /// The axis of `second`'s frame the motion runs about or along, and the angle turns about.
    pub axis: JointAxis,
    /// Shift of the first snap in the second snap's frame.
    pub offset: [f64; 3],
    /// Turn about the joint axis.
    pub angle_deg: f64,
    /// Points both Z axes the same way instead of against each other.
    pub flip: bool,
    /// Hold the angle while the joint turns and the offset along the axis while it slides.
    #[serde(default)]
    pub limits: JointLimits,
    /// Offset and Angle typed as expressions, which the build evaluates over the values.
    #[serde(default, skip_serializing_if = "crate::number::Expressions::is_empty")]
    pub expressions: crate::number::Expressions,
}

impl Eq for Joint {}

impl Hash for Joint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.name.hash(state);
        self.kind.hash(state);
        self.first.hash(state);
        self.second.hash(state);
        self.axis.hash(state);
        for c in self.offset.iter().chain([&self.angle_deg]) {
            c.to_bits().hash(state);
        }
        self.flip.hash(state);
        self.limits.hash(state);
        self.expressions.hash(state);
    }
}

impl Joint {
    /// Whether a snap of the joint sits on `instance`.
    #[must_use]
    pub fn uses(&self, instance: Uuid) -> bool {
        [&self.first, &self.second]
            .into_iter()
            .flatten()
            .any(|snap| snap.instance == instance)
    }

    /// The frame on the part the joint holds still that the moved part turns about and slides
    /// along at its angle and offset: Z the way both grow, X at angle 0, the origin at offset 0.
    /// `second_moves` when the build moved the second snap's part, `seated` when it seated a
    /// boss in a hole.
    #[must_use]
    pub fn motion_frame(
        &self,
        model: &BuiltModel,
        second_moves: bool,
        seated: bool,
    ) -> Option<Isometry3<f64>> {
        if second_moves {
            let half_turn =
                UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
            let first = self.first.as_deref()?.frame(model)?;
            return Some(first * self.facing(seated) * self.axis.from_z() * half_turn);
        }
        let mut across = Vector3::from(self.offset);
        across -= self.axis.direction() * across.dot(&self.axis.direction());
        let second = self.second.as_deref()?.frame(model)?;
        Some(second * nalgebra::Translation3::from(across) * self.axis.from_z())
    }

    /// How the first snap's frame turns onto the second's: Z against Z, or along it with
    /// `flip`, the other way round when `seated`.
    #[must_use]
    pub fn facing(&self, seated: bool) -> UnitQuaternion<f64> {
        if self.flip == seated {
            UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        } else {
            UnitQuaternion::identity()
        }
    }

    /// Whether the joint seats a boss in a hole: both snaps are open cylinder ends, one a boss
    /// and the other a hole at least as wide, `occurrences` holding their parts.
    #[must_use]
    pub fn seats_inside(&self, occurrences: &[Occurrence]) -> bool {
        let (Some(first), Some(second)) = (self.first.as_deref(), self.second.as_deref()) else {
            return false;
        };
        let end = |snap: &Snap| {
            let source = &occurrences.iter().find(|o| o.id == snap.instance)?.source;
            open_cylinder_end(&source.names, &source.shape, &snap.at, snap.face_normal())
        };
        let (Some(a), Some(b)) = (end(first), end(second)) else {
            return false;
        };
        let (boss, hole) = match (a.boss, b.boss) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => return false,
        };
        boss.radius <= hole.radius * (1.0 + FIT_TOLERANCE)
    }

    /// The changes a drag to `angle_deg` and to `offset` mm along the joint axis makes, none for values it keeps.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "a drag that ends where it started hands back the stored values themselves"
    )]
    pub fn dragged(&self, angle_deg: f64, offset: f64) -> Vec<JointChange> {
        let mut changes = Vec::new();
        if self.kind.turns() && angle_deg != self.angle_deg {
            changes.push(JointChange::SetAngle(angle_deg));
        }
        let axis = self.axis.direction();
        let along = self
            .offset
            .iter()
            .zip(axis.iter())
            .map(|(o, a)| o * a)
            .sum::<f64>();
        if self.kind.slides() && offset != along {
            changes.push(JointChange::SetOffset(std::array::from_fn(|i| {
                if axis[i] == 0.0 {
                    self.offset[i]
                } else {
                    offset
                }
            })));
        }
        changes
    }

    /// The changes storing the angle and offset at which `occurrences` show the parts of the
    /// joint, where a loop of joints took them from the stored ones, and whether an expression
    /// or a limit keeps a number at another value.
    pub(crate) fn standing(
        &self,
        parameters: &[Parameter],
        occurrences: &[Occurrence],
    ) -> (Vec<JointChange>, bool) {
        let frame = |snap: Option<&Snap>| {
            let snap = snap?;
            let part = occurrences.iter().find(|o| o.id == snap.instance)?;
            let frame = part.frame_at(&snap.at, snap.on.as_ref(), snap.face_normal());
            frame.ok()
        };
        let frames = frame(self.first.as_deref()).zip(frame(self.second.as_deref()));
        let Some((first, second)) = frames else {
            return (Vec::new(), false);
        };
        let facing = self.facing(self.seats_inside(occurrences));
        let axis = self.axis.from_z();
        let motion = axis.inverse() * (second.inverse() * first * facing.inverse()) * axis;

        let index = axis_index(self.axis);
        let (resolved, _) = self.resolved(parameters);
        let turn = motion.rotation.scaled_axis().z.to_degrees();
        let turns = ((resolved.angle_deg - turn) / 360.0).round();
        let mut kept = false;
        let mut value = |number, limits: Limits, own: f64, stored: f64, shown: f64| {
            if (shown - stored).abs() < STANDS {
                return own;
            }
            let limited = limits.clamp(shown);
            if self.expressions.get(number).is_some() || (limited - shown).abs() > STANDS {
                kept = true;
                return own;
            }
            limited
        };
        let (mut angle, mut offset) = (self.angle_deg, self.offset[index]);
        if self.kind.turns() {
            let shown = turns.mul_add(360.0, turn);
            let limits = self.limits.angle;
            angle = value(Number::Angle, limits, angle, resolved.angle_deg, shown);
        }
        if self.kind.slides() {
            let (stored, shown) = (resolved.offset[index], motion.translation.z);
            offset = value(Number::Offset, self.limits.offset, offset, stored, shown);
        }
        (self.dragged(angle, offset), kept)
    }

    pub fn apply_change(&mut self, change: JointChange) {
        match change {
            JointChange::SetKind(kind) => self.kind = kind,
            JointChange::SetFirst(snap) => self.first = snap,
            JointChange::SetSecond(snap) => self.second = snap,
            JointChange::SetAxis(axis) => self.axis = axis,
            JointChange::SetOffset(offset) => self.offset = offset,
            JointChange::SetAngle(angle) => self.angle_deg = angle,
            JointChange::SetFlip(flip) => self.flip = flip,
            JointChange::SetLimits(limits) => self.limits = limits,
            JointChange::Rename(name) => self.name = name,
            JointChange::SetExpression(number, expression) => {
                crate::number::Numbered::set_expression(self, number, expression);
            }
        }
        self.hold_limits();
    }

    pub(crate) fn hold_limits(&mut self) {
        if self.kind.turns() {
            self.angle_deg = self.limits.angle.clamp(self.angle_deg);
        }
        if self.kind.slides() {
            let along = &mut self.offset[match self.axis {
                JointAxis::X => 0,
                JointAxis::Y => 1,
                JointAxis::Z => 2,
            }];
            *along = self.limits.offset.clamp(*along);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JointChange {
    SetKind(JointKind),
    SetFirst(Option<Box<Snap>>),
    SetSecond(Option<Box<Snap>>),
    SetAxis(JointAxis),
    SetOffset([f64; 3]),
    SetAngle(f64),
    SetFlip(bool),
    SetLimits(JointLimits),
    Rename(String),
    /// Types a number as an expression, `None` leaving it its stored value.
    SetExpression(
        crate::number::Number,
        Option<modeling_module::expression::Expression>,
    ),
}

impl JointChange {
    /// Whether this change and `earlier` set the same field.
    #[must_use]
    pub fn same_field(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetExpression(a, _), Self::SetExpression(b, _)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }
}

impl Eq for JointChange {}

impl Hash for JointChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetKind(kind) => kind.hash(state),
            Self::SetFirst(snap) | Self::SetSecond(snap) => snap.hash(state),
            Self::SetAxis(axis) => axis.hash(state),
            Self::SetOffset(offset) => offset.iter().for_each(|c| c.to_bits().hash(state)),
            Self::SetAngle(angle) => angle.to_bits().hash(state),
            Self::SetFlip(flip) => flip.hash(state),
            Self::SetLimits(limits) => limits.hash(state),
            Self::Rename(name) => name.hash(state),
            Self::SetExpression(number, expression) => (number, expression).hash(state),
        }
    }
}
