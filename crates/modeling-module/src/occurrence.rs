//! Placed instances: the source model in its own frame, and where it sits.

use crate::persistent_data::BuiltModel;
use crate::placement::Placement;
use crate::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::{Fingerprint, NameTag, TopoName, TopoRef};
use crate::topo::registry::{LiveSubshape, NameRegistry};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Shape, ShapeHistory};
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};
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

/// A source model moved into place, with every named face and edge registered under the instance.
#[derive(Debug)]
pub struct Placed {
    pub shape: Shape,
    pub names: NameRegistry,
}

/// Where each instance of one source was placed last, which spares placing it again while it stays.
#[derive(Debug, Default)]
pub(crate) struct Placements(Mutex<HashMap<Uuid, KeptPlaced>>);

/// A placed model with the [`Occurrence::placement_bits`] it was placed by.
type KeptPlaced = ([u64; 7], Arc<Placed>);

/// The names of a model, those of a model placing others joined once something reads them.
#[derive(Debug, Clone, Default)]
pub struct ModelNames {
    names: OnceLock<NameRegistry>,
    placed: Vec<Arc<Placed>>,
}

impl ModelNames {
    /// The names of `placed` in one registry, as merging them one after another gives.
    #[must_use]
    pub const fn joining(placed: Vec<Arc<Placed>>) -> Self {
        Self {
            names: OnceLock::new(),
            placed,
        }
    }

    /// The names that hold every subshape `name` or a name of the same step stands for, those of
    /// one instance while nothing joined all of them.
    #[must_use]
    pub fn around(&self, name: &TopoName) -> &NameRegistry {
        if self.names.get().is_none() {
            let step = |placed: &Placed| Some(placed.names.entries().first()?.0.step);
            if let Some(placed) = self.placed.iter().find(|p| step(p) == Some(name.step)) {
                return &placed.names;
            }
        }
        self
    }
}

impl From<NameRegistry> for ModelNames {
    fn from(names: NameRegistry) -> Self {
        Self {
            names: names.into(),
            placed: Vec::new(),
        }
    }
}

impl Deref for ModelNames {
    type Target = NameRegistry;

    fn deref(&self) -> &NameRegistry {
        self.names.get_or_init(|| {
            NameRegistry::from_entries(
                self.placed
                    .iter()
                    .flat_map(|placed| placed.names.entries().iter().cloned())
                    .collect(),
            )
        })
    }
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

    /// The source model moved into place, sharing its geometry and triangulation,
    /// with every named face and edge registered under the instance with its
    /// fingerprint moved along. `None` when the kernel fails. The same one as last
    /// time while the instance neither moved nor changed.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the lock of the source's placements.
    #[must_use]
    pub fn placed(&self) -> Option<Arc<Placed>> {
        let bits = self.placement_bits();
        let kept = || {
            self.source
                .derived
                .placements
                .0
                .lock()
                .expect("no code panics while holding the lock of the placements")
        };
        if let Some((_, placed)) = kept().get(&self.id).filter(|(at, _)| *at == bits) {
            return Some(Arc::clone(placed));
        }
        let placed = Arc::new(self.place()?);
        let mut kept = kept();
        if kept.insert(self.id, (bits, Arc::clone(&placed))).is_none() {
            // One only this holds belongs to an instance no model shows any more.
            kept.retain(|_, (_, placed)| Arc::strong_count(placed) > 1);
        }
        drop(kept);
        Some(placed)
    }

    /// The bits of the numbers of [`Self::placement`], equal only for one and the same place.
    #[must_use]
    pub fn placement_bits(&self) -> [u64; 7] {
        let (position, rotation) = (&self.placement.translation, &self.placement.rotation);
        let numbers = position.vector.iter().chain(rotation.coords.iter());
        let mut bits = [0; 7];
        for (bits, number) in bits.iter_mut().zip(numbers) {
            *bits = number.to_bits();
        }
        bits
    }

    fn place(&self) -> Option<Placed> {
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
        Some(Placed { shape, names })
    }
}
