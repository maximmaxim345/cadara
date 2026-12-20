//! Datum plane steps: reusable work planes derived from other planes.

use super::pattern::Axis;
use super::sketch::{ResolvedFrame, SketchPlane};
use nalgebra::{Point3, Unit, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::hash::{Hash, Hasher};

/// A named work plane: a base plane moved along its normal, turned about an axis or halfway to a second plane.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DatumPlane {
    pub base: SketchPlane,
    /// Used by [`DatumKind::Offset`] only.
    pub offset: f64,
    #[serde(default, skip_serializing_if = "DatumKind::is_offset")]
    pub kind: DatumKind,
}

/// How a datum plane follows from its base plane.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum DatumKind {
    /// The base plane moved by the datum's offset.
    #[default]
    Offset,
    /// The plane through `axis` turned from the base plane by `angle` (radians).
    Angle { axis: Option<Axis>, angle: f64 },
    /// The plane halfway between the base plane and `second`.
    Midway { second: Option<SketchPlane> },
}

/// The angle a new Angle datum starts at, in radians.
pub const NEW_ANGLE: f64 = std::f64::consts::FRAC_PI_4;

impl DatumKind {
    #[must_use]
    pub const fn is_offset(&self) -> bool {
        matches!(self, Self::Offset)
    }
}

impl Eq for DatumPlane {}

impl Hash for DatumPlane {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.base.hash(state);
        self.offset.to_bits().hash(state);
        if !self.kind.is_offset() {
            self.kind.hash(state);
        }
    }
}

impl Eq for DatumKind {}

impl Hash for DatumKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Offset => 0u8.hash(state),
            Self::Angle { axis, angle } => {
                1u8.hash(state);
                axis.hash(state);
                angle.to_bits().hash(state);
            }
            Self::Midway { second } => {
                2u8.hash(state);
                second.hash(state);
            }
        }
    }
}

/// The plane through the line at `origin` along `direction` turned from `base` by `angle` about the line, `None` when the line crosses `base`.
#[must_use]
pub fn angled_frame(
    base: &ResolvedFrame,
    origin: Point3<f64>,
    direction: Vector3<f64>,
    angle: f64,
) -> Option<ResolvedFrame> {
    let direction = direction.try_normalize(1e-12)?;
    if direction.dot(&base.normal).abs() > 1e-6 {
        return None;
    }
    let x_axis = (direction - base.normal * direction.dot(&base.normal)).normalize();
    let turn = UnitQuaternion::from_axis_angle(&Unit::new_unchecked(x_axis), angle);
    let normal = turn * base.normal;
    let origin = origin + x_axis * x_axis.dot(&(base.origin - origin));
    Some(ResolvedFrame {
        origin,
        x_axis,
        y_axis: normal.cross(&x_axis),
        normal,
    })
}

/// Planes whose normals lie within this angle (radians) of each other or of opposite count as parallel for a Midway datum.
pub const MIDWAY_PARALLEL: f64 = 1e-6;

/// The plane halfway between `first` and `second`: their middle plane when parallel, else the bisector through their meeting line that has their origins on opposite sides.
#[must_use]
pub fn midway_frame(first: &ResolvedFrame, second: &ResolvedFrame) -> ResolvedFrame {
    let (n1, n2) = (first.normal, second.normal);
    let line = n1.cross(&n2);
    if line.norm() <= math::sin(MIDWAY_PARALLEL) {
        return first.offset(n1.dot(&(second.origin - first.origin)) / 2.0);
    }
    let first_from_second = n2.dot(&(first.origin - second.origin));
    let second_from_first = n1.dot(&(second.origin - first.origin));
    let (bisector, first_off) = if first_from_second * second_from_first > 1e-12 {
        (n1 - n2, -first_from_second)
    } else {
        (n1 + n2, first_from_second)
    };
    let normal = bisector.normalize();
    let x_axis = line.normalize();
    let origin = first.origin - normal * (first_off / bisector.norm());
    ResolvedFrame {
        origin,
        x_axis,
        y_axis: normal.cross(&x_axis),
        normal,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DatumChange {
    /// Boxed: a sketch plane dwarfs the offset variant.
    SetBase(Box<SketchPlane>),
    SetOffset(f64),
    /// Boxed like the base.
    SetKind(Box<DatumKind>),
}

impl Eq for DatumChange {}

impl Hash for DatumChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetBase(base) => {
                0u8.hash(state);
                base.hash(state);
            }
            Self::SetOffset(offset) => {
                1u8.hash(state);
                offset.to_bits().hash(state);
            }
            Self::SetKind(kind) => {
                2u8.hash(state);
                kind.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for DatumPlane {
    type Change = DatumChange;

    fn apply_change(&mut self, change: DatumChange) {
        match change {
            DatumChange::SetBase(base) => self.base = *base,
            DatumChange::SetOffset(offset) => self.offset = offset,
            DatumChange::SetKind(kind) => self.kind = *kind,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<DatumChange> {
        let mut changes = vec![];
        if self.base != target.base {
            changes.push(DatumChange::SetBase(Box::new(target.base.clone())));
        }
        if self.offset.to_bits() != target.offset.to_bits() {
            changes.push(DatumChange::SetOffset(target.offset));
        }
        if self.kind != target.kind {
            changes.push(DatumChange::SetKind(Box::new(target.kind.clone())));
        }
        changes
    }
}

impl DatumChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBase(_) => "Set base",
            Self::SetOffset(_) => "Set offset",
            Self::SetKind(_) => "Set type",
        }
    }
}
