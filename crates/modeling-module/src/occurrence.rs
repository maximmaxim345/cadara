//! Placed instances: the source model in its own frame, and where it sits.

use crate::body::FileColor;
use crate::model_names::ModelNames;
use crate::persistent_data::BuiltModel;
use crate::placement::Placement;
use crate::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::{NameTag, RefSelector, TopoName, TopoRef};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Compound, Shape};
use occara::step::Location;
use project::DataId;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::sync::{Arc, Mutex, Weak};
use uuid::Uuid;

/// One placed instance: its model in the source's frame, placed by `placement`.
#[derive(Debug, Clone)]
pub struct Occurrence {
    /// The instance that placed it.
    pub id: Uuid,
    /// The part or assembly `source` was built from.
    pub data: DataId,
    pub source: Arc<BuiltModel>,
    /// `source` without what is hidden inside it, `None` while all of it shows. Read it with
    /// [`Self::shown_source`].
    pub drawn: Option<Arc<BuiltModel>>,
    pub placement: Isometry3<f64>,
    pub grounded: bool,
    /// Whether the shape of the model placing it holds it, false while hidden or when the kernel can't place it.
    pub shown: bool,
    /// Color an imported file gives this placement, over the colors of all it places.
    pub file_color: Option<FileColor>,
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
    /// The pattern that made it.
    pub pattern: Uuid,
    /// What that pattern copied, a copy itself where one pattern repeats another.
    pub from: Uuid,
}

/// What a model places, itself or through the assemblies it places.
#[derive(Debug, Clone)]
pub struct Leaf<'a> {
    /// The occurrences from the one the model places down to its own.
    pub path: Vec<&'a Occurrence>,
    /// From the frame of its source to the model's.
    pub placement: Isometry3<f64>,
    /// Whether every occurrence of the path is shown.
    pub shown: bool,
}

impl<'a> Leaf<'a> {
    /// The occurrence placing it in the innermost assembly.
    ///
    /// # Panics
    /// Panics when the path is empty, which nothing that makes one gives.
    #[must_use]
    pub fn occurrence(&self) -> &'a Occurrence {
        self.path
            .last()
            .expect("a leaf has the occurrence placing it")
    }

    /// The occurrence holding its source where the model places it.
    #[must_use]
    pub fn in_model(&self) -> Occurrence {
        Occurrence {
            placement: self.placement,
            shown: self.shown,
            ..self.occurrence().clone()
        }
    }

    /// The ids of the instances from the model down to it.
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

/// How the part holding the subshape `name` moved from the placed assembly `from` to `to`.
///
/// Also inside assemblies placed in them. `None` when it stands where it was, lies in no placed
/// part or is gone.
#[must_use]
pub fn moved_between(
    name: &TopoName,
    from: &BuiltModel,
    to: &BuiltModel,
) -> Option<Isometry3<f64>> {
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

/// `isometry` as rows, the last column the translation.
#[must_use]
pub fn location(isometry: &Isometry3<f64>) -> Location {
    let m = isometry.to_homogeneous();
    std::array::from_fn(|row| std::array::from_fn(|column| m[(row, column)]))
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

/// An assembly, the paths hidden inside it and the model without them, none of them kept alive.
type Hidden = (Weak<BuiltModel>, Vec<Vec<Uuid>>, Weak<BuiltModel>);

static HIDDEN: Mutex<Vec<Hidden>> = Mutex::new(Vec::new());

fn hidden() -> std::sync::MutexGuard<'static, Vec<Hidden>> {
    HIDDEN
        .lock()
        .expect("no code panics while holding the models with hidden parts")
}

/// The model [`without`] made of `source` and `paths` before, while something still shows it.
fn kept_without(source: &Arc<BuiltModel>, paths: &[Vec<Uuid>]) -> Option<Arc<BuiltModel>> {
    let mut hidden = hidden();
    hidden.retain(|(source, _, drawn)| source.strong_count() > 0 && drawn.strong_count() > 0);
    // A `Weak` keeps the address from being reused.
    hidden
        .iter()
        .find(|(model, hid, _)| std::ptr::eq(model.as_ptr(), Arc::as_ptr(source)) && hid == paths)
        .and_then(|(_, _, drawn)| drawn.upgrade())
}

/// `source` with what the instances of each of `paths` place left out of its shape and names, the
/// same model while it is shown. `None` when no path leads to a part of it.
fn without(source: &Arc<BuiltModel>, paths: &[Vec<Uuid>]) -> Option<Arc<BuiltModel>> {
    if let Some(kept) = kept_without(source, paths) {
        return Some(kept);
    }
    let mut occurrences = source.occurrences.clone();
    let mut found = false;
    for occurrence in &mut occurrences {
        let (own, below): (Vec<_>, Vec<_>) = paths
            .iter()
            .filter_map(|path| path.split_first())
            .filter(|(id, _)| **id == occurrence.id)
            .map(|(_, below)| below.to_vec())
            .partition(Vec::is_empty);
        occurrence.shown &= own.is_empty();
        occurrence.hide_inside(&below);
        found |= !own.is_empty() || occurrence.drawn.is_some();
    }
    if !found {
        return None;
    }
    let mut shape = Compound::builder();
    let mut placed = Vec::new();
    for occurrence in occurrences.iter().filter(|occurrence| occurrence.shown) {
        // What the kernel can't move was left out of the source already.
        if let Some(moved) = occurrence.placed_shape() {
            shape.add(&moved);
            placed.push((occurrence.clone(), moved));
        }
    }
    let drawn = Arc::new(BuiltModel {
        shape: shape.build(),
        occurrences,
        names: ModelNames::placed(placed),
        ..(**source).clone()
    });
    hidden().push((
        Arc::downgrade(source),
        paths.to_vec(),
        Arc::downgrade(&drawn),
    ));
    Some(drawn)
}

/// `shape` where `placement` puts it, sharing its geometry and triangulation, `None` when the kernel fails.
#[must_use]
pub fn placed_shape(shape: &Shape, placement: &Isometry3<f64>) -> Option<Shape> {
    let mut placed = shape.clone();
    for transformation in kernel_steps(placement) {
        placed = placed.moved_op(&transformation).shape().ok()?;
    }
    Some(placed)
}

impl Occurrence {
    /// Leaves out what `paths` lead to, each the instances from one its source places down to the
    /// hidden one. A path to something gone hides nothing.
    pub fn hide_inside(&mut self, paths: &[Vec<Uuid>]) {
        self.drawn = if paths.is_empty() {
            None
        } else {
            without(&self.source, paths)
        };
    }

    /// Its source as it shows, without what is hidden inside it.
    ///
    /// The shape to draw, measure and export. Names and snaps read `source`, so a joint holds on
    /// to a hidden part.
    #[must_use]
    pub fn shown_source(&self) -> &Arc<BuiltModel> {
        self.drawn.as_ref().unwrap_or(&self.source)
    }

    /// The parts it places, itself when its source is one, hidden ones included, each assembly's
    /// in the order it places them.
    #[must_use]
    pub fn leaves(&self) -> Vec<Leaf<'_>> {
        let source = self.shown_source();
        if source.occurrences.is_empty() {
            return vec![Leaf {
                path: vec![self],
                placement: self.placement,
                shown: self.shown,
            }];
        }
        let mut leaves = source.leaves();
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

    /// The shown source's shape moved into place, sharing its geometry and triangulation, `None` when the kernel fails.
    #[must_use]
    pub fn placed_shape(&self) -> Option<Shape> {
        placed_shape(&self.shown_source().shape, &self.placement)
    }
}
