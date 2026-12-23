//! Placed instances: the source model in its own frame, and where it sits.

use crate::model_names::ModelNames;
use crate::persistent_data::BuiltModel;
use crate::placement::Placement;
use crate::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::TopoRef;
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Compound, Shape};
use sketch_solver::math;
use std::sync::Arc;
use uuid::Uuid;

/// One placed instance: its model in the source's frame, placed by `placement`.
#[derive(Debug, Clone)]
pub struct Occurrence {
    /// The instance that placed it.
    pub id: Uuid,
    pub source: Arc<BuiltModel>,
    pub placement: Isometry3<f64>,
    pub grounded: bool,
    /// Whether the shape of the model placing it holds it, false while hidden or when the kernel can't place it.
    pub shown: bool,
}

/// Rotations about the X, Y and Z axes through the origin, then the translation.
#[must_use]
pub fn isometry(placement: &Placement) -> Isometry3<f64> {
    let [rx, ry, rz] = placement.rotation_deg.map(f64::to_radians);
    let rotation = UnitQuaternion::from_axis_angle(&Vector3::z_axis(), rz)
        * UnitQuaternion::from_axis_angle(&Vector3::y_axis(), ry)
        * UnitQuaternion::from_axis_angle(&Vector3::x_axis(), rx);
    let [tx, ty, tz] = placement.translation;
    Isometry3::from_parts(Translation3::new(tx, ty, tz), rotation)
}

/// How far the X axis may lean from Z, in radians, before X and Z rotations are told apart.
const UPRIGHT: f64 = 1e-8;

/// The placement whose [`isometry`] is `isometry`.
#[must_use]
pub fn placement(isometry: &Isometry3<f64>) -> Placement {
    Placement {
        translation: isometry.translation.vector.into(),
        rotation_deg: rotation_deg(&isometry.rotation),
    }
}

/// The rotations about the X, Y and Z axes in degrees that make `rotation`, Z zero when it puts
/// the X axis on Z, where X and Z turn about the same line.
#[must_use]
pub fn rotation_deg(rotation: &UnitQuaternion<f64>) -> [f64; 3] {
    let m = rotation.to_rotation_matrix();
    // Both entries are rounding noise there, and so would be the angles read from them.
    if math::hypot(m[(2, 1)], m[(2, 2)]) > UPRIGHT {
        let angles: [f64; 3] = m.euler_angles().into();
        return angles.map(f64::to_degrees);
    }
    // Subtracted from zero, as a minus sign would make zero into minus zero.
    let turn = math::atan2(0.0 - m[(1, 2)], m[(1, 1)]);
    [turn.to_degrees(), 90.0_f64.copysign(-m[(2, 0)]), 0.0]
}

/// Kernel transformations applying `isometry`, one rotation then one translation.
pub(crate) fn kernel_steps(isometry: &Isometry3<f64>) -> Vec<geom::Transformation> {
    let mut steps = Vec::new();
    if let Some((axis, angle)) = isometry.rotation.axis_angle() {
        steps.push(geom::Transformation::rotation(
            &geom::Axis::new(
                &Point::new(0.0, 0.0, 0.0),
                &Direction::new(axis.x, axis.y, axis.z).expect("axis_angle gives a unit axis"),
            ),
            angle,
        ));
    }
    let t = isometry.translation.vector;
    if t.iter().any(|c| *c != 0.0) {
        steps.push(geom::Transformation::translation(&Vector::new(
            t.x, t.y, t.z,
        )));
    }
    steps
}

/// The shown occurrences as one compound with their names. Those the kernel can't place are no
/// longer shown.
#[must_use]
pub fn placed_together(occurrences: &mut [Occurrence]) -> (Shape, ModelNames) {
    let mut shape = Compound::builder();
    let mut placed = Vec::new();
    for occurrence in occurrences.iter_mut().filter(|o| o.shown) {
        if let Some(moved) = occurrence.placed_shape() {
            shape.add(&moved);
            placed.push((occurrence.clone(), moved));
        } else {
            occurrence.shown = false;
        }
    }
    (shape.build(), ModelNames::placed(placed))
}

impl Occurrence {
    /// The frame at `at` on the source model, placed. `on` is the face an
    /// edge, vertex or circle snap was picked from, and `normal` the normal its planar faces read.
    ///
    /// # Errors
    /// Returns the [`SnapError`] of geometry that is gone from the source.
    pub fn frame_at(
        &self,
        at: &SnapGeometry,
        on: Option<&TopoRef>,
        normal: FaceNormal,
    ) -> Result<Isometry3<f64>, SnapError> {
        Ok(self.placement * frame_at(&self.source.names, &self.source.shape, at, on, normal)?)
    }

    /// The source shape moved into place, sharing its geometry and triangulation, `None` when the kernel fails.
    #[must_use]
    pub fn placed_shape(&self) -> Option<Shape> {
        let mut shape = self.source.shape.clone();
        for transformation in kernel_steps(&self.placement) {
            shape = shape.moved_op(&transformation).shape().ok()?;
        }
        Some(shape)
    }
}
