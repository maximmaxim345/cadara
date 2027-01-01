use crate::assembly_fault::AssemblyFault;
use crate::body::Marked;
use crate::holes::ModelHoles;
use crate::inputs::ProjectInputs;
use crate::model_names::ModelNames;
use crate::occurrence::{Leaf, Occurrence};
use crate::operation::coil::Coil;
use crate::operation::datum_axis::WorldLine;
use crate::operation::draft::DraftFaces;
use crate::operation::extrude::RegionSelection;
use crate::operation::hole::{Along, Hole, SketchPoints};
use crate::operation::move_body::AlignPick;
use crate::operation::on_cylinder::OnCylinder;
use crate::operation::open_chain::OpenChain;
use crate::operation::pattern::{Axis, AxisRef, WorldAxis};
use crate::operation::point::PointRef;
use crate::operation::sketch::{
    oval_start_id, projected_axis_id, PlaneFrame, Point2D, ResolvedFrame, Sketch, SketchEntity,
    SketchPlane,
};
use crate::operation::sweep::CurveChain;
use crate::operation::thread_step::{RoundWall, MIN_COVER};
use crate::persistent_data::Step;
use crate::profile::{ProfileRegion, RegionLookup};
use crate::snap::{FaceNormal, SnapGeometry};
use crate::step_error::{
    AxisError, LeftOut, LostPick, PointError, ProjectionError, StepError, StepNote, StepWarning,
};
use crate::topo::name::{GeometryKey, LidPart, TopoName, TopoRef};
use crate::topo::registry::{LiveSubshape, Neighbors, Surroundings};
use crate::walk::{
    axis_line, face_frame, face_normal_line, point_at, project_edge, project_vertex, ChainEdges,
    CylinderSeat,
};
use nalgebra::{Point3, Vector3};
use occara::geom::Point;
use occara::shape::{Edge, Face, Shape, Vertex};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use uuid::Uuid;

/// Two bodies the snap of a lid locks into each other.
#[derive(Debug, Clone)]
pub struct Snapped {
    /// The lid and its box.
    pub bodies: [Shape; 2],
    /// The ridges and the grooves, each by its place among the faces of its body.
    pub faces: [Vec<usize>; 2],
}

/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    /// The placed instances inside `shape`, each with its placement.
    pub occurrences: Vec<Occurrence>,
    pub names: ModelNames,
    pub errors: Vec<StepError>,
    pub warnings: Vec<StepWarning>,
    /// What steps did that needs nothing done, shown as info lines in their dialogs.
    pub notes: Vec<StepNote>,
    /// The picks steps found nothing for, which a new pick takes the place of.
    pub lost_picks: Vec<LostPick>,
    /// What Import steps left out of their files.
    pub left_out: Vec<LeftOut>,
    /// What fails in the assembly this is the model of, empty for a part.
    pub faults: Vec<AssemblyFault>,
    /// The side each To next extrude landed on, for its dialog.
    pub next_sides: Vec<NextSide>,
    /// Resolved world frame of every sketch step, for viewport display.
    pub sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked sketch step with its projected edges resolved and followed.
    pub sketches: Vec<(Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every gear with teeth outside a body still has, in step order.
    pub gears: Vec<crate::operation::gear::BuiltGear>,
    /// Points on the datum planes made through some or along a cylinder and on the datum axes,
    /// which a view draws them out to.
    pub datum_reach: Vec<(Uuid, Vec<Point3<f64>>)>,
    /// The line of every datum axis step.
    pub datum_axes: Vec<(Uuid, WorldLine)>,
    /// Where every datum point step lies.
    pub datum_points: Vec<(Uuid, Point3<f64>)>,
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
    /// Its holes, for copies of a part to fill.
    pub holes: ModelHoles,
    /// The boxes around it.
    pub bounds: ModelBounds,
    /// What a viewer derived from this model, such as its mesh.
    pub derived: Derived,
    /// What picks look up in `shape`, made on first use.
    pub lookups: Lookups,
}

impl BuiltModel {
    /// Whether nothing failed, warned or was left out in it and all it places, looked up once.
    #[must_use]
    pub fn is_flawless(&self) -> bool {
        *self.derived.flawless.get_or_init(|| {
            self.errors.is_empty()
                && self.warnings.is_empty()
                && self.left_out.is_empty()
                && self.faults.is_empty()
                && (self.occurrences.iter()).all(|placed| placed.source.is_flawless())
        })
    }
}

/// The side of the profile a To next extrude landed on, in a build where all its profiles run
/// the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextSide {
    pub step: Uuid,
    /// Whether it ran against the profile normal.
    pub backward: bool,
    /// Why it ran the other way than its extent looks first, `None` when it didn't.
    pub turned: Option<Turned>,
}

/// Why a To next extrude runs the other way than its extent looks first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Turned {
    /// The profile meets no body that way.
    NoBody,
    /// Part of the profile misses the body that way, while all of it meets it the other way.
    PartMisses,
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

/// The boxes around a model, each measured once. Only one may use its triangles.
///
/// A clone measures anew, since a model copied to change it may have another shape.
#[derive(Debug, Default)]
pub struct ModelBounds {
    mesh_aware: OnceLock<Option<([f64; 3], [f64; 3])>>,
    exact: OnceLock<Option<([f64; 3], [f64; 3])>>,
}

impl Clone for ModelBounds {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// Data a viewer derives from a model, which a [`crate::transfer::Writer`] sends along as bytes.
pub trait Derive: Any + Send + Sync {
    fn to_bytes(&self) -> Vec<u8>;

