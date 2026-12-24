//! Placed instances: the source model in its own frame, and where it sits.

use crate::persistent_data::BuiltModel;
use crate::placement::Placement;
use crate::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::{Fingerprint, NameTag, TopoName, TopoRef};
use crate::topo::registry::{LiveSubshape, NameRegistry};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Shape, ShapeHistory};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// One placed instance: its model in the source's frame, placed by `placement`.
#[derive(Debug, Clone)]
pub struct Occurrence {
    /// The instance that placed it.
    pub id: Uuid,
    /// The part or assembly `source` was built from.
    pub data: DataId,
    pub source: Arc<BuiltModel>,
    pub placement: Isometry3<f64>,
    pub grounded: bool,
    /// Whether the shape of the model placing it holds it, false while hidden or when the kernel can't place it.
    pub shown: bool,
    /// The instance this is a copy of, `None` for an instance itself.
    pub copy: Option<CopyOf>,
}

/// What a pattern of placed parts copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CopyOf {
    pub instance: Uuid,
    /// Which placement of the instance this is, the instance itself counting as 1.
    pub number: u32,
}

/// A part a model places, itself or through the assemblies it places.
#[derive(Debug, Clone)]
pub struct Leaf<'a> {
    /// The occurrences from the one the model places down to the one placing the part.
    pub path: Vec<&'a Occurrence>,
    /// From the part's frame to the model's.
    pub placement: Isometry3<f64>,
    /// Whether every occurrence of the path is shown.
    pub shown: bool,
}

impl<'a> Leaf<'a> {
    /// The occurrence placing the part in the innermost assembly.
    ///
    /// # Panics
    /// Panics when the path is empty, which [`Occurrence::leaves`] never gives.
    #[must_use]
    pub fn occurrence(&self) -> &'a Occurrence {
        self.path
            .last()
            .expect("a leaf has the occurrence placing it")
    }

    /// The ids of the instances from the model down to the part.
    #[must_use]
    pub fn ids(&self) -> Vec<Uuid> {
        self.path.iter().map(|occurrence| occurrence.id).collect()
    }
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

/// The placement whose [`isometry`] is `isometry`.
#[must_use]
pub fn placement(isometry: &Isometry3<f64>) -> Placement {
    let rotation: [f64; 3] = isometry.rotation.euler_angles().into();
    Placement {
        translation: isometry.translation.vector.into(),
        rotation_deg: rotation.map(f64::to_degrees),
    }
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

/// The names of placed occurrences in one registry, as merging them one after another gives.
#[must_use]
pub fn joined_names(placed: &[NameRegistry]) -> NameRegistry {
    NameRegistry::from_entries(
        placed
            .iter()
            .flat_map(|names| names.entries().iter().cloned())
            .collect(),
    )
}

impl Occurrence {
    /// The parts it places, itself when its source is one, hidden ones included, each assembly's
    /// in the order it places them.
    #[must_use]
    pub fn leaves(&self) -> Vec<Leaf<'_>> {
        if self.source.occurrences.is_empty() {
            return vec![Leaf {
                path: vec![self],
                placement: self.placement,
                shown: self.shown,
            }];
        }
        let mut leaves = self.source.leaves();
        for leaf in &mut leaves {
            leaf.path.insert(0, self);
            leaf.placement = self.placement * leaf.placement;
            leaf.shown &= self.shown;
        }
        leaves
    }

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

    /// The source model moved into place, sharing its geometry and triangulation,
    /// with every named face and edge registered under the instance with its
    /// fingerprint moved along. `None` when the kernel fails.
    #[must_use]
    pub fn placed(&self) -> Option<(Shape, NameRegistry)> {
        let built = &self.source;
        let mut tracked: Vec<(TopoName, Fingerprint, Vec<Shape>)> = built
            .shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
            .filter_map(|sub| {
                let (name, fingerprint) = built.names.live_of(&sub)?;
                Some((name.clone(), fingerprint, vec![sub]))
            })
            .collect();
        let mut shape = built.shape.clone();
        for transformation in kernel_steps(&self.placement) {
            let op = shape.moved_op(&transformation);
            let moved = op.shape().ok()?;
            for (_, _, subs) in &mut tracked {
                *subs = subs.iter().flat_map(|sub| op.modified(sub)).collect();
            }
            shape = moved;
        }
        let mut names = NameRegistry::default();
        for (source, fingerprint, subs) in tracked {
            let fingerprint = fingerprint.transformed(&self.placement);
            for sub in subs {
                names.insert_live(
                    TopoName {
                        step: self.id,
                        kind: source.kind,
                        tag: NameTag::Inserted,
                        parents: vec![source.clone()],
                    },
                    LiveSubshape {
                        shape: sub,
                        fingerprint,
                    },
                );
            }
        }
        Some((shape, names))
    }
}
