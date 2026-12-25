//! Placed instances: the source model in its own frame, and where it sits.

use crate::persistent_data::BuiltModel;
use crate::placement::Placement;
use crate::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::{NameTag, RefSelector, TopoName, TopoRef};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::Shape;
use occara::step::Location;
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
    /// The source as its own document has it for a flexible instance, whose joint values may move
    /// parts of it, else `None`. A stored reference holds the position its subshape has there.
    pub document: Option<Arc<BuiltModel>>,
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

/// Moves `reference` from where its subshape lies in the placed assembly `from` to where the
/// assembly `to` with the same instances has it.
fn repose(reference: &mut TopoRef, from: &BuiltModel, to: &BuiltModel) {
    let Some(by) = moved_between(&reference.name, from, to) else {
        return;
    };
    let geometry = reference.fingerprint.geometry;
    reference.fingerprint = reference.fingerprint.transformed(&by);
    if let RefSelector::Near(place) = &mut reference.selector {
        **place = place.transformed(&geometry, &by);
    }
}

/// How the part holding the subshape `name` moved from the placed assembly `from` to the assembly
/// `to` with the same instances, `None` when it stands where it was.
fn moved_between(name: &TopoName, from: &BuiltModel, to: &BuiltModel) -> Option<Isometry3<f64>> {
    let placed = |model: &'_ BuiltModel| {
        let part = model.occurrences.iter().find(|o| o.id == name.step)?;
        Some((part.placement, Arc::clone(&part.source)))
    };
    let (Some(inner), NameTag::Inserted) = (name.parents.first(), &name.tag) else {
        return None;
    };
    let ((there, from), (here, to)) = (placed(from)?, placed(to)?);
    if there == here && Arc::ptr_eq(&from, &to) {
        return None;
    }
    let inside = moved_between(inner, &from, &to).unwrap_or_else(Isometry3::identity);
    Some(here * inside * there.inverse())
}

/// Where the part holding the subshape `name` lies in `model`, inside all assemblies placed in it.
fn part_placement(name: &TopoName, model: &BuiltModel) -> Isometry3<f64> {
    let NameTag::Inserted = name.tag else {
        return Isometry3::identity();
    };
    let placed = model.occurrences.iter().find(|o| o.id == name.step);
    placed
        .zip(name.parents.first())
        .map_or_else(Isometry3::identity, |(placed, inner)| {
            placed.placement * part_placement(inner, &placed.source)
        })
}

/// The frame at `at` in `model`, `on_part` with what the geometry leaves open read from the axes
/// of the part it lies on instead of those of the model.
fn frame_in(
    model: &BuiltModel,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
    normal: FaceNormal,
    on_part: bool,
) -> Result<Isometry3<f64>, SnapError> {
    let frame = frame_at(&model.names, &model.shape, at, on, normal)?;
    let references = at.references();
    let name = (references.first().filter(|_| on_part))
        .and_then(|reference| model.names.resolve_single(reference))
        .and_then(|lies| model.names.name_of(lies));
    Ok(name.map_or(frame, |name| {
        let part = part_placement(name, model);
        part * at.frame_on_part(part.inv_mul(&frame))
    }))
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

/// `isometry` as rows, the last column the translation.
#[must_use]
pub fn location(isometry: &Isometry3<f64>) -> Location {
    let m = isometry.to_homogeneous();
    std::array::from_fn(|row| std::array::from_fn(|column| m[(row, column)]))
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

    /// `reference` into the source as an instance stores it.
    #[must_use]
    pub fn stored_reference(&self, reference: &TopoRef) -> TopoRef {
        let mut stored = reference.clone();
        if let Some(document) = &self.document {
            repose(&mut stored, &self.source, document);
        }
        stored
    }

    /// The stored `reference` where its subshape lies in the source.
    #[must_use]
    pub fn placed_reference(&self, reference: &TopoRef) -> TopoRef {
        let mut placed = reference.clone();
        if let Some(document) = &self.document {
            repose(&mut placed, document, &self.source);
        }
        placed
    }

    /// The frame at the stored `at` on the source model, placed. `on` is the face an
    /// edge, vertex or circle snap was picked from, and `normal` the normal its planar faces read.
    /// In a flexible instance it is fixed to the part `at` lies on, whatever moves that part.
    ///
    /// # Errors
    /// Returns the [`SnapError`] of geometry that is gone from the source.
    pub fn frame_at(
        &self,
        at: &SnapGeometry,
        on: Option<&TopoRef>,
        normal: FaceNormal,
    ) -> Result<Isometry3<f64>, SnapError> {
        let at = at.map(|r| self.placed_reference(r));
        let on = on.map(|r| self.placed_reference(r));
        let flexible = self.document.is_some();
        Ok(self.placement * frame_in(&self.source, &at, on.as_ref(), normal, flexible)?)
    }

    /// The turn from the frame at the stored `at` in a rigid instance to that in a flexible one,
    /// with its parts where its document has them.
    ///
    /// # Errors
    /// Returns the [`SnapError`] of geometry that is gone from the source.
    pub fn turn_when_flexible(
        &self,
        at: &SnapGeometry,
        on: Option<&TopoRef>,
        normal: FaceNormal,
    ) -> Result<UnitQuaternion<f64>, SnapError> {
        let document = self.document.as_ref().unwrap_or(&self.source);
        let frame = |flexible| frame_in(document, at, on, normal, flexible);
        Ok(frame(false)?.rotation.inverse() * frame(true)?.rotation)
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