    /// About how many bytes it takes in memory.
    fn size(&self) -> usize;
}

/// What a viewer derived from a model once, kept with it, or the bytes it arrived as, and the box
/// around the model.
///
/// A clone starts empty, since a model copied to change it no longer looks like what was derived.
#[derive(Default)]
pub struct Derived {
    viewed: Mutex<Option<Kept>>,
    enclosing_box: OnceLock<Option<([f64; 3], [f64; 3])>>,
    flawless: OnceLock<bool>,
}

impl Clone for Derived {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Clone)]
enum Kept {
    Made(Arc<dyn Derive>),
    Read(Arc<[u8]>),
}

impl Derived {
    pub(crate) fn read(bytes: Vec<u8>) -> Self {
        Self {
            viewed: Mutex::new(Some(Kept::Read(bytes.into()))),
            ..Self::default()
        }
    }

    /// Keeps the bytes of a derived value sent, unless the model holds one already.
    pub(crate) fn fill(&self, bytes: &[u8]) {
        self.lock().get_or_insert_with(|| Kept::Read(bytes.into()));
    }

    /// Keeps `value`, unless the model holds a derived value already.
    pub fn set(&self, value: impl Derive) {
        self.lock()
            .get_or_insert_with(|| Kept::Made(Arc::new(value)));
    }

    /// Whether the model holds no derived value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().is_none()
    }

    /// The value kept, or the one `read` makes of the bytes it arrived as, `None` without one of type `T`.
    pub fn get<T: Derive + Clone>(&self, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        match self.kept()? {
            Kept::Made(value) => (value as Arc<dyn Any + Send + Sync>)
                .downcast_ref::<T>()
                .cloned(),
            Kept::Read(bytes) => read(&bytes),
        }
    }

    /// The bytes the derived value arrived as, `None` when it was derived here or nothing was.
    #[must_use]
    pub fn bytes(&self) -> Option<Arc<[u8]>> {
        match self.kept()? {
            Kept::Made(_) => None,
            Kept::Read(bytes) => Some(bytes),
        }
    }

    pub(crate) fn to_bytes(&self) -> Option<Vec<u8>> {
        match self.kept()? {
            Kept::Made(value) => Some(value.to_bytes()),
            Kept::Read(bytes) => Some(bytes.to_vec()),
        }
    }

    fn kept(&self) -> Option<Kept> {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Kept>> {
        self.viewed
            .lock()
            .expect("no code panics while holding a derived value")
    }
}

impl std::fmt::Debug for Derived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(texts::untranslated(match self.kept() {
            None => "Derived(none)",
            Some(Kept::Made(_)) => "Derived(made)",
            Some(Kept::Read(_)) => "Derived(read)",
        }))
    }
}

/// Tables of a model's faces, edges and corners, which picks read, each made once.
///
/// A clone starts empty, since a model copied to change it has another shape.
#[derive(Default)]
pub struct Lookups {
    surroundings: OnceLock<Arc<Surroundings>>,
    edges: OnceLock<ChainEdges>,
}

impl Clone for Lookups {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Lookups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lookups").finish_non_exhaustive()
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
        // Where along the same ellipse an edge starts makes no other geometry.
        let at = |p: &Self| -> Vec<Point2D> {
            let start = oval_start_id(projected_axis_id(p.id));
            let points = p.points.iter().filter(|(id, _)| *id != start);
            points.map(|(_, at)| *at).collect()
        };
        let (a, b) = (at(self), at(other));
        let same = |a: &[Point2D], b: &[Point2D]| {
            a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.distance(*q) <= TOLERANCE)
        };
        let reversed: Vec<Point2D> = b.iter().rev().copied().collect();
        let radius = |p: &Self| {
            let curve = p.curve.as_ref();
            curve.and_then(SketchEntity::saved_radius).unwrap_or(0.0)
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
    /// The way the From of an Align looked before the step moved its body.
    pub align_from: Option<[f64; 3]>,
    /// The thread of the holes the step cuts out of the shape.
    pub thread: Option<WallThread>,
    /// The end of its path a sweep's part runs from unless flipped, `None` on a closed path
    /// that starts at a drawn profile.
    pub path_start: Option<crate::operation::sweep::PathEnd>,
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

impl WallThread {
    /// The thread on a wall `width` wide, larger or smaller with it when a Scale changed the wall.
    #[must_use]
    pub fn on_wall(&self, width: f64) -> Self {
        let size = width / self.bore;
        if (size - 1.0).abs() < 1e-6 {
            return *self;
        }
        Self {
            bore: width,
            diameter: self.diameter * size,
            pitch: self.pitch * size,
        }
    }
}

/// Where a previewed step's first number ends in the world, for its drag handle.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
    /// The number ends on a path through these points, each with the value there, least first.
    Path(Vec<(f64, [f64; 3])>),
}

/// What `list` holds for the step `id`.
fn of_step<T: Copy>(list: &[(Uuid, T)], id: &Uuid) -> Option<T> {
    list.iter().find(|(step, _)| step == id).map(|(_, of)| *of)
}

impl BuiltModel {
    /// The side the To next extrude `step` landed on, `None` for any other step, one that failed
    /// and one whose faces run different ways.
    #[must_use]
    pub fn next_side(&self, step: Uuid) -> Option<NextSide> {
        self.next_sides
            .iter()
            .find(|side| side.step == step)
            .copied()
    }

    /// [`Shape::enclosing_box`] of the model, found once.
    #[must_use]
    pub fn enclosing_box(&self) -> Option<([f64; 3], [f64; 3])> {
        *self
            .derived
            .enclosing_box
            .get_or_init(|| self.shape.enclosing_box())
    }

