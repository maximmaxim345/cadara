use modeling_module::body::PartId;
use modeling_module::operation::sketch::{ResolvedFrame, Sketch};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, StepError, StepWarning};
use modeling_module::topo::name::{Fingerprint, TopoName};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::{MappedMesh, Shape};

use super::{
    rendering::{MeshData, Vertex},
    state::{SharedModel, SnapKind, SnapPoint},
};

/// A tessellated model whose triangles and polylines carry topological names.
#[derive(Debug, Clone, PartialEq)]
pub struct RichMesh {
    pub mesh: MeshData,
    /// Triangle index spans per face.
    pub faces: Vec<PickableFace>,
    pub edges: Vec<PickableEdge>,
    /// Polylines of edges without a semantic name, drawn but never pickable.
    pub unnamed_edges: Vec<Vec<glam::Vec3>>,
    /// Subshapes that had no semantic name and are therefore not pickable.
    /// Zero for supported feature chains.
    pub unnamed: usize,
    /// Steps the walk skipped, surfaced to the feature tree.
    pub errors: Vec<StepError>,
    /// Steps that applied but likely not as meant.
    pub warnings: Vec<StepWarning>,
    /// Resolved world frame of every sketch step.
    pub sketch_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    /// Every walked sketch, projected edges resolved.
    pub sketches: Vec<(uuid::Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    /// Every part, hidden ones included, with the part number of bodies.
    pub parts: Vec<(PartId, u32)>,
    /// The model the mesh shows, `None` for a mesh built outside the scene graph.
    pub model: Option<SharedModel>,
    /// Translucent volumes of the previewed draft step.
    pub preview: Option<PreviewMesh>,
}

/// The previewed draft's material, drawn translucent over the model.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewMesh {
    pub added: GhostMesh,
    pub removed: GhostMesh,
    pub handle: Option<HandleAnchor>,
}

/// Triangles and edge polylines of preview solids, never pickable.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostMesh {
    pub mesh: MeshData,
    pub edges: Vec<Vec<glam::Vec3>>,
}

