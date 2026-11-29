//! Joints: one instance placed against another by matching two snap points.

use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use nalgebra::{Isometry3, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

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

/// A point with a full frame on one instance, named in the instance's source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Snap {
    pub instance: Uuid,
    pub at: SnapGeometry,
    /// The face an edge, vertex or circle snap was picked from, whose normal is then its Z axis.
    pub on: Option<TopoRef>,
}

impl Snap {
    /// The snap's frame in the assembly `model`, `None` when its instance or geometry is gone.
    #[must_use]
    pub fn frame(&self, model: &BuiltModel) -> Option<Isometry3<f64>> {
        model
            .occurrences
            .iter()
            .find(|o| o.id == self.instance)?
            .frame_at(&self.at, self.on.as_ref())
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
    /// Offset and Angle typed as expressions, which the build evaluates over the values.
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

    pub fn apply_change(&mut self, change: JointChange) {
        match change {
            JointChange::SetKind(kind) => self.kind = kind,
            JointChange::SetFirst(snap) => self.first = snap,
            JointChange::SetSecond(snap) => self.second = snap,
            JointChange::SetAxis(axis) => self.axis = axis,
            JointChange::SetOffset(offset) => self.offset = offset,
            JointChange::SetAngle(angle) => self.angle_deg = angle,
            JointChange::SetFlip(flip) => self.flip = flip,
            JointChange::Rename(name) => self.name = name,
            JointChange::SetExpression(number, expression) => {
                crate::number::Numbered::set_expression(self, number, expression);
            }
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
            Self::Rename(name) => name.hash(state),
            Self::SetExpression(number, expression) => (number, expression).hash(state),
        }
    }
}
