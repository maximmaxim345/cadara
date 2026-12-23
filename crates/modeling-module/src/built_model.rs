use crate::occurrence::Occurrence;
use crate::operation::coil::Coil;
use crate::operation::extrude::RegionSelection;
use crate::operation::hole::{held_center, Along, Hole, SketchPoints};
use crate::operation::on_cylinder::OnCylinder;
use crate::operation::pattern::Axis;
use crate::operation::sketch::{
    PlaneFrame, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane,
};
use crate::persistent_data::Step;
use crate::profile::ProfileRegion;
use crate::step_error::{AxisError, ProjectionError, StepError, StepNote, StepWarning};
use crate::topo::name::{TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use crate::walk::{axis_line, face_frame, project_edge, project_vertex, CylinderSeat};
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use std::any::Any;
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    /// The placed instances inside `shape`, each with its placement.
    pub occurrences: Vec<Occurrence>,
    pub names: NameRegistry,
    pub errors: Vec<StepError>,
    pub warnings: Vec<StepWarning>,
    /// What steps did that needs nothing done, shown as info lines in their dialogs.
    pub notes: Vec<StepNote>,
    /// Resolved world frame of every sketch step, for viewport display.
    pub sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked sketch step with its projected edges resolved and followed.
    pub sketches: Vec<(Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked reference image step, in step order.
    pub images: Vec<(Uuid, PlacedImage)>,
    /// The thread of every walked hole step with one, which `shape` doesn't show.
    pub threads: Vec<(Uuid, WallThread)>,
    /// The connected solids of the own body with their identities, oldest
    /// first. Placed instances are in `occurrences` instead.
    pub bodies: Vec<crate::body::Body>,
    /// The bodies of `shape` while a previewed draft makes `bodies` list its own instead.
    pub unpreviewed_bodies: Option<Vec<crate::body::Body>>,
    /// Where `bodies` came from, which finds a body whose id a reorder changed.
    pub origins: crate::body::Origins,
    /// What the draft step the session previews would change.
    pub preview: Option<ToolPreview>,
    /// What a viewer derived from this model, such as its mesh.
    pub derived: Derived,
}

/// How far apart, in mm, two points count as the same.
const SAME_POINT: f64 = 1e-6;

/// What a hole placed on a round edge takes its center from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundSeat {
    /// The edge, which the hole then follows.
    Edge,
    /// The sketch point whose hole has the edge as its rim.
    SketchPoint { sketch: Uuid, point: Uuid },
    /// Where the edge is now. Its name counts the sketch points of a hole, so it can't be followed.
    Place,
}

/// Data a viewer derives from a model, which a [`crate::transfer::Writer`] sends along as bytes.
pub trait Derive: Any + Send + Sync {
    fn to_bytes(&self) -> Vec<u8>;
}

/// What a viewer derived from a model once, kept with it, or the bytes it arrived as.
///
/// A clone starts empty, since a model copied to change it no longer looks like what was derived.
#[derive(Default)]
pub struct Derived(OnceLock<Kept>);

impl Clone for Derived {
    fn clone(&self) -> Self {
        Self::default()
    }
}

enum Kept {
    Made(Arc<dyn Derive>),
    Read(Arc<[u8]>),
}

impl Derived {
    pub(crate) fn read(bytes: Vec<u8>) -> Self {
        Self(OnceLock::from(Kept::Read(bytes.into())))
    }

    /// Keeps `value`, unless the model holds a derived value already.
    pub fn set(&self, value: impl Derive) {
        let _ = self.0.set(Kept::Made(Arc::new(value)));
    }

    /// The value kept, or the one `read` makes of the bytes it arrived as, `None` without one of type `T`.
    pub fn get<T: Derive + Clone>(&self, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        match self.0.get()? {
            Kept::Made(value) => (Arc::clone(value) as Arc<dyn Any + Send + Sync>)
                .downcast_ref::<T>()
                .cloned(),
            Kept::Read(bytes) => read(bytes),
        }
    }

    /// The bytes the derived value arrived as, `None` when it was derived here or nothing was.
    #[must_use]
    pub fn bytes(&self) -> Option<Arc<[u8]>> {
        match self.0.get()? {
            Kept::Made(_) => None,
            Kept::Read(bytes) => Some(Arc::clone(bytes)),
        }
    }

