use crate::occurrence::Occurrence;
use crate::operation::joint::{PartRef, Snap};
use crate::operation::sketch::{PlaneFrame, ResolvedFrame, Sketch};
use crate::snap::snap_frame;
use crate::topo::name::{NameTag, TopoRef};
use crate::topo::registry::NameRegistry;
use crate::walk::{face_frame, project_edge, REF_TOLERANCE};
use nalgebra::Isometry3;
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
    /// Steps that applied but likely not as meant.
    pub warnings: Vec<StepError>,
    /// The same failures as `errors`, with repairability context.
    pub problems: Vec<StepProblem>,
    /// Resolved world frame of every sketch step, for viewport display.
    pub sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Every walked sketch step with its projected edges resolved and followed.
    pub sketches: Vec<(Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(Uuid, ResolvedFrame)>,
    /// Whether each walked joint's parts were tied to ground when it was applied.
    pub joint_grounding: Vec<JointGrounding>,
    /// The connected solids of the own body with their identities, oldest
    /// first. Inserted parts are in `occurrences` instead.
    pub bodies: Vec<crate::body::Body>,
    /// What the draft step the session previews would change.
    pub preview: Option<ToolPreview>,
}

/// A previewed draft step's material, apart from `BuiltModel::shape` so it can show translucent.
#[derive(Debug, Clone, Default)]
pub struct ToolPreview {
    /// Solids the step adds, left out of the shape.
    pub added: Vec<Shape>,
    /// Material the step cuts out of the shape.
    pub removed: Vec<Shape>,
    pub extent: Option<ToolExtent>,
}

/// Where a previewed step's depth or angle ends in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolExtent {
    /// The depth ends at `origin + direction * depth`.
    Depth {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    /// The angle ends at `from` turned by the angle about the axis through `origin`.
    Angle {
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
            PartRef::Insert(step) => {
                let occurrence = self.occurrences.iter().find(|o| o.step == step)?;
                let local =
                    snap_frame(&occurrence.source.names, &occurrence.source.shape, snap).ok()?;
                Some(occurrence.placement * local)
            }
        }
    }

    /// References to the named edges bounding a face, outer and inner loops.
    #[must_use]
    pub fn face_edge_refs(&self, face: &TopoRef) -> Vec<TopoRef> {
        let Some(face) = self
            .names
            .resolve_ref(face, REF_TOLERANCE)
            .first()
            .and_then(|s| s.as_face())
        else {
            return Vec::new();
        };
        face.edges()
            .filter_map(|edge| {
                let sub = Shape::from_edge(&edge);
                let name = self
                    .names
                    .name_of(&sub)
                    .filter(|n| !matches!(n.tag, NameTag::UnnamedDiagnostic { .. }))?;
                Some(TopoRef {
                    name: name.clone(),
                    selector: crate::topo::name::RefSelector::Single,
                    fingerprint: NameRegistry::fingerprint(&sub),
                    adjacency: vec![],
                })
            })
            .collect()
    }

    /// Why `edge` cannot be projected into sketch `sketch`, `None` when it can.
    #[must_use]
    pub fn projection_error(&self, edge: &TopoRef, sketch: Uuid) -> Option<&'static str> {
        let (_, frame) = self.sketch_frames.iter().find(|(id, _)| *id == sketch)?;
        let edge = self
            .names
            .resolve_ref(edge, REF_TOLERANCE)
            .first()?
            .as_edge()?;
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
        let mut refs: Vec<TopoRef> = Vec::new();
        for face in self.shape.faces() {
            let sub = Shape::from_face(&face);
            if !faces.contains(&NameRegistry::fingerprint(&sub)) {
                continue;
            }
            for edge in sub.edges() {
                let esub = Shape::from_edge(&edge);
                let Some(name) = self
                    .names
                    .name_of(&esub)
                    .filter(|n| !matches!(n.tag, NameTag::UnnamedDiagnostic { .. }))
                else {
                    continue;
                };
                let fingerprint = NameRegistry::fingerprint(&esub);
                if refs.iter().all(|r| r.fingerprint != fingerprint) {
                    refs.push(TopoRef {
                        name: name.clone(),
                        selector: crate::topo::name::RefSelector::Single,
                        fingerprint,
                        adjacency: vec![],
                    });
                }
            }
        }
        refs
    }

    /// A semantic reference to one face made by `step`, `None` when none is left.
    #[must_use]
    pub fn face_of_step(&self, step: Uuid) -> Option<TopoRef> {
        self.shape.faces().into_iter().find_map(|face| {
            let sub = Shape::from_face(&face);
            let name = self.names.name_of(&sub).filter(|n| {
                n.step == step && !matches!(n.tag, NameTag::UnnamedDiagnostic { .. })
            })?;
            Some(TopoRef {
                name: name.clone(),
                selector: crate::topo::name::RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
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

/// A step that could not be applied. The walk skips it and continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    pub step: Uuid,
    pub message: String,
}

/// A step failure, distinguishing broken references the UI can repair by
/// reselecting from plain errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepProblem {
    Error(StepError),
    RepairableReference {
        step: Uuid,
        transaction_hint: RepairTransactionHint,
        message: String,
    },
}

/// Which reselect flow repairs a broken reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairTransactionHint {
    FilletTarget,
    ChamferTarget,
    ShellFaces,
    SketchPlaneFace,
    ExtrudeUpToFace,
    ExtrudeRegions,
    ProjectedEdge,
    JointSnap,
}