impl GhostMesh {
    fn of(shapes: &[Shape]) -> Self {
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut edges = Vec::new();
        for shape in shapes {
            let Ok(mapped) = shape.mesh_mapped(DEFLECTION) else {
                continue;
            };
            let offset = vertices.len() as u32;
            vertices.extend(mapped.vertices().iter().map(|p| Vertex { pos: point(p) }));
            indices.extend(mapped.indices().iter().map(|i| offset + *i as u32));
            edges.extend(
                mapped
                    .edge_polylines()
                    .iter()
                    .filter(|polyline| polyline.len() >= 2)
                    .map(|polyline| polyline.iter().map(point).collect()),
            );
        }
        Self {
            mesh: MeshData {
                vertices,
                indices,
                id: uuid::Uuid::new_v4(),
            },
            edges,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableFace {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    /// Names of the faces around it, stored with picks for repair.
    pub adjacency: Vec<TopoName>,
    /// Planar faces can host sketch planes.
    pub planar: bool,
    /// Flat, cylindrical and conical faces give an axis.
    pub axial: bool,
    pub snap: Option<SnapPoint>,
    /// Named edges bounding the face, whose snaps it offers too.
    pub edges: Vec<TopoName>,
    /// Range into `mesh.indices`, length is a multiple of 3.
    pub start: usize,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableEdge {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    /// Names of the faces around it, stored with picks for repair.
    pub adjacency: Vec<TopoName>,
    pub polyline: Vec<glam::Vec3>,
    pub snaps: Vec<SnapPoint>,
    /// Straight and circular edges give an axis.
    pub axial: bool,
    /// Its faces join tangentially, so a fillet or chamfer leaves it as it is.
    pub smooth: bool,
}

pub(super) const fn point(p: &[f64; 3]) -> glam::Vec3 {
    glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn vec3(p: &occara::geom::Point) -> glam::Vec3 {
    glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
}

fn edge_snaps(edge: &occara::shape::Edge) -> Vec<SnapPoint> {
    if let Some(axis) = edge.circle_axis() {
        return vec![SnapPoint {
            kind: SnapKind::CircleCenter,
            at: vec3(&axis.location()),
        }];
    }
    if !edge.is_line() {
        return Vec::new();
    }
    let (first, last) = edge.endpoints();
    let (a, b) = (vec3(&first.point()), vec3(&last.point()));
    vec![
        SnapPoint {
            kind: SnapKind::EdgeMidpoint,
            at: a.midpoint(b),
        },
        SnapPoint {
            kind: SnapKind::EdgeEnd(0),
            at: a,
        },
        SnapPoint {
            kind: SnapKind::EdgeEnd(1),
            at: b,
        },
    ]
}

/// A planar face's center, or the middle of a cylindrical or conical face's axis.
fn face_snap(face: &occara::shape::Face, planar: bool) -> Option<SnapPoint> {
    if planar {
        let center = modeling_module::snap::face_center(face)?;
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let at = glam::Vec3::new(center.x as f32, center.y as f32, center.z as f32);
        return Some(SnapPoint {
            kind: SnapKind::FaceCenter,
            at,
        });
    }
    face.revolution_axis().map(|axis| SnapPoint {
        kind: SnapKind::CylinderAxis,
        at: vec3(&axis.location()),
    })
}

fn semantic_name(names: &NameRegistry, sub: &Shape) -> Option<TopoName> {
    names.name_of(sub).cloned()
}

/// How far the view's triangles may stray from the model, in millimeters.
const DEFLECTION: f64 = 0.01;

/// Triangulates `built` and its preview as [`rich_mesh`] does, which keeps the triangles in
/// the model, so meshing it later only reads them.
pub fn triangulate(built: &BuiltModel) {
    let _ = built.shape.mesh_mapped(DEFLECTION);
    if let Some(preview) = &built.preview {
        for shape in preview.added.iter().chain(&preview.removed) {
            let _ = shape.mesh_mapped(DEFLECTION);
        }
    }
}

/// Meshes a built model and attributes every triangle span and polyline to
/// its topological name.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "names the faces and edges of one mesh in one pass"
)]
pub fn rich_mesh(built: &BuiltModel) -> RichMesh {
    // A shape the kernel can't mesh draws nothing, its failure logged.
    let mapped = built.shape.mesh_mapped(DEFLECTION).ok();
    let mapped = mapped.as_ref();
    let vertices: Vec<Vertex> = mapped
        .map_or(&[][..], MappedMesh::vertices)
        .iter()
        .map(|p| Vertex {
            pos: glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
        })
        .collect();
    let indices = mapped.map_or(&[][..], MappedMesh::indices);
    let indices: Vec<u32> = indices.iter().map(|i| *i as u32).collect();

    let around = built.names.neighbors(&built.shape);
    let mut unnamed = 0;
    let mut faces = Vec::new();
    let spans = mapped.map_or_else(Vec::new, MappedMesh::face_spans);
    for (span, face) in spans.iter().zip(built.shape.faces()) {
        let sub = Shape::from_face(&face);
        if let Some((name, fingerprint)) = built.names.live_of(&sub) {
            let planar = face.surface().as_plane().is_some();
            faces.push(PickableFace {
                name: name.clone(),
                fingerprint,
                adjacency: around.of(&sub),
                planar,
                axial: planar || face.revolution_axis().is_some(),
                snap: face_snap(&face, planar),
                edges: face
                    .edges()
                    .filter_map(|e| semantic_name(&built.names, &Shape::from_edge(&e)))
                    .collect(),
                start: span.start,
                count: span.count,
            });
        } else {
            unnamed += 1;
        }
    }
    let seams: std::collections::HashSet<u64> = built
        .shape
        .faces()
        .flat_map(|face| {
            face.edges()
                .filter(|edge| face.is_seam(edge))
                .map(|edge| Shape::from_edge(&edge).identity_hash())
                .collect::<Vec<_>>()
        })
        .collect();
    let smooth: std::collections::HashSet<u64> = built
        .shape
        .smooth_edges()
        .iter()
        .map(Shape::identity_hash)
        .collect();
    let mut edges = Vec::new();
    let mut unnamed_edges = Vec::new();
    let polylines = mapped.map_or_else(Vec::new, MappedMesh::edge_polylines);
    for (polyline, edge) in polylines.iter().zip(built.shape.edges()) {
        let sub = Shape::from_edge(&edge);
        // Degenerate edges have no geometry, and seams only split a face where its surface closes.
        if polyline.len() < 2 || seams.contains(&sub.identity_hash()) {
            continue;
        }
        let polyline = polyline.iter().map(point).collect();
        if let Some((name, fingerprint)) = built.names.live_of(&sub) {
            edges.push(PickableEdge {
                name: name.clone(),
                fingerprint,
                adjacency: around.of(&sub),
                polyline,
                snaps: edge_snaps(&edge),
                axial: edge.is_line() || edge.circle_axis().is_some(),
                smooth: smooth.contains(&sub.identity_hash()),
            });
        } else {
            unnamed_edges.push(polyline);
            unnamed += 1;
        }
    }
    RichMesh {
        mesh: MeshData {
            vertices,
            indices,
            id: uuid::Uuid::new_v4(),
        },
        faces,
        edges,
        unnamed_edges,
        unnamed,
        errors: built.errors.clone(),
        warnings: built.warnings.clone(),
        sketch_frames: built.sketch_frames.clone(),
        sketches: built.sketches.clone(),
        datum_frames: built.datum_frames.clone(),
        parts: built
            .bodies
            .iter()
            .map(|b| (PartId::Body(b.id.clone()), b.number))
            .collect(),
        model: None,
        preview: built.preview.as_ref().map(|preview| PreviewMesh {
            added: GhostMesh::of(&preview.added),
            removed: GhostMesh::of(&preview.removed),
            handle: preview.handle,
        }),
    }
}