    /// [`Shape::bounding_box`] of the model, found once. The box can include mesh padding.
    /// Use [`Self::bounds`] to measure the shape independently of its triangles.
    #[must_use]
    pub fn bounding_box(&self) -> Option<([f64; 3], [f64; 3])> {
        *self
            .bounds
            .mesh_aware
            .get_or_init(|| self.shape.bounding_box())
    }

    /// The bodies `shape` holds, oldest first, hidden ones included.
    #[must_use]
    pub fn shape_bodies(&self) -> &[crate::body::Body] {
        self.unpreviewed_bodies.as_deref().unwrap_or(&self.bodies)
    }

    /// The parts an assembly places at any depth, hidden ones included, see [`Occurrence::leaves`].
    #[must_use]
    pub fn leaves(&self) -> Vec<Leaf<'_>> {
        self.occurrences
            .iter()
            .flat_map(Occurrence::leaves)
            .collect()
    }

    /// What the instances of `path` place, each inside the one before it: a part or an assembly,
    /// hidden or not, `None` for an empty path and once one of them is gone.
    #[must_use]
    pub fn placed_at(&self, path: &[Uuid]) -> Option<Leaf<'_>> {
        let mut placed: Option<Leaf<'_>> = None;
        for id in path {
            let occurrences = placed.as_ref().map_or(&self.occurrences, |p| {
                &p.occurrence().shown_source().occurrences
            });
            let occurrence = occurrences.iter().find(|o| o.id == *id)?;
            placed = Some(match placed {
                None => Leaf {
                    path: vec![occurrence],
                    placement: occurrence.placement,
                    shown: occurrence.shown,
                },
                Some(mut within) => {
                    within.path.push(occurrence);
                    within.placement *= occurrence.placement;
                    within.shown &= occurrence.shown;
                    within
                }
            });
        }
        placed
    }

    /// How many bodies its mesh and materials number: those of [`Self::shape_bodies`], or those
    /// of each of [`Self::leaves`] one part after another, so hiding one renumbers none.
    #[must_use]
    pub fn body_count(&self) -> usize {
        if self.occurrences.is_empty() {
            return self.shape_bodies().len();
        }
        let placed = self.occurrences.iter();
        placed.map(|placed| placed.source.body_count()).sum()
    }

    /// The number of the body each solid of `shape` is, counted as [`Self::body_count`] does,
    /// `None` for a solid that is no body.
    #[must_use]
    pub fn solid_bodies(&self) -> Vec<Option<usize>> {
        if self.occurrences.is_empty() {
            let numbers: HashMap<u64, usize> = self
                .shape_bodies()
                .iter()
                .enumerate()
                .map(|(number, body)| (body.shape.identity_hash(), number))
                .collect();
            let solids = self.shape.solids();
            return solids
                .iter()
                .map(|solid| numbers.get(&solid.identity_hash()).copied())
                .collect();
        }
        let mut solids = Vec::new();
        let mut first = 0;
        for placed in &self.occurrences {
            // The shape holds what it shows one after another, moving a shape keeps its solids.
            if placed.shown {
                let bodies = placed.shown_source().solid_bodies();
                solids.extend(bodies.into_iter().map(|body| Some(first + body?)));
            }
            first += placed.source.body_count();
        }
        solids
    }

    /// The body with identity `id`, also after a reorder changed its id but kept its index, or
    /// its profile was redrawn or picked again.
    #[must_use]
    pub fn body(&self, id: &crate::body::BodyId) -> Option<&crate::body::Body> {
        self.origins.find(&self.bodies, id, true)
    }

    /// The id the body stored as `id` has in this model, like [`Self::body`], also of another body
    /// of the part this model holds one body of.
    #[must_use]
    pub fn current_id(&self, id: &crate::body::BodyId) -> Option<&crate::body::BodyId> {
        self.origins.current(&self.bodies, id)
    }

    /// The body `id` was cut from or copied from by the step that made it, also one gone since.
    #[must_use]
    pub fn came_from(&self, id: &crate::body::BodyId) -> Option<&crate::body::BodyId> {
        self.origins.came_from(id)
    }

    /// The body `id` descends from by [`Self::came_from`], itself when no step made it of another.
    #[must_use]
    pub fn first_of<'a>(&'a self, id: &'a crate::body::BodyId) -> &'a crate::body::BodyId {
        let mut seen = vec![id];
        while let Some(from) = self.came_from(seen[seen.len() - 1]) {
            if seen.contains(&from) {
                break;
            }
            seen.push(from);
        }
        seen[seen.len() - 1]
    }

    /// The body a step holding `marks` picked as `id`.
    #[must_use]
    pub fn picked_body(
        &self,
        id: &crate::body::BodyId,
        marks: &[crate::body::PieceMark],
    ) -> Option<&crate::body::Body> {
        self.marked_body(id, marks).or_else(|| self.body(id))
    }

    /// The one piece the mark of `id` in `marks` is on, `None` when it doesn't tell.
    #[must_use]
    pub fn marked_body(
        &self,
        id: &crate::body::BodyId,
        marks: &[crate::body::PieceMark],
    ) -> Option<&crate::body::Body> {
        if marks.is_empty() {
            return None;
        }
        match self.origins.pieces(self.shape_bodies()).marked(id, marks) {
            Marked::On(piece) => self.body(&piece.id),
            Marked::ById | Marked::Unclear => None,
        }
    }

    /// What tells the body `id` from the other pieces of the body it was cut from, `None` for a
    /// whole body.
    #[must_use]
    pub fn piece_mark(&self, id: &crate::body::BodyId) -> Option<crate::body::PieceMark> {
        self.origins.pieces(self.shape_bodies()).mark(id)
    }

    /// The entries of `parts` that are the body `id`, also under ids it no longer has.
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

    /// The bodies that snap together, each lid with its box, also those of placed parts.
    #[must_use]
    pub fn snapped(&self) -> Vec<Snapped> {
        let locking = |body: &crate::body::Body| -> Vec<(usize, Uuid, LidPart)> {
            if !body.faces.iter().any(|face| face.snap().is_some()) {
                return Vec::new();
            }
            let faces = body.shape.faces().enumerate();
            faces
                .filter_map(|(at, face)| {
                    let (step, part) = self.names.name_of(&Shape::from_face(&face))?.snap()?;
                    Some((at, step, part))
                })
                .collect()
        };
        let bodies = self.shape_bodies().iter();
        let locking: Vec<_> = bodies.map(|body| (&body.shape, locking(body))).collect();
        let mut snapped = Vec::new();
        for (lid, ridges) in &locking {
            for (boxed, grooves) in &locking {
                let held = ridges.iter().filter(|(_, step, part)| {
                    let into = |(_, other, groove): &(_, _, _)| {
                        other == step && matches!(groove, LidPart::Groove(_))
                    };
                    matches!(part, LidPart::Ridge(_)) && grooves.iter().any(into)
                });
                let held: Vec<_> = held.collect();
                if held.is_empty() || lid.is_same(boxed) {
                    continue;
                }
                let steps: HashSet<Uuid> = held.iter().map(|(_, step, _)| *step).collect();
                let grooves = grooves.iter().filter(|(_, step, part)| {
                    steps.contains(step) && matches!(part, LidPart::Groove(_))
                });
                snapped.push(Snapped {
                    bodies: [(*lid).clone(), (*boxed).clone()],
                    faces: [
                        held.iter().map(|(at, ..)| *at).collect(),
                        grooves.map(|(at, ..)| *at).collect(),
                    ],
                });
            }
        }
        let placed = self.occurrences.iter();
        snapped.extend(placed.flat_map(|occurrence| occurrence.source.snapped()));
        snapped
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

    /// The body `pick` of an Align lies on.
    #[must_use]
    pub fn body_of_align_pick(&self, pick: &AlignPick) -> Option<&crate::body::Body> {
        self.bodies
            .iter()
            .find(|body| pick.lies_on(&self.names, &body.shape))
    }

    /// The end of the cylinder `face` nearest to `at` on its wall, `None` where the wall doesn't
    /// end on a whole circle of its own.
    #[must_use]
    pub fn cylinder_end_near(&self, face: &TopoRef, at: [f64; 3]) -> Option<SnapGeometry> {
        let wall = self.names.resolve_single(face)?.as_face()?;
        let span = wall.cylinder_span()?;
        let (start, end) = (Point3::from(span.start), Point3::from(span.end));
        let along = end - start;
        let half = along.norm_squared() / 2.0;
        let near = if along.dot(&(Point3::from(at) - start)) < half {
            start
        } else {
            end
        };
        let rim = wall.edges().map(|e| Shape::from_edge(&e)).find(|edge| {
            let own = || {
                !self.shape.faces().any(|f| {
                    f.cylinder_radius().is_some()
                        && !Shape::from_face(&f).is_same(&Shape::from_face(&wall))
                        && f.edges().any(|e| Shape::from_edge(&e).is_same(edge))
                })
            };
            edge.as_edge().is_some_and(|e| {
                e.circle_axis().is_some_and(|axis| {
                    let center = axis.location();
                    let center = Point3::new(center.x(), center.y(), center.z());
                    (center - near).norm() < 1e-3 * along.norm()
                }) && e
                    .endpoints()
                    .is_some_and(|(a, b)| Shape::from_vertex(&a).is_same(&Shape::from_vertex(&b)))
            }) && own()
        })?;
        Some(SnapGeometry::CylinderEnd {
            face: Box::new(face.clone()),
            rim: self.names.reference(&rim, &self.shape)?,
        })
    }

    /// A point on `axis` in this model and the direction it runs, `None` when it doesn't resolve.
    #[must_use]
    pub fn axis_line(&self, axis: &Axis) -> Option<([f64; 3], [f64; 3])> {
        let (origin, direction) = self.axis_run(axis).ok()?;
        Some((origin.into(), direction.normalize().into()))
    }

    /// A point on the line `reference` names in this model and the line's direction.
    ///
    /// # Errors
    /// Returns [`AxisError`] when the referenced geometry is gone or gives no line.
    pub fn resolve_axis(
        &self,
        reference: &AxisRef,
    ) -> Result<(Point3<f64>, Vector3<f64>), AxisError> {
        self.axis_run(&Axis::picked(reference.clone()))
    }

    /// A point on `axis` in this model and the direction it runs.
    fn axis_run(&self, axis: &Axis) -> Result<(Point3<f64>, Vector3<f64>), AxisError> {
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
        axis_line(
            axis,
            &self.names,
            |id| frame(&self.datum_frames, id),
            |id| of_step(&self.datum_axes, id),
            sketch_line,
        )
    }

    /// What the datum step `datum` gives an axis field, its axis or the normal of its plane.
    #[must_use]
    pub fn datum_axis(&self, datum: Uuid) -> AxisRef {
        if self.datum_axes.iter().any(|(id, _)| *id == datum) {
            AxisRef::DatumAxis(datum)
        } else {
            AxisRef::Datum(datum)
        }
    }

    /// `held` once `reference` is picked into its field. Another axis drops the flip, and the
    /// face it holds, by whatever name, keeps running the way it did. An axis saved before
    /// [`Axis::oriented`] whose face is gone keeps the way it ran when that face was picked, and
    /// a face that doesn't resolve leaves `held` as it is.
    #[must_use]
    pub fn repicked_axis(&self, held: &Axis, reference: AxisRef) -> Axis {
        let (old, new) = match (&held.reference, &reference) {
            (AxisRef::Face(old), AxisRef::Face(new)) => (old, new),
            (old, new) if old == new => return held.clone(),
            _ => return Axis::picked(reference),
        };
        let Some(face) = self.names.resolve_single(new) else {
            return held.clone();
        };
        let direction = |axis: &Axis| Some(Vector3::from(self.axis_line(axis)?.1));
        let before = match self.names.resolve_single(old) {
            Some(held_face) if held_face.is_same(face) => direction(held),
            None if !held.oriented => stored_direction(old).map(|d| if held.flip { -d } else { d }),
            _ => None,
        };
        let picked = Axis::picked(reference);
        let turned = before
            .zip(direction(&picked))
            .is_some_and(|(before, now)| before.dot(&now) < -1e-9);
        Axis {
            flip: turned,
            ..picked
        }
    }

    /// Where `point` lies in this model, `None` when it doesn't resolve.
    #[must_use]
    pub fn point_at(&self, point: &PointRef) -> Option<Point3<f64>> {
        let datum = |id: &Uuid| of_step(&self.datum_points, id);
        point_at(point, &self.names, datum, |sketch, point| {
            let of = |id: &Uuid| id == sketch;
            let (_, frame) = self
                .sketch_frames
                .iter()
                .find(|(id, _)| of(id))
                .ok_or(PointError::MissingSketch)?;
            let (_, sketch) = self
                .sketches
                .iter()
                .find(|(id, _)| of(id))
                .ok_or(PointError::MissingSketch)?;
            let at = sketch
                .point_position(*point)
                .ok_or(PointError::MissingPoint)?;
            let at = frame.lift(at);
            Ok(Point3::new(at.x(), at.y(), at.z()))
        })
        .ok()
    }

    /// `point` with the faces around its corner now, which find it again once its name is gone.
    #[must_use]
    pub fn with_neighbors(&self, point: &PointRef) -> PointRef {
        let PointRef::Vertex(reference) = point else {
            return point.clone();
        };
        self.names
            .resolve_single(reference)
            .and_then(|vertex| self.names.reference(vertex, &self.shape))
            .map_or_else(|| point.clone(), |found| PointRef::Vertex(Box::new(found)))
    }

    /// How far the picked regions of a coil's profile reach along its axis, `None` before both are picked.
    #[must_use]
    pub fn coil_profile_length(&self, coil: &Coil, inputs: &dyn ProjectInputs) -> Option<f64> {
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
        let shown = crate::profile::shown_profile(profile.sketch_id, sketch, inputs)?;
        let regions: Vec<&ProfileRegion> = match &profile.regions {
            RegionSelection::All if shown.regions.is_empty() => shown.all_regions().collect(),
            RegionSelection::All => shown.regions.iter().collect(),
            RegionSelection::Regions(list) => {
                let mut lookup = RegionLookup::new(&shown, sketch);
                (list.iter().filter_map(|r| lookup.pick(r)))
                    .flat_map(|picked| picked.regions)
                    .collect()
            }
        };
        let (low, high) = regions
            .iter()
            .flat_map(|region| &region.outer.fragments)
            .filter_map(|(key, _)| shown.fragment(key))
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

    /// The curves of `chain` as they were built, `None` when they form no open chain.
    #[must_use]
    pub fn open_chain(&self, chain: &CurveChain) -> Option<OpenChain> {
        let (_, sketch) = self.sketches.iter().find(|(id, _)| *id == chain.sketch)?;
        OpenChain::of(sketch, &chain.curves).ok()
    }

    /// Whether a rib from `chain` finds the model nearer to its right than to its left, looking from
    /// the middle of the chain and then from its quarters, `None` when it lies on neither side.
    #[must_use]
    pub fn rib_grows_right(&self, chain: &CurveChain) -> Option<bool> {
        let open = self.open_chain(chain)?;
        let (_, frame) = self
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == chain.sketch)?;
        let (min, max) = self.shape.enclosing_box()?;
        let size = (Point3::from(max) - Point3::from(min)).norm();
        let center = nalgebra::center(&Point3::from(min), &Point3::from(max));
        [0.5, 0.25, 0.75].into_iter().find_map(|share| {
            let (at, (dx, dy)) = open.at(share);
            let world = |p: &Point| Point3::new(p.x(), p.y(), p.z());
            let from = world(&frame.lift(at));
            let reach = size + (from - center).norm();
            // How far the model lies along (x, y) in the plane, past any of it the chain itself lies in.
            let distance = |x: f64, y: f64| {
                let to = Point2D::new(math::mul_add(x, reach, at.x), math::mul_add(y, reach, at.y));
                let ray = Edge::line(&frame.lift(at), &frame.lift(to)).ok()?;
                let met = Shape::from_edge(&ray)
                    .intersect_op(&self.shape)
                    .shape()
                    .ok()?;
                met.edges()
                    .filter_map(|edge| edge.endpoints())
                    .map(|(a, b)| {
                        let off = |v: &Vertex| (world(&v.point()) - from).norm();
                        off(&a).min(off(&b))
                    })
                    .filter(|off| *off > 1e-6)
                    .min_by(f64::total_cmp)
            };
            match (distance(-dy, dx), distance(dy, -dx)) {
                (None, None) => None,
                (left, right) => {
                    Some(right.unwrap_or(f64::INFINITY) < left.unwrap_or(f64::INFINITY))
                }
            }
        })
    }

    /// How thick the sheet is at its rim along `edge` in mm, `None` where no flange can be bent.
    #[must_use]
    pub fn sheet_thickness(&self, edge: &TopoRef) -> Option<f64> {
        let edge = self.names.resolve_single(edge)?.as_edge()?;
        crate::walk::sheet_thickness(&self.shape, &edge)
    }

    /// The walls of the hollow body `face` bounds, `None` where they make no sheet.
    #[must_use]
    pub fn hollow_sheet(&self, face: &TopoRef) -> Option<crate::walk::HollowSheet<'_>> {
        crate::walk::HollowSheet::of(self, face)
    }

    /// References to the named faces of the body `id`.
    #[must_use]
    pub fn body_faces(&self, id: &crate::body::BodyId) -> Vec<TopoRef> {
        self.picked_body_faces(id, &[])
    }

    /// References to the named faces of the body a step holding `marks` picked as `id`.
    #[must_use]
    pub fn picked_body_faces(
        &self,
        id: &crate::body::BodyId,
        marks: &[crate::body::PieceMark],
    ) -> Vec<TopoRef> {
        self.picked_body(id, marks).map_or_default(|body| {
            body.shape
                .faces()
                .filter_map(|f| self.names.reference(&Shape::from_face(&f), &body.shape))
                .collect()
        })
    }

    /// Whether `a` and `b` pick the same face, edge or corner. Pieces of one split by a later step
    /// share its name, and a pick made on an earlier state holds an older fingerprint.
    #[must_use]
    pub fn picks_same(&self, a: &TopoRef, b: &TopoRef) -> bool {
        if a.name != b.name || a.fingerprint == b.fingerprint {
            return a.name == b.name;
        }
        let [a, b] = [a, b].map(|pick| self.names.resolve_all(pick));
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a.is_same(b))
    }

    /// The radius of the tightest bend of `faces` around a center on their outer or inner side, `None` when they bend
    /// around none there. Leaves out cones ending in a point, which bend endlessly tight.
    #[must_use]
    pub fn tightest_radius(&self, faces: &[TopoRef], outward: bool) -> Option<f64> {
        faces
            .iter()
            .flat_map(|face| self.names.resolve_all(face))
            .filter_map(Shape::as_face)
            .filter(|face| !crate::walk::ends_in_point(face))
            .filter_map(|face| face.tightest_radius(outward))
            .reduce(f64::min)
    }

    /// `face` with the faces that make up one hole, pocket, boss or run of fillets with it,
    /// empty when the model does not hold it.
    #[must_use]
    pub fn connected_faces(&self, face: &TopoRef) -> Vec<TopoRef> {
        self.faces_with(face, crate::connected_faces::connected_faces)
    }

    /// `face` with the faces it runs smoothly into, and those they run into, empty when the model
    /// does not hold it.
    #[must_use]
    pub fn smooth_faces(&self, face: &TopoRef) -> Vec<TopoRef> {
        self.faces_with(face, crate::connected_faces::smooth_faces)
    }

    /// `face` with the other pieces of the round surface it is part of, like the second half of a hole's wall,
    /// empty when the model does not hold it.
    #[must_use]
    pub fn round_pieces(&self, face: &TopoRef) -> Vec<TopoRef> {
        self.faces_with(face, crate::connected_faces::round_pieces)
    }

    /// The axis `face` starts to move along: its own normal out of the body when it is flat, else the origin axis
    /// most across the axis it goes around.
    #[must_use]
    pub fn start_direction(&self, face: &TopoRef) -> Axis {
        let of_face = Axis {
            reference: AxisRef::Face(Box::new(face.clone())),
            flip: false,
            oriented: false,
        };
        let Some((_, direction)) = self.axis_line(&of_face) else {
            return Axis::world(WorldAxis::Z);
        };
        let normal = |normal: FaceNormal| {
            let face = self.names.resolve_single(face)?.as_face()?;
            normal.of(&face)
        };
        if let (Some(axis), Some(outward)) = (normal(FaceNormal::Axis), normal(FaceNormal::Outward))
        {
            return Axis {
                flip: axis.dot(&outward) < 0.0,
                ..of_face
            };
        }
        let along = |axis: WorldAxis| axis.direction().dot(&Vector3::from(direction)).abs();
        let across = [WorldAxis::X, WorldAxis::Y, WorldAxis::Z]
            .into_iter()
            .reduce(|best, axis| {
                if along(axis) < along(best) - 1e-6 {
                    axis
                } else {
                    best
                }
            });
        Axis::world(across.unwrap_or(WorldAxis::X))
    }

    fn faces_with(&self, face: &TopoRef, find: fn(&Shape, &Face) -> Vec<Face>) -> Vec<TopoRef> {
        let picked = self.names.resolve_all(face);
        let Some(face) = picked.first().and_then(|s| s.as_face()) else {
            return Vec::new();
        };
        let sub = Shape::from_face(&face);
        let Some(solid) = self
            .shape
            .solids()
            .into_iter()
            .find(|solid| solid.faces().any(|f| Shape::from_face(&f).is_same(&sub)))
        else {
            return Vec::new();
        };
        let around = self.neighbors();
        find(&solid, &face)
            .iter()
            .filter_map(|f| around.reference(&Shape::from_face(f)))
            .collect()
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
        let around = self.neighbors();
        face.edges()
            .filter_map(|edge| around.reference(&Shape::from_edge(&edge)))
            .collect()
    }

    /// The named faces around each subshape of the model.
    #[must_use]
    pub fn neighbors(&self) -> Neighbors<'_> {
        let surroundings =
            (self.lookups.surroundings).get_or_init(|| Arc::new(Surroundings::of(&self.shape)));
        self.names.around(Arc::clone(surroundings))
    }

    /// Whether `edge` is in the model in one piece, as it was picked.
    #[must_use]
    pub fn holds_edge(&self, edge: &TopoRef) -> bool {
        self.names
            .edge_pieces(edge, |sub| self.neighbors().of(sub))
            .len()
            == 1
    }

    /// The identity hashes of the seams, where a closed face meets itself.
    fn seams(&self) -> std::collections::HashSet<u64> {
        self.shape
            .faces()
            .flat_map(|face| {
                face.edges()
                    .filter(|edge| face.is_seam(edge))
                    .map(|edge| Shape::from_edge(&edge).identity_hash())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// `edge` and the edges carrying on from it smoothly at both ends, in order along the chain,
    /// `edge` alone when it is not in the model. A chain stops at a corner, at a vertex where
    /// more than one other edge carries on, and where it closes.
    #[must_use]
    pub fn edge_chain(&self, edge: &TopoRef) -> Vec<TopoRef> {
        let Some(start) = self.names.resolve_single(edge) else {
            return vec![edge.clone()];
        };
        let around = self.neighbors();
        self.lookups
            .edges
            .get_or_init(|| ChainEdges::of(&self.shape, &self.seams()))
            .smooth_chain(start)
            .iter()
            .map(|sub| {
                if sub.is_same(start) {
                    Some(edge.clone())
                } else {
                    around.reference(sub)
                }
            })
            .collect::<Option<_>>()
            .unwrap_or_else(|| vec![edge.clone()])
    }

    /// The named vertices and edges of the model projected into sketch
    /// `sketch`, nearest its plane first. Where several project onto the same
    /// geometry only the one nearest the plane is kept. Seams and edges that
    /// project to a point or to no line, circle or arc are left out.
    #[must_use]
    pub fn projectable(&self, sketch: Uuid) -> Vec<ModelProjection> {
        let Some((_, frame)) = self.sketch_frames.iter().find(|(id, _)| *id == sketch) else {
            return vec![];
        };
        let around = self.neighbors();
        let depth = |p: occara::geom::Point| {
            (Point3::new(p.x(), p.y(), p.z()) - frame.origin)
                .dot(&frame.normal)
                .abs()
        };
        let projected = |sub: &Shape| {
            Some(SketchEntity::Projected {
                reference: Arc::new(around.reference(sub)?),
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
        let seams = self.seams();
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
            // Drawing holds nothing on such a curve, so it would only cost time.
            if matches!(curve, SketchEntity::Curve(_)) {
                continue;
            }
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
        crate::walk::settled_center(&self.names, &self.shape, hole, frame, at, &lines?).ok()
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
        let around = self.neighbors();
        let face = self.shape.faces().find(|face| {
            face.surface().as_plane().is_some()
                && face
                    .edges()
                    .any(|e| Shape::from_edge(&e).identity_hash() == id)
        })?;
        let face = around.reference(&Shape::from_face(&face))?;
        Some((face, [center.x(), center.y(), center.z()]))
    }

    /// The round wall `face` names, `None` for any other face.
    #[must_use]
    pub fn round_wall(&self, face: &TopoRef) -> Option<RoundWall> {
        let face = self.names.resolve_single(face)?.as_face()?;
        let span = face.cylinder_span()?;
        let diameter = face.cylinder_radius()? * 2.0;
        let sub = Shape::from_face(&face);
        let marked = self
            .names
            .name_of(&sub)
            .and_then(|name| self.thread_on(name))
            .map(|thread| thread.on_wall(diameter))
            .map(|thread| [thread.diameter, thread.pitch]);
        Some(RoundWall {
            diameter,
            length: (Point3::from(span.end) - Point3::from(span.start)).norm(),
            boss: span.boss,
            marked,
        })
    }

    /// The thread the hole wall `name` names is marked with, also on its copies in a pattern.
    #[must_use]
    pub fn thread_on(&self, name: &TopoName) -> Option<&WallThread> {
        let hole = name.bored_by()?;
        let (_, thread) = self.threads.iter().find(|(step, _)| *step == hole)?;
        Some(thread)
    }

    /// The walls the thread of the Hole step `hole` marks and whether they go around whole, with their
    /// copies in patterns. The outside a Shell gave such a wall is none, nor is its new inside.
    fn drilled_walls(&self, hole: Uuid) -> impl Iterator<Item = (bool, Face)> + '_ {
        let drilled = move |face: &Face| {
            let name = self.names.name_of(&Shape::from_face(face))?;
            let own = name.thread_face().is_none() && name.bored_by() == Some(hole);
            let thread = self.thread_on(name).filter(|_| own)?;
            let as_drilled = (face.cylinder_radius()? - thread.bore / 2.0).abs() < SAME_BORE;
            (as_drilled && !face.cylinder_span()?.boss).then(|| goes_around(face))?
        };
        let faces = self.shape.faces();
        faces.filter_map(move |face| Some((drilled(&face)?, face)))
    }

    /// How many whole walls the thread of the Hole step `hole` marks that no real thread is cut into.
    #[must_use]
    pub fn unthreaded_walls(&self, hole: Uuid) -> usize {
        let walls: Vec<Face> = self
            .drilled_walls(hole)
            .filter_map(|(whole, face)| whole.then_some(face))
            .collect();
        if walls.is_empty() {
            return 0;
        }
        let edges = |face: &Face| {
            let edges = face.edges();
            edges.map(|edge| Shape::from_edge(&edge).identity_hash())
        };
        let mut threaded: HashSet<u64> = HashSet::new();
        for face in self.shape.faces() {
            let name = self.names.name_of(&Shape::from_face(&face));
            if name.is_some_and(|name| name.thread_face().is_some()) {
                threaded.extend(edges(&face));
            }
        }
        let bare = |wall: &&Face| edges(wall).all(|edge| !threaded.contains(&edge));
        walls.iter().filter(bare).count()
    }

    /// The walls the thread of the Hole step `hole` marks, with their copies in patterns. One an edge of
    /// the part cuts open takes no real thread, so it is left out while there are others.
    #[must_use]
    pub fn marked_walls(&self, hole: Uuid) -> Vec<TopoRef> {
        let around = self.neighbors();
        let walls = self.drilled_walls(hole);
        let (whole, open): (Vec<_>, Vec<_>) = walls.partition(|(whole, _)| *whole);
        let walls = if whole.is_empty() { open } else { whole };
        let faces = walls.iter().map(|(_, face)| Shape::from_face(face));
        faces.filter_map(|sub| around.reference(&sub)).collect()
    }

    /// A point on the neutral plane of `draft` in this model and the direction it pulls, `None` when the plane doesn't resolve.
    #[must_use]
    pub fn pull_line(&self, draft: &DraftFaces) -> Option<([f64; 3], [f64; 3])> {
        let frame = self.plane_frame(draft.neutral.as_ref()?)?;
        let pull = if draft.flipped {
            -frame.normal
        } else {
            frame.normal
        };
        Some((frame.origin.into(), pull.into()))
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

    /// The world frame `plane` stands for in this model, `None` when it doesn't resolve.
    #[must_use]
    pub fn plane_frame(&self, plane: &SketchPlane) -> Option<ResolvedFrame> {
        match plane {
            SketchPlane::World(plane) => Some(ResolvedFrame::world(*plane)),
            SketchPlane::Offset { base, distance } => {
                Some(self.plane_frame(base)?.offset(*distance))
            }
            SketchPlane::Datum(id) => {
                let (_, frame) = self.datum_frames.iter().find(|(step, _)| step == id)?;
                Some(frame.clone())
            }
            SketchPlane::Face {
                reference,
                frame_hint,
            } => self.face_frame(reference, frame_hint),
        }
    }

    /// The normal of the flat face `face` out of the part, `None` for any other face.
    #[must_use]
    pub fn outward_line(&self, face: &TopoRef) -> Option<WorldLine> {
        face_normal_line(&self.names, face)
    }

    /// Semantic references to the boundary edges of each of `faces`, without the smooth ones of a face that has sharp ones.
    #[must_use]
    pub fn face_boundary_edges(
        &self,
        faces: &[crate::topo::name::Fingerprint],
    ) -> Vec<Vec<TopoRef>> {
        let around = self.neighbors();
        let smooth: HashSet<u64> = self
            .shape
            .smooth_edges()
            .iter()
            .map(Shape::identity_hash)
            .collect();
        let mut refs: Vec<Vec<TopoRef>> = vec![Vec::new(); faces.len()];
        for face in self.shape.faces() {
            let sub = Shape::from_face(&face);
            let Some(of_face) = self
                .names
                .live_of(&sub)
                .and_then(|(_, fingerprint)| faces.iter().position(|f| *f == fingerprint))
                .map(|index| &mut refs[index])
            else {
                continue;
            };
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
                if of_face
                    .iter()
                    .all(|r| r.fingerprint != reference.fingerprint)
                {
                    of_face.push(reference);
                }
            }
        }
        refs
    }

    /// Gives a reference just picked in this model the place it lies at, which its later repair
    /// holds to, `None` when the model lacks it.
    pub fn placing(&self) -> impl Fn(&TopoRef) -> Option<TopoRef> + '_ {
        move |reference| {
            let apart = |l: &&LiveSubshape| l.fingerprint.distance(&reference.fingerprint);
            let live = self.names.resolve(&reference.name).iter();
            let picked = live.min_by(|a, b| apart(a).total_cmp(&apart(b)))?;
            Some((self.neighbors()).placed(reference.clone(), &picked.shape))
        }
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

    /// Minimum and maximum corner of the exact box around `shape`, the same whatever triangles it
    /// holds, `None` for an empty shape. Measured on the first call.
    #[must_use]
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        *self.bounds.exact.get_or_init(|| self.shape.exact_box())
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
            .filter_map(|sub| sub.exact_box())
            .reduce(|(min, max), (lo, hi)| {
                (
                    std::array::from_fn(|i| min[i].min(lo[i])),
                    std::array::from_fn(|i| max[i].max(hi[i])),
                )
            })
    }
}

/// How far the radius of a wall may be off the hole that drilled it, in mm.
const SAME_BORE: f64 = 1e-6;

/// Whether the cylinder `face` goes around far enough for a thread, `None` for any other face.
fn goes_around(face: &Face) -> Option<bool> {
    let span = face.cylinder_span()?;
    let length = (Point3::from(span.end) - Point3::from(span.start)).norm();
    let whole = std::f64::consts::TAU * face.cylinder_radius()? * length;
    Some(face.area()? >= whole * MIN_COVER)
}

/// The way an axis saved before [`Axis::oriented`] ran along `face` when it was picked, before its flip.
fn stored_direction(face: &TopoRef) -> Option<Vector3<f64>> {
    match face.fingerprint.geometry {
        GeometryKey::Plane { normal } => Some(normal.into()),
        GeometryKey::Cylinder { axis, .. } | GeometryKey::Cone { axis, .. } => {
            Some(crate::snap::upward(axis.into()))
        }
        _ => None,
    }
}
