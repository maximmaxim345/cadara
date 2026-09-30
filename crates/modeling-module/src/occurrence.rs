//! Inserted documents placed in the walk: the source model in its own frame, and where it sits.

use crate::operation::insert::Placement;
use crate::operation::joint::Snap;
use crate::persistent_data::BuiltModel;
use crate::snap::{snap_frame, SnapError};
use crate::topo::name::{NameTag, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Shape, ShapeHistory};
use std::sync::Arc;
use uuid::Uuid;

/// One inserted document: its model in the source's frame, placed into the
/// document by `placement`.
#[derive(Debug, Clone)]
pub struct Occurrence {
    /// The insert step that placed it.
    pub step: Uuid,
    pub source: Arc<BuiltModel>,
    pub placement: Isometry3<f64>,
    pub grounded: bool,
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

/// Kernel transformations applying `isometry`, one rotation then one translation.
pub(crate) fn kernel_steps(isometry: &Isometry3<f64>) -> Vec<geom::Transformation> {
    let mut steps = Vec::new();
    if let Some((axis, angle)) = isometry.rotation.axis_angle() {
        steps.push(geom::Transformation::rotation(
            &geom::Axis::new(
                &Point::new(0.0, 0.0, 0.0),
                &Direction::new(axis.x, axis.y, axis.z),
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

impl Occurrence {
    /// The frame of `snap` on the source model, placed into the document.
    ///
    /// # Errors
    /// Returns the [`SnapError`] of a snap whose geometry is gone from the source.
    pub fn snap_frame(&self, snap: &Snap) -> Result<Isometry3<f64>, SnapError> {
        Ok(self.placement * snap_frame(&self.source.names, &self.source.shape, snap)?)
    }

    /// The source model moved into the document, with every named face and
    /// edge registered under the insert step. `None` when the kernel fails.
    #[must_use]
    pub fn placed(&self) -> Option<(Shape, NameRegistry)> {
        let built = &self.source;
        let mut tracked: Vec<(TopoName, Vec<Shape>)> = built
            .shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
            .filter_map(|sub| Some((built.names.name_of(&sub)?.clone(), vec![sub])))
            .collect();
        let mut shape = built.shape.clone();
        for transformation in kernel_steps(&self.placement) {
            let op = shape.transform_op(&transformation);
            let moved = op.shape().ok()?;
            for (_, subs) in &mut tracked {
                *subs = subs.iter().flat_map(|sub| op.modified(sub)).collect();
            }
            shape = moved;
        }
        let mut names = NameRegistry::default();
        for (source, subs) in tracked {
            for sub in subs {
                names.insert(
                    TopoName {
                        step: self.step,
                        kind: source.kind,
                        tag: NameTag::Inserted,
                        parents: vec![source.clone()],
                    },
                    sub,
                );
            }
        }
        Some((shape, names))
    }
}