    pub(crate) fn to_bytes(&self) -> Option<Vec<u8>> {
        match self.0.get()? {
            Kept::Made(value) => Some(value.to_bytes()),
            Kept::Read(bytes) => Some(bytes.to_vec()),
        }
    }
}

impl std::fmt::Debug for Derived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0.get() {
            None => "Derived(none)",
            Some(Kept::Made(_)) => "Derived(made)",
            Some(Kept::Read(_)) => "Derived(read)",
        })
    }
}

/// A named model vertex or edge projected into a sketch, as the walk resolves it once the sketch stores it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelProjection {
    /// The id the sketch would store it under.
    pub id: Uuid,
    /// The [`SketchEntity::Projected`] the sketch would store.
    pub entity: SketchEntity,
    /// The fixed points it resolves to.
    pub points: Vec<(Uuid, Point2D)>,
    /// The curve of an edge, `None` for a vertex.
    pub curve: Option<SketchEntity>,
    /// Points along the vertex or edge in order, where they project and where they lie in the model.
    pub trace: Vec<(Point2D, Point3<f64>)>,
}

impl Eq for ModelProjection {}

/// Points a curved edge's trace takes along it.
const TRACE_SAMPLES: usize = 33;

impl ModelProjection {
    /// Whether `other` resolves to the same geometry, up to rounding.
    fn overlaps(&self, other: &Self) -> bool {
        const TOLERANCE: f64 = 1e-6;
        let at = |p: &Self| p.points.iter().map(|(_, at)| *at).collect::<Vec<_>>();
        let (a, b) = (at(self), at(other));
        let same = |a: &[Point2D], b: &[Point2D]| {
            a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.distance(*q) <= TOLERANCE)
        };
        let reversed: Vec<Point2D> = b.iter().rev().copied().collect();
        let radius = |p: &Self| match p.curve {
            Some(SketchEntity::Circle { radius, .. }) => radius,
            _ => 0.0,
        };
        self.curve.as_ref().map(std::mem::discriminant)
            == other.curve.as_ref().map(std::mem::discriminant)
            && (radius(self) - radius(other)).abs() <= TOLERANCE
            && (same(&a, &b)
                || (matches!(self.curve, Some(SketchEntity::Line { .. })) && same(&a, &reversed)))
    }
}

/// A reference image placed in the world.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlacedImage {
    pub image: project::AttachmentId,
    pub frame: ResolvedFrame,
    /// World corners in texture order: bottom left, bottom right, top right, top left.
    pub corners: [Point3<f64>; 4],
    /// From 0 to 1, opaque at 1.
    pub opacity: f64,
}

/// A previewed draft step's material, apart from `BuiltModel::shape` so it can show translucent.
#[derive(Debug, Clone, Default)]
pub struct ToolPreview {
    /// Solids the step adds, left out of the shape.
    pub added: Vec<Shape>,
    /// Material the step cuts out of the shape.
    pub removed: Vec<Shape>,
    /// Where the handle on the step's first number sits.
    pub handle: Option<HandleAnchor>,
    /// Where the handles on the step's other numbers sit, for the steps that place them.
    pub number_handles: Vec<(crate::number::Number, HandleAnchor)>,
    /// The thread of the holes the step cuts out of the shape.
    pub thread: Option<WallThread>,
}

/// The thread a viewer draws on the walls of a hole step, in mm.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WallThread {
    /// The diameter of the walls it is cut into.
    pub bore: f64,
    /// The outer diameter of the thread.
    pub diameter: f64,
    pub pitch: f64,
}

/// Where a previewed step's first number ends in the world, for its drag handle.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HandleAnchor {
    /// A length ends at `origin + direction * length`.
    Arrow {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    /// An angle ends at `from` turned by the angle about the axis through `origin`,
    /// or by half of it each way when `both_ways`.
    Arc {
        origin: [f64; 3],
        axis: [f64; 3],
        from: [f64; 3],
        both_ways: bool,
        /// The least and the most degrees the angle takes.
        range: [f64; 2],
    },
}

impl BuiltModel {
    /// The bodies `shape` holds, oldest first, hidden ones included.
    #[must_use]
    pub fn shape_bodies(&self) -> &[crate::body::Body] {
        self.unpreviewed_bodies.as_deref().unwrap_or(&self.bodies)
    }

