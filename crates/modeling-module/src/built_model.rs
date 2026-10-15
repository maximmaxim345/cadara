use crate::occurrence::Occurrence;
use crate::operation::joint::{PartRef, Snap};
use crate::operation::pattern::AxisRef;
use crate::operation::sketch::{PlaneFrame, ResolvedFrame, Sketch, SketchEntity, SketchPlane};
use crate::snap::snap_frame;
use crate::step_error::{ProjectionError, StepError, StepWarning};
use crate::topo::name::{TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use crate::walk::{edge_axis, face_frame, project_edge};
use nalgebra::{Isometry3, Point3};
use occara::shape::Shape;
use uuid::Uuid;

/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    /// The inserted documents inside `shape`, each with its placement.
    pub occurrences: Vec<Occurrence>,
    pub names: NameRegistry,
    pub errors: Vec<StepError>,
    pub warnings: Vec<StepWarning>,
    /// Resolved world frame of every sketch step, for viewport display.
    pub sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked sketch step with its projected edges resolved and followed.
    pub sketches: Vec<(Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked reference image step, in step order.
    pub images: Vec<(Uuid, PlacedImage)>,
    /// Whether each walked joint's parts were tied to ground when it was applied.
    pub joint_grounding: Vec<JointGrounding>,
    /// The connected solids of the own body with their identities, oldest
    /// first. Inserted parts are in `occurrences` instead.
    pub bodies: Vec<crate::body::Body>,
    /// What the draft step the session previews would change.
    pub preview: Option<ToolPreview>,
}

/// A reference image placed in the world.
#[derive(Debug, Clone, PartialEq)]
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
}

/// Where a previewed step's first number ends in the world, for its drag handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandleAnchor {
    /// A length ends at `origin + direction * length`.
    Arrow {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    /// An angle ends at `from` turned by the angle about the axis through `origin`.
    Arc {
        origin: [f64; 3],
        axis: [f64; 3],
        from: [f64; 3],
    },
}

impl BuiltModel {
    /// The snap's frame in the document, `None` when its geometry or part is gone.
    #[must_use]
    pub fn snap_frame(&self, snap: &Snap) -> Option<Isometry3<f64>> {
        match snap.part {
            PartRef::Own => snap_frame(&self.names, &self.shape, snap).ok(),
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .find(|o| o.step == step)?
                .snap_frame(snap)
                .ok(),
        }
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

    /// The direction `axis` points along in this model, `None` when it doesn't resolve.
    #[must_use]
    pub fn axis_direction(&self, axis: &AxisRef) -> Option<[f64; 3]> {
        let frame = |frames: &[(Uuid, ResolvedFrame)], id: &Uuid| {
            frames
                .iter()
                .find(|(f, _)| f == id)
                .map(|(_, frame)| frame.clone())
        };
        match axis {
            AxisRef::World(world) => Some(world.direction().into()),
            AxisRef::Datum(id) => Some(frame(&self.datum_frames, id)?.normal.into()),
            AxisRef::PlaneNormal(plane) => Some(
                match &**plane {
                    SketchPlane::World(base) | SketchPlane::Offset { base, .. } => {
                        ResolvedFrame::world(*base)
                    }
                    SketchPlane::Datum(id) => frame(&self.datum_frames, id)?,
                    SketchPlane::Face {
                        reference,
                        frame_hint,
                    } => self.face_frame(reference, frame_hint)?,
                }
                .normal
                .into(),
            ),
            AxisRef::Edge(reference) => Some(
                edge_axis(&self.names, reference)
                    .ok()?
                    .direction()
                    .get_components()
                    .into(),
            ),
            AxisRef::SketchLine { sketch, entity } => {
                let (_, lines) = self.sketches.iter().find(|(id, _)| id == sketch)?;
                let Some(SketchEntity::Line { start, end }) = lines
                    .entities
                    .iter()
                    .find(|(id, _)| id == entity)
                    .map(|(_, e)| e)
                else {
                    return None;
                };
                let at = |point: &Uuid| {
                    lines
                        .points
                        .iter()
                        .find(|(id, _)| id == point)
                        .map(|(_, p)| p.pos)
                };
                let (a, b) = (at(start)?, at(end)?);
                let frame = frame(&self.sketch_frames, sketch)?;
                Some((frame.x_axis * (b.x - a.x) + frame.y_axis * (b.y - a.y)).into())
            }
        }
    }

    /// References to the named faces of the body `id`.
    #[must_use]
    pub fn body_faces(&self, id: &crate::body::BodyId) -> Vec<TopoRef> {
        self.bodies
            .iter()
            .find(|body| body.id == *id)
            .map(|body| {
                body.shape
                    .faces()
                    .filter_map(|f| self.names.reference(&Shape::from_face(&f), &body.shape))
                    .collect()
            })
            .unwrap_or_default()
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

    /// Why `edge` cannot be projected into sketch `sketch`, `None` when it can.
    #[must_use]
    pub fn projection_error(&self, edge: &TopoRef, sketch: Uuid) -> Option<ProjectionError> {
        let (_, frame) = self.sketch_frames.iter().find(|(id, _)| *id == sketch)?;
        let edge = self.names.resolve_all(edge).first()?.as_edge()?;
        project_edge(&edge, frame, Uuid::nil()).err()
    }

    /// The sketch frame on a planar face, as a face sketch plane resolves it.
    #[must_use]
    pub fn face_frame(&self, reference: &TopoRef, hint: &PlaneFrame) -> Option<ResolvedFrame> {
        face_frame(&self.names, reference, hint)
    }

    /// Semantic references to the boundary edges of the given faces.
    #[must_use]
    pub fn face_boundary_edges(&self, faces: &[crate::topo::name::Fingerprint]) -> Vec<TopoRef> {
        let around = self.names.neighbors(&self.shape);
        let mut refs: Vec<TopoRef> = Vec::new();
        for face in self.shape.faces() {
            let sub = Shape::from_face(&face);
            if !faces.contains(&NameRegistry::fingerprint(&sub)) {
                continue;
            }
            for edge in sub.edges() {
                let Some(reference) = around.reference(&Shape::from_edge(&edge)) else {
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

/// Whether a joint's moving and fixed parts were grounded, directly or
/// through earlier joints, when the walk reached it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JointGrounding {
    pub step: Uuid,
    pub moving: bool,
    pub fixed: bool,
}