    /// The body with identity `id`, also after a reorder changed its id but kept its index.
    #[must_use]
    pub fn body(&self, id: &crate::body::BodyId) -> Option<&crate::body::Body> {
        self.origins.find(&self.bodies, id, true)
    }

    /// The entries of `parts` that are the body `id`, also under ids a reorder changed.
    pub fn parts_of<'a>(
        &'a self,
        parts: &'a std::collections::BTreeSet<crate::body::PartId>,
        id: &'a crate::body::BodyId,
    ) -> impl Iterator<Item = &'a crate::body::PartId> {
        parts
            .iter()
            .filter(move |crate::body::PartId::Body(stored)| {
                stored == id
                    || stored.step == id.step
                        && self.body(stored).is_some_and(|body| body.id == *id)
            })
    }

    /// The body of the own model holding the face named `face`.
    #[must_use]
    pub fn body_of_face(&self, face: &TopoName) -> Option<&crate::body::Body> {
        self.bodies.iter().find(|body| {
            body.shape
                .faces()
                .any(|f| self.names.name_of(&Shape::from_face(&f)) == Some(face))
        })
    }

    /// A point on `axis` in this model and the direction it runs, `None` when it doesn't resolve.
    #[must_use]
    pub fn axis_line(&self, axis: &Axis) -> Option<([f64; 3], [f64; 3])> {
        let frame = |frames: &[(Uuid, ResolvedFrame)], id: &Uuid| {
            frames
                .iter()
                .find(|(f, _)| f == id)
                .map(|(_, frame)| frame.clone())
        };
        let sketch_line = |sketch: &Uuid, entity: &Uuid| {
            let (_, lines) = self
                .sketches
                .iter()
                .find(|(id, _)| id == sketch)
                .ok_or(AxisError::MissingSketch)?;
            let Some(SketchEntity::Line { start, end }) = lines
                .entities
                .iter()
                .find(|(id, _)| id == entity)
                .map(|(_, e)| e)
            else {
                return Err(AxisError::MissingLine);
            };
            let at = |point: &Uuid| {
                lines
                    .points
                    .iter()
                    .find(|(id, _)| id == point)
                    .map(|(_, p)| p.pos)
                    .ok_or(AxisError::MissingLine)
            };
            let frame = frame(&self.sketch_frames, sketch).ok_or(AxisError::MissingSketch)?;
            let lift = |p| {
                let p = frame.lift(p);
                Point3::new(p.x(), p.y(), p.z())
            };
            Ok((lift(at(start)?), lift(at(end)?)))
        };
        let (origin, direction) = axis_line(
            &axis.reference,
            &self.names,
            |id| frame(&self.datum_frames, id),
            sketch_line,
        )
        .ok()?;
        let direction = direction.normalize() * if axis.flip { -1.0 } else { 1.0 };
        Some((origin.into(), direction.into()))
    }

    /// How far the picked regions of a coil's profile reach along its axis, `None` before both are picked.
    #[must_use]
    pub fn coil_profile_length(&self, coil: &Coil) -> Option<f64> {
        let profile = coil.profile.as_ref()?;
        let (_, direction) = self.axis_line(coil.axis.as_ref()?)?;
        let direction = Vector3::from(direction);
        let (_, sketch) = self
            .sketches
            .iter()
            .find(|(id, _)| *id == profile.sketch_id)?;
        let (_, frame) = self
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == profile.sketch_id)?;
        let shown = crate::profile::shown_profile(profile.sketch_id, sketch)?;
        let regions: Vec<&ProfileRegion> = match &profile.regions {
            RegionSelection::All => shown.regions.iter().collect(),
            RegionSelection::Regions(list) => {
                list.iter().flat_map(|r| shown.covered_by(r)).collect()
            }
        };
        let (low, high) = regions
            .iter()
            .flat_map(|region| &region.outer.fragments)
            .filter_map(|(key, _)| shown.fragments.iter().find(|f| f.key == *key))
            .flat_map(|fragment| fragment.curve.points(64))
            .map(|p| {
                let lifted = frame.origin + frame.x_axis * p.x + frame.y_axis * p.y;
                lifted.coords.dot(&direction)
            })
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), along| {
                (lo.min(along), hi.max(along))
            });
        (high > low).then_some(high - low)
    }

    /// References to the named faces of the body `id`.
    #[must_use]
    pub fn body_faces(&self, id: &crate::body::BodyId) -> Vec<TopoRef> {
        self.bodies
            .iter()
            .find(|body| body.id == *id)
            .map_or_default(|body| {
                body.shape
                    .faces()
                    .filter_map(|f| self.names.reference(&Shape::from_face(&f), &body.shape))
                    .collect()
            })
    }

    /// References to the named edges bounding a face, outer and inner loops.
    #[must_use]
    pub fn face_edge_refs(&self, face: &TopoRef) -> Vec<TopoRef> {
        let Some(face) = self
            .names
            .resolve_all(face)
            .first()
            .and_then(|s| s.as_face())
        else {
            return Vec::new();
        };
        let around = self.names.neighbors(&self.shape);
        face.edges()
            .filter_map(|edge| around.reference(&Shape::from_edge(&edge)))
            .collect()
    }

    /// The named vertices and edges of the model projected into sketch
    /// `sketch`, nearest its plane first. Where several project onto the same
    /// geometry only the one nearest the plane is kept. Seams and edges that
    /// project to a point or can't be projected are left out.
    #[must_use]
    pub fn projectable(&self, sketch: Uuid) -> Vec<ModelProjection> {
        let Some((_, frame)) = self.sketch_frames.iter().find(|(id, _)| *id == sketch) else {
            return vec![];
        };
        let around = self.names.neighbors(&self.shape);
        let depth = |p: occara::geom::Point| {
            (Point3::new(p.x(), p.y(), p.z()) - frame.origin)
                .dot(&frame.normal)
                .abs()
        };
        let projected = |sub: &Shape| {
            Some(SketchEntity::Projected {
                reference: Box::new(around.reference(sub)?),
            })
        };
        let mut seen = std::collections::HashSet::new();
        let mut out: Vec<(f64, ModelProjection)> = Vec::new();
        for vertex in self.shape.vertices() {
            let sub = Shape::from_vertex(&vertex);
            if !seen.insert(sub.identity_hash()) {
                continue;
            }
            let Some(entity) = projected(&sub) else {
                continue;
            };
            let id = Uuid::new_v4();
            let point = project_vertex(&vertex, frame, id);
            let at = vertex.point();
            let world = Point3::new(at.x(), at.y(), at.z());
            out.push((
                depth(at),
                ModelProjection {
                    id,
                    entity,
                    points: vec![point],
                    curve: None,
                    trace: vec![(point.1, world)],
                },
            ));
        }
        let seams: std::collections::HashSet<u64> = self
            .shape
            .faces()
            .flat_map(|face| {
                face.edges()
                    .filter(|edge| face.is_seam(edge))
                    .map(|edge| Shape::from_edge(&edge).identity_hash())
                    .collect::<Vec<_>>()
            })
            .collect();
        for edge in self.shape.edges() {
            let sub = Shape::from_edge(&edge);
            if seams.contains(&sub.identity_hash()) || !seen.insert(sub.identity_hash()) {
                continue;
            }
            let Some(entity) = projected(&sub) else {
                continue;
            };
            let id = Uuid::new_v4();
            let Ok(Some((points, curve))) = project_edge(&edge, frame, id) else {
                continue;
            };
            let Some(middle) = edge.centroid() else {
                continue;
            };
            let trace = edge
                .sample(if edge.is_line() { 2 } else { TRACE_SAMPLES })
                .unwrap_or_default()
                .into_iter()
                .map(|p| {
                    let at = Point3::new(p.x(), p.y(), p.z());
                    (frame.project(at), at)
                })
                .collect();
            out.push((
                depth(middle),
                ModelProjection {
                    id,
                    entity,
                    points,
                    curve: Some(curve),
                    trace,
                },
            ));
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut kept: Vec<ModelProjection> = Vec::with_capacity(out.len());
        for (_, projection) in out {
            if !kept.iter().any(|k| k.overlaps(&projection)) {
                kept.push(projection);
            }
        }
        kept
    }

    /// Why `edge` cannot be projected into sketch `sketch`, `None` when it can.
    #[must_use]
    pub fn projection_error(&self, edge: &TopoRef, sketch: Uuid) -> Option<ProjectionError> {
        let (_, frame) = self.sketch_frames.iter().find(|(id, _)| *id == sketch)?;
        let edge = self.names.resolve_all(edge).first()?.as_edge()?;
        project_edge(&edge, frame, Uuid::nil()).err()
    }

    /// The straight `edge` flattened onto the plane of `frame`, for a hole's reference.
    ///
    /// # Errors
    ///
    /// The edge is gone, curved or runs straight into the plane.
    pub fn hole_edge(
        &self,
        edge: &TopoRef,
        frame: &ResolvedFrame,
    ) -> Result<crate::operation::hole::EdgeLine, crate::step_error::HoleError> {
        crate::walk::edge_line(&self.names, edge, frame)
    }

    /// Where the first hole of `hole` drills in the plane of `frame`: at the center of the round
    /// edge it follows while there is one, held by its reference edges. `None` once one of those
    /// is gone. `steps` are the steps of the model.
    #[must_use]
    pub fn hole_center(
        &self,
        hole: &Hole,
        frame: &ResolvedFrame,
        steps: &[Step],
    ) -> Option<Point2D> {
        let placed = *hole.centers.first()?;
        let at = crate::walk::followed_center(&self.names, hole, frame, steps)
            .ok()
            .flatten()
            .unwrap_or(placed);
        let lines: Option<Vec<_>> = hole
            .references
            .iter()
            .map(|r| self.hole_edge(&r.edge, frame).ok())
            .collect();
        held_center(at, &hole.references, &lines?).ok()
    }

    /// What a pocket of `hole` lines its first flat up with, in the plane it lies in: the longest
    /// straight edge of its face. `None` off a face and for a face without
    /// one. `steps` are the steps of the model.
    pub(crate) fn pocket_along(&self, hole: &Hole, steps: &[Step]) -> Option<Along> {
        let face = crate::walk::face_under(hole, steps)?;
        let frame = match (&hole.points, &hole.plane) {
            (Some(points), _) => {
                let (_, frame) = self
                    .sketch_frames
                    .iter()
                    .find(|(id, _)| *id == points.sketch)?;
                frame.clone()
            }
            (None, SketchPlane::Face { frame_hint, .. }) => self.face_frame(face, frame_hint)?,
            (None, _) => return None,
        };
        let (edge, direction) = crate::walk::longest_edge(&self.names, face, &frame)?;
        let edge = self.names.reference(&Shape::from_edge(&edge), &self.shape);
        Some(Along { direction, edge })
    }

    /// The place of a hole on the cylindrical `face` at `at`, held from the end nearer to it,
    /// `None` on another face.
    #[must_use]
    pub fn place_on_cylinder(&self, face: &TopoRef, at: [f64; 3]) -> Option<OnCylinder> {
        crate::walk::place_on_cylinder(&self.names, &self.shape, face, at.into())
    }

    /// Where `placed` lies on the model.
    ///
    /// # Errors
    ///
    /// Its face is gone or no cylinder any more.
    pub fn cylinder_seat(
        &self,
        placed: &OnCylinder,
    ) -> Result<CylinderSeat, crate::step_error::HoleError> {
        CylinderSeat::resolve(&self.names, placed)
    }

    /// The flat face a circular edge bounds, with the circle's center.
    #[must_use]
    pub fn circle_seat(&self, edge: &TopoRef) -> Option<(TopoRef, [f64; 3])> {
        let edge = self.names.resolve_single(edge)?;
        let center = edge.as_edge()?.circle_axis()?.location();
        let id = edge.identity_hash();
        let around = self.names.neighbors(&self.shape);
        let face = self.shape.faces().find(|face| {
            face.surface().as_plane().is_some()
                && face
                    .edges()
                    .any(|e| Shape::from_edge(&e).identity_hash() == id)
        })?;
        let face = around.reference(&Shape::from_face(&face))?;
        Some((face, [center.x(), center.y(), center.z()]))
    }

    /// What a hole on the flat `face` placed at the center of the round `edge` takes that center
    /// from, with `steps` the steps of the model.
    #[must_use]
    pub fn round_seat(&self, edge: &TopoRef, face: &TopoRef, steps: &[Step]) -> RoundSeat {
        let Some(points) = crate::walk::drilled_points(&edge.name, steps) else {
            return RoundSeat::Edge;
        };
        self.drilled_point(edge, face, points)
            .map_or(RoundSeat::Place, |point| RoundSeat::SketchPoint {
                sketch: points.sketch,
                point,
            })
    }

    /// The one of `points` at the center of the round `edge`, if a hole there drills into `face`.
    fn drilled_point(&self, edge: &TopoRef, face: &TopoRef, points: &SketchPoints) -> Option<Uuid> {
        let edge = self.names.resolve_single(edge)?.as_edge()?;
        let center = crate::walk::point3(&edge.circle_axis()?.location());
        let of_sketch = |id: &Uuid| *id == points.sketch;
        let (_, sketch) = self.sketches.iter().find(|(id, _)| of_sketch(id))?;
        let (_, frame) = self.sketch_frames.iter().find(|(id, _)| of_sketch(id))?;
        let out = if crate::walk::plane_turned(&self.names, &sketch.plane, frame) {
            -frame.normal
        } else {
            frame.normal
        };
        if out.dot(&crate::walk::outward(&self.names, face, &center)?) <= 0.0 {
            return None;
        }
        let at_center =
            |at: Point2D| (crate::walk::point3(&frame.lift(at)) - center).norm() < SAME_POINT;
        sketch
            .points
            .iter()
            .find(|(id, point)| points.points.contains(id) && at_center(point.pos))
            .map(|(id, _)| *id)
    }

    /// The sketch frame on a planar face, as a face sketch plane resolves it.
    #[must_use]
    pub fn face_frame(&self, reference: &TopoRef, hint: &PlaneFrame) -> Option<ResolvedFrame> {
        face_frame(&self.names, reference, hint)
    }

    /// Semantic references to the boundary edges of the given faces, without the smooth ones of a face that has sharp ones.
    #[must_use]
    pub fn face_boundary_edges(&self, faces: &[crate::topo::name::Fingerprint]) -> Vec<TopoRef> {
        let around = self.names.neighbors(&self.shape);
        let smooth: std::collections::HashSet<u64> = self
            .shape
            .smooth_edges()
            .iter()
            .map(Shape::identity_hash)
            .collect();
        let mut refs: Vec<TopoRef> = Vec::new();
        for face in self.shape.faces() {
            let sub = Shape::from_face(&face);
            if !self
                .names
                .live_of(&sub)
                .is_some_and(|(_, fingerprint)| faces.contains(&fingerprint))
            {
                continue;
            }
            let edges: Vec<_> = sub.edges().filter(|e| !face.is_seam(e)).collect();
            let sharp: Vec<_> = edges
                .iter()
                .filter(|e| !smooth.contains(&Shape::from_edge(e).identity_hash()))
                .collect();
            let edges = if sharp.is_empty() {
                edges.iter().collect()
            } else {
                sharp
            };
            for edge in edges {
                let Some(reference) = around.reference(&Shape::from_edge(edge)) else {
                    continue;
                };
                if refs.iter().all(|r| r.fingerprint != reference.fingerprint) {
                    refs.push(reference);
                }
            }
        }
        refs
    }

    /// A semantic reference to one face made by `step`, `None` when none is left.
    #[must_use]
    pub fn face_of_step(&self, step: Uuid) -> Option<TopoRef> {
        let sub = self
            .shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .find(|sub| self.names.name_of(sub).is_some_and(|n| n.step == step))?;
        self.names.reference(&sub, &self.shape)
    }

    /// The own body holding faces `steps` named.
    #[must_use]
    pub fn body_of_steps(&self, steps: &[Uuid]) -> Option<&Shape> {
        self.bodies.iter().map(|b| &b.shape).find(|shape| {
            shape.faces().any(|face| {
                self.names
                    .name_of(&Shape::from_face(&face))
                    .is_some_and(|n| steps.contains(&n.step))
            })
        })
    }

    /// Bounding box of the faces `steps` named, `None` when they named none.
    #[must_use]
    pub fn steps_bounds(&self, steps: &[Uuid]) -> Option<([f64; 3], [f64; 3])> {
        self.shape
            .faces()
            .map(|face| Shape::from_face(&face))
            .filter(|sub| {
                self.names
                    .name_of(sub)
                    .is_some_and(|n| steps.contains(&n.step))
            })
            .filter_map(|sub| sub.bounding_box())
            .reduce(|(min, max), (lo, hi)| {
                (
                    std::array::from_fn(|i| min[i].min(lo[i])),
                    std::array::from_fn(|i| max[i].max(hi[i])),
                )
            })
    }
}
