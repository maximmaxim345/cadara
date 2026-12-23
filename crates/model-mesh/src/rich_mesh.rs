use modeling_module::body::PartId;
use modeling_module::number::Number;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::persistent_data::{
    BuiltModel, Derive, HandleAnchor, StepError, StepNote, StepWarning,
};
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::VIEW_DEFLECTION;
use nalgebra::Isometry3;
use occara::shape::{FaceSpan, MappedMesh, Shape};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::{Deref, Range};
use std::sync::Arc;

use crate::{
    mesh_cache::{SharedModel, Sources},
    snap::{SnapKind, SnapPoint},
};

/// The triangles of a mesh, each vertex a position.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<glam::Vec3>,
    pub indices: Vec<u32>,
    /// At construction randomly generated uuid to detect changes.
    ///
    /// Two [`MeshData`] objects with the same `id` can be assumed to contain the same data.
    pub id: uuid::Uuid,
}

/// A tessellated model whose triangles and polylines carry topological names.
#[derive(Debug, Clone, PartialEq)]
pub struct RichMesh {
    pub mesh: MeshData,
    /// Shading normals parallel to `mesh.vertices`, in the model's frame. Zero where undefined.
    pub normals: Vec<glam::Vec3>,
    /// The body of each vertex of `mesh`, whose cap a cut hatches apart from other bodies.
    pub bodies: Vec<u32>,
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
    /// What steps did that needs nothing done.
    pub notes: Vec<StepNote>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    /// Every part, hidden ones included, with the part number of bodies.
    pub parts: Vec<(PartId, u32)>,
    /// The model the mesh shows, `None` for a mesh built outside the scene graph.
    pub model: Option<SharedModel>,
    /// Translucent volumes of the previewed draft step.
    pub preview: Option<PreviewMesh>,
    /// The runs of the mesh each placed model makes, in order, one for a part.
    pub pieces: Vec<MeshPiece>,
}

/// The run of a mesh one model makes where it is placed, the same key while it neither changes nor moves.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshPiece {
    pub key: u64,
    /// The [`SourceMesh::id`] of the mesh it places.
    pub source: uuid::Uuid,
    /// That mesh, `None` for a Part, which is its own source.
    #[serde(skip)]
    pub mesh: Option<Arc<SourceMesh>>,
    pub vertices: Range<usize>,
    pub indices: Range<usize>,
    pub faces: Range<usize>,
    pub edges: Range<usize>,
    pub unnamed_edges: Range<usize>,
}

/// Their source meshes are equal when `source` is.
impl PartialEq for MeshPiece {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.source == other.source
            && self.vertices == other.vertices
            && self.indices == other.indices
            && self.faces == other.faces
            && self.edges == other.edges
            && self.unnamed_edges == other.unnamed_edges
    }
}

impl Eq for MeshPiece {}

/// The previewed draft's material, drawn translucent over the model.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewMesh {
    pub added: GhostMesh,
    pub removed: GhostMesh,
    pub handle: Option<HandleAnchor>,
    pub number_handles: Vec<(Number, HandleAnchor)>,
}

/// Triangles and edge polylines of preview solids, never pickable.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostMesh {
    pub mesh: MeshData,
    pub edges: Vec<Vec<glam::Vec3>>,
}

impl GhostMesh {
    #[must_use]
    pub fn of(shapes: &[Shape]) -> Self {
        let mut vertices: Vec<glam::Vec3> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut edges = Vec::new();
        for shape in shapes {
            let Ok(mapped) = shape.mesh_mapped(VIEW_DEFLECTION) else {
                continue;
            };
            let offset = vertices.len() as u32;
            vertices.extend(mapped.vertices().iter().map(point));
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

/// Which side of a cylindrical face its material lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cylinder {
    /// Inside, a pin.
    Boss,
    /// Outside, a hole.
    Hole,
}

/// The names a face is picked by, which every mesh showing it in the same place shares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceNames {
    pub name: TopoName,
    /// Names of the faces around it, stored with picks for repair.
    pub adjacency: Vec<TopoName>,
    /// Named edges bounding the face, whose snaps it offers too.
    pub edges: Vec<TopoName>,
}

/// Reads its [`FaceNames`] as its own fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickableFace {
    pub names: Arc<FaceNames>,
    pub fingerprint: Fingerprint,
    /// Planar faces can host sketch planes.
    pub planar: bool,
    /// Flat, cylindrical and conical faces give an axis.
    pub axial: bool,
    /// A cylinder, whose closed circular rims joints take as its ends.
    pub cylinder: Option<Cylinder>,
    pub snap: Option<SnapPoint>,
    /// Range into `mesh.indices`, length is a multiple of 3.
    pub start: usize,
    pub count: usize,
}

/// An edge, which every mesh showing it in the same place shares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickableEdge(Arc<EdgeData>);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeData {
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

impl Deref for PickableFace {
    type Target = FaceNames;

    fn deref(&self) -> &FaceNames {
        &self.names
    }
}

impl Deref for PickableEdge {
    type Target = EdgeData;

    fn deref(&self) -> &EdgeData {
        &self.0
    }
}

/// A kernel point in the mesh's precision.
#[must_use]
pub const fn point(p: &[f64; 3]) -> glam::Vec3 {
    glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

type Exact = [f64; 3];

/// Where a face or edge snaps, in the kernel's precision.
#[derive(Debug, Clone, Copy)]
enum Anchor {
    Face(SnapKind, Exact),
    /// A circular edge's center, and its ends unless it is closed.
    Circle(Exact, Option<(Exact, Exact)>),
    Line(Exact, Exact),
    /// The ends of an edge that is neither straight, circular nor closed.
    Curve(Exact, Exact),
}

impl Anchor {
    fn moved(self, moved: impl Fn(&Exact) -> Exact) -> Self {
        match self {
            Self::Face(kind, at) => Self::Face(kind, moved(&at)),
            Self::Circle(center, ends) => Self::Circle(
                moved(&center),
                ends.map(|(first, last)| (moved(&first), moved(&last))),
            ),
            Self::Line(first, last) => Self::Line(moved(&first), moved(&last)),
            Self::Curve(first, last) => Self::Curve(moved(&first), moved(&last)),
        }
    }

    /// The snap points of the anchor, placed by `moved`.
    fn snaps(self, moved: &impl Fn(&Exact) -> glam::Vec3) -> Vec<SnapPoint> {
        let edge_ends = |first: &Exact, last: &Exact| {
            [
                SnapPoint {
                    kind: SnapKind::EdgeEnd(0),
                    at: moved(first),
                },
                SnapPoint {
                    kind: SnapKind::EdgeEnd(1),
                    at: moved(last),
                },
            ]
        };
        match self {
            Self::Face(kind, at) => vec![SnapPoint {
                kind,
                at: moved(&at),
            }],
            Self::Circle(center, ends) => std::iter::once(SnapPoint {
                kind: SnapKind::CircleCenter,
                at: moved(&center),
            })
            .chain(ends.into_iter().flat_map(|(a, b)| edge_ends(&a, &b)))
            .collect(),
            Self::Line(first, last) => std::iter::once(SnapPoint {
                kind: SnapKind::EdgeMidpoint,
                at: moved(&first).midpoint(moved(&last)),
            })
            .chain(edge_ends(&first, &last))
            .collect(),
            Self::Curve(first, last) => edge_ends(&first, &last).to_vec(),
        }
    }
}

fn exact(p: &occara::geom::Point) -> Exact {
    [p.x(), p.y(), p.z()]
}

fn edge_anchor(edge: &occara::shape::Edge) -> Option<Anchor> {
    let (first, last) = edge.endpoints()?;
    let ends = (!Shape::from_vertex(&first).is_same(&Shape::from_vertex(&last)))
        .then(|| (exact(&first.point()), exact(&last.point())));
    if let Some(axis) = edge.circle_axis() {
        return Some(Anchor::Circle(exact(&axis.location()), ends));
    }
    let (first, last) = ends?;
    Some(if edge.is_line() {
        Anchor::Line(first, last)
    } else {
        Anchor::Curve(first, last)
    })
}

fn cylinder(face: &occara::shape::Face) -> Option<Cylinder> {
    let span = face.cylinder_span()?;
    Some(if span.boss {
        Cylinder::Boss
    } else {
        Cylinder::Hole
    })
}

/// A planar face's center, or the middle of a cylindrical or conical face's axis.
fn face_anchor(face: &occara::shape::Face, planar: bool) -> Option<Anchor> {
    if planar {
        let center = modeling_module::snap::face_center(face)?;
        return Some(Anchor::Face(
            SnapKind::FaceCenter,
            [center.x, center.y, center.z],
        ));
    }
    face.revolution_axis()
        .map(|axis| Anchor::Face(SnapKind::CylinderAxis, exact(&axis.location())))
}

fn semantic_name(names: &NameRegistry, sub: &Shape) -> Option<TopoName> {
    names.name_of(sub).cloned()
}

/// Triangulates `built` and its preview until meshing them only reads, keeping the triangles in
/// the model. A model placing others shares the
/// triangles their own builds made.
pub fn triangulate(built: &BuiltModel) {
    if !built.occurrences.is_empty() {
        return;
    }
    let _ = built.shape.triangulate(VIEW_DEFLECTION);
    if let Some(preview) = &built.preview {
        for shape in preview.added.iter().chain(&preview.removed) {
            let _ = shape.triangulate(VIEW_DEFLECTION);
        }
    }
}

/// Meshes `built` and keeps the mesh with it, so a page it is sent to reads the mesh back.
/// A model placing others keeps none, since the page moves the meshes of their models into place.
pub fn mesh_with(built: &BuiltModel) {
    if built.occurrences.is_empty() {
        triangulate(built);
        built.derived.set(rich_mesh(built));
    }
}

/// The mesh kept with `built`, else a new one.
#[must_use]
pub fn mesh_of(built: &BuiltModel) -> RichMesh {
    built
        .derived
        .get(RichMesh::from_bytes)
        .unwrap_or_else(|| rich_mesh(built))
}

/// A [`RichMesh`] as bytes: this as JSON, the vertices and indices of each buffer it counts,
/// then the vertex bodies and normals of the model.
#[derive(Serialize, Deserialize)]
struct Sent {
    faces: Vec<PickableFace>,
    edges: Vec<PickableEdge>,
    unnamed_edges: Vec<Vec<glam::Vec3>>,
    unnamed: usize,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    datum_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    parts: Vec<(PartId, u32)>,
    preview: Option<SentPreview>,
    pieces: Vec<MeshPiece>,
    /// The vertex and index count of the model's buffer, then of the preview's added and removed.
    buffers: Vec<(usize, usize)>,
}

#[derive(Serialize, Deserialize)]
struct SentPreview {
    added: Vec<Vec<glam::Vec3>>,
    removed: Vec<Vec<glam::Vec3>>,
    handle: Option<HandleAnchor>,
    number_handles: Vec<(Number, HandleAnchor)>,
}

impl Derive for RichMesh {
    fn to_bytes(&self) -> Vec<u8> {
        let mut meshes = vec![&self.mesh];
        if let Some(preview) = &self.preview {
            meshes.extend([&preview.added.mesh, &preview.removed.mesh]);
        }
        let sent = Sent {
            faces: self.faces.clone(),
            edges: self.edges.clone(),
            unnamed_edges: self.unnamed_edges.clone(),
            unnamed: self.unnamed,
            errors: self.errors.clone(),
            warnings: self.warnings.clone(),
            notes: self.notes.clone(),
            datum_frames: self.datum_frames.clone(),
            parts: self.parts.clone(),
            pieces: self.pieces.clone(),
            preview: self.preview.as_ref().map(|preview| SentPreview {
                added: preview.added.edges.clone(),
                removed: preview.removed.edges.clone(),
                handle: preview.handle,
                number_handles: preview.number_handles.clone(),
            }),
            buffers: meshes
                .iter()
                .map(|mesh| (mesh.vertices.len(), mesh.indices.len()))
                .collect(),
        };
        let json = serde_json::to_vec(&sent).expect("meshes serialize to JSON");
        let mut bytes = (json.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(&json);
        for mesh in meshes {
            bytes.extend_from_slice(bytemuck::cast_slice(&mesh.vertices));
            bytes.extend_from_slice(bytemuck::cast_slice(&mesh.indices));
        }
        bytes.extend_from_slice(bytemuck::cast_slice(&self.bodies));
        bytes.extend_from_slice(bytemuck::cast_slice(&self.normals));
        bytes
    }
}

impl RichMesh {
    /// Reads what [`Derive::to_bytes`] wrote, `None` when the bytes are not such a mesh.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (length, rest) = bytes.split_first_chunk::<8>()?;
        let (json, mut rest) =
            rest.split_at_checked(usize::try_from(u64::from_le_bytes(*length)).ok()?)?;
        let sent: Sent = serde_json::from_slice(json).ok()?;
        let mut meshes = Vec::with_capacity(sent.buffers.len());
        for (vertices, indices) in &sent.buffers {
            let (vertex_bytes, after) =
                rest.split_at_checked(vertices.checked_mul(size_of::<glam::Vec3>())?)?;
            let (index_bytes, after) = after.split_at_checked(indices.checked_mul(4)?)?;
            rest = after;
            meshes.push(MeshData {
                vertices: bytemuck::pod_collect_to_vec(vertex_bytes),
                indices: bytemuck::pod_collect_to_vec(index_bytes),
                id: uuid::Uuid::new_v4(),
            });
        }
        let mut meshes = meshes.into_iter();
        let mesh = meshes.next()?;
        let (bodies, normals) =
            rest.split_at_checked(mesh.vertices.len().checked_mul(size_of::<u32>())?)?;
        if normals.len() != size_of_val(mesh.vertices.as_slice()) {
            return None;
        }
        let preview = match sent.preview {
            Some(preview) => Some(PreviewMesh {
                added: GhostMesh {
                    mesh: meshes.next()?,
                    edges: preview.added,
                },
                removed: GhostMesh {
                    mesh: meshes.next()?,
                    edges: preview.removed,
                },
                handle: preview.handle,
                number_handles: preview.number_handles,
            }),
            None => None,
        };
        Some(Self {
            mesh,
            bodies: bytemuck::pod_collect_to_vec(bodies),
            normals: bytemuck::pod_collect_to_vec(normals),
            faces: sent.faces,
            edges: sent.edges,
            unnamed_edges: sent.unnamed_edges,
            unnamed: sent.unnamed,
            errors: sent.errors,
            warnings: sent.warnings,
            notes: sent.notes,
            datum_frames: sent.datum_frames,
            parts: sent.parts,
            model: None,
            preview,
            pieces: sent.pieces,
        })
    }
}

/// How far each list of a mesh reaches.
struct Ends {
    vertices: usize,
    indices: usize,
    faces: usize,
    edges: usize,
    unnamed_edges: usize,
}

impl RichMesh {
    const fn ends(&self) -> Ends {
        Ends {
            vertices: self.mesh.vertices.len(),
            indices: self.mesh.indices.len(),
            faces: self.faces.len(),
            edges: self.edges.len(),
            unnamed_edges: self.unnamed_edges.len(),
        }
    }

    /// Notes what was added since `start` as one piece.
    fn end_piece(
        &mut self,
        start: &Ends,
        key: u64,
        source: uuid::Uuid,
        mesh: Option<Arc<SourceMesh>>,
    ) {
        let end = self.ends();
        self.pieces.push(MeshPiece {
            key,
            source,
            mesh,
            vertices: start.vertices..end.vertices,
            indices: start.indices..end.indices,
            faces: start.faces..end.faces,
            edges: start.edges..end.edges,
            unnamed_edges: start.unnamed_edges..end.unnamed_edges,
        });
    }

    /// Adds the run `piece` makes in `from` by placing `source` after what this holds.
    fn copy(&mut self, from: &Self, piece: &MeshPiece, source: &Arc<SourceMesh>) {
        let start = self.ends();
        let (vertices, indices) = (piece.vertices.clone(), piece.indices.clone());
        let (old, new) = (vertex_index(vertices.start), vertex_index(start.vertices));
        self.mesh
            .vertices
            .extend_from_slice(&from.mesh.vertices[vertices.clone()]);
        self.normals
            .extend_from_slice(&from.normals[vertices.clone()]);
        self.bodies.extend_from_slice(&from.bodies[vertices]);
        self.mesh.indices.extend(
            from.mesh.indices[indices.clone()]
                .iter()
                .map(|index| index - old + new),
        );
        self.faces.extend(
            from.faces[piece.faces.clone()]
                .iter()
                .map(|face| PickableFace {
                    start: face.start - indices.start + start.indices,
                    ..face.clone()
                }),
        );
        self.edges
            .extend_from_slice(&from.edges[piece.edges.clone()]);
        self.unnamed_edges
            .extend_from_slice(&from.unnamed_edges[piece.unnamed_edges.clone()]);
        self.unnamed += source.unnamed;
        self.end_piece(&start, piece.key, source.id, Some(Arc::clone(source)));
    }
}

fn vertex_index(vertices: usize) -> u32 {
    u32::try_from(vertices).expect("a mesh holds fewer than 2^32 vertices")
}

/// Meshes a built model and attributes every triangle span and polyline to
/// its topological name. A model placing others shows each of their meshes moved into place.
#[must_use]
pub fn rich_mesh(built: &BuiltModel) -> RichMesh {
    if built.occurrences.is_empty() {
        return SourceMesh::of(built).alone(built);
    }
    Sources::new().placed(built, &[])
}

/// The mesh of a model placing others, each shown one the mesh `source` gives for its model
/// moved into place. One that lies the same in a mesh of `before` is copied from there.
pub(crate) fn placed_mesh(
    built: &BuiltModel,
    before: &[&RichMesh],
    mut source: impl FnMut(&Arc<BuiltModel>) -> Arc<SourceMesh>,
) -> RichMesh {
    let before: HashMap<u64, (&RichMesh, &MeshPiece)> = before
        .iter()
        .flat_map(|mesh| mesh.pieces.iter().map(|piece| (piece.key, (*mesh, piece))))
        .collect();
    let mut first = 0;
    let mut placed = Vec::new();
    for occurrence in &built.occurrences {
        if occurrence.shown {
            placed.push((occurrence, first, source(&occurrence.source)));
        }
        first += body_count(&occurrence.source);
    }
    let count = |of: fn(&SourceMesh) -> usize| placed.iter().map(|(_, _, m)| of(m)).sum();
    let nodes = count(|m| m.nodes.len());
    let mut mesh = RichMesh {
        mesh: MeshData {
            vertices: Vec::with_capacity(nodes),
            indices: Vec::with_capacity(count(|m| m.indices.len())),
            id: uuid::Uuid::new_v4(),
        },
        normals: Vec::with_capacity(nodes),
        bodies: Vec::with_capacity(nodes),
        faces: Vec::with_capacity(count(|m| m.faces.len())),
        edges: Vec::with_capacity(count(|m| m.edges.len())),
        unnamed_edges: Vec::new(),
        unnamed: 0,
        errors: built.errors.clone(),
        warnings: built.warnings.clone(),
        notes: built.notes.clone(),
        datum_frames: built.datum_frames.clone(),
        parts: parts(built),
        model: None,
        preview: None,
        pieces: Vec::new(),
    };
    for (occurrence, first, source) in placed {
        source.place(occurrence, &mut mesh, first, &before);
    }
    mesh
}

/// The body id of faces outside every solid.
pub const LOOSE_FACE: u32 = u32::MAX;

/// How many body ids a mesh of `built` counts: its bodies and those of what it places, hidden ones included.
#[must_use]
pub fn body_count(built: &BuiltModel) -> u32 {
    if built.occurrences.is_empty() {
        return body_id(built.shape_bodies().len());
    }
    let placed = built.occurrences.iter();
    placed.map(|placed| body_count(&placed.source)).sum()
}

/// The index of the body of `built` holding each node, [`LOOSE_FACE`] outside every body.
fn node_bodies(built: &BuiltModel, spans: &[FaceSpan], indices: &[u32], nodes: usize) -> Vec<u32> {
    let mut body_of = HashMap::new();
    for (index, body) in built.shape_bodies().iter().enumerate() {
        let index = body_id(index);
        for face in body.shape.faces() {
            body_of
                .entry(Shape::from_face(&face).identity_hash())
                .or_insert(index);
        }
    }
    let mut bodies = vec![LOOSE_FACE; nodes];
    for (span, face) in spans.iter().zip(built.shape.faces()) {
        let body = body_of
            .get(&Shape::from_face(&face).identity_hash())
            .copied()
            .unwrap_or(LOOSE_FACE);
        for node in &indices[span.start..span.start + span.count] {
            bodies[*node as usize] = body;
        }
    }
    bodies
}

fn body_id(bodies: usize) -> u32 {
    u32::try_from(bodies).expect("a model holds fewer than 2^32 bodies")
}

fn parts(built: &BuiltModel) -> Vec<(PartId, u32)> {
    built
        .bodies
        .iter()
        .map(|b| (PartId::Body(b.id.clone()), b.number))
        .collect()
}

/// The mesh of a model in its own frame, kept in the kernel's precision, which each
/// placement of the model copies.
#[derive(Debug)]
pub struct SourceMesh {
    /// Tells the pieces of one source mesh from those of another.
    id: uuid::Uuid,
    nodes: Vec<Exact>,
    normals: Vec<glam::Vec3>,
    /// The body of each node, numbered as [`body_count`] counts them, or [`LOOSE_FACE`].
    bodies: Vec<u32>,
    indices: Vec<u32>,
    /// Each face without its snap, which its anchor gives where the face is placed.
    faces: Vec<(PickableFace, Option<Anchor>)>,
    /// Each edge without its polyline and snaps, which follow from these where the edge is placed.
    edges: Vec<(PickableEdge, Vec<Exact>, Option<Anchor>)>,
    unnamed_edges: Vec<Vec<Exact>>,
    unnamed: usize,
}

/// Two source meshes are equal when they are one meshing of a model.
impl PartialEq for SourceMesh {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for SourceMesh {}

impl SourceMesh {
    /// New for each meshing, the same for every placement of one.
    #[must_use]
    pub const fn id(&self) -> uuid::Uuid {
        self.id
    }

    /// The vertices in the model's own frame, as the kernel made them.
    #[must_use]
    pub fn nodes(&self) -> &[[f64; 3]] {
        &self.nodes
    }

    /// The shading normal of each of [`Self::nodes`], zero where undefined.
    #[must_use]
    pub fn normals(&self) -> &[glam::Vec3] {
        &self.normals
    }

    /// Three indices into [`Self::nodes`] per triangle.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// The body of each node, numbered as [`body_count`] counts them, or [`LOOSE_FACE`].
    #[must_use]
    pub fn bodies(&self) -> &[u32] {
        &self.bodies
    }

    /// The faces with a name, each with its span of [`Self::indices`].
    pub fn faces(&self) -> impl Iterator<Item = &PickableFace> {
        self.faces.iter().map(|(face, _)| face)
    }

    /// The mesh of `built`, which places others, made of the one `source` gives for each it shows.
    pub(crate) fn placing(
        built: &BuiltModel,
        mut source: impl FnMut(&Arc<BuiltModel>) -> Arc<Self>,
    ) -> Self {
        let mut all = Self {
            id: uuid::Uuid::new_v4(),
            nodes: Vec::new(),
            normals: Vec::new(),
            bodies: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
            edges: Vec::new(),
            unnamed_edges: Vec::new(),
            unnamed: 0,
        };
        let mut first = 0;
        for occurrence in &built.occurrences {
            if occurrence.shown {
                all.append(&source(&occurrence.source), occurrence, first);
            }
            first += body_count(&occurrence.source);
        }
        all
    }

    /// Adds `source` where `occurrence` places it, as [`Self::add`] adds it to the mesh of a view.
    fn append(&mut self, source: &Self, occurrence: &Occurrence, first: u32) {
        let placement = &occurrence.placement;
        let moved = |p: &Exact| placed_point(placement, p);
        let name = |n: &TopoName| placed_name(occurrence.id, n);
        let names = |all: &[TopoName]| all.iter().map(name).collect();
        let (nodes, start) = (vertex_index(self.nodes.len()), self.indices.len());
        self.nodes.extend(source.nodes.iter().map(moved));
        self.normals.extend(source.placed_normals(placement));
        self.bodies.extend(source.bodies_from(first));
        self.indices
            .extend(source.indices.iter().map(|index| nodes + index));
        self.faces.extend(source.faces.iter().map(|(face, anchor)| {
            let face = PickableFace {
                names: Arc::new(FaceNames {
                    name: name(&face.name),
                    adjacency: names(&face.adjacency),
                    edges: names(&face.edges),
                }),
                fingerprint: face.fingerprint.transformed(placement),
                start: start + face.start,
                ..face.clone()
            };
            (face, anchor.map(|anchor| anchor.moved(moved)))
        }));
        let edges = source.edges.iter().map(|(edge, polyline, anchor)| {
            let edge = PickableEdge(Arc::new(EdgeData {
                name: name(&edge.name),
                fingerprint: edge.fingerprint.transformed(placement),
                adjacency: names(&edge.adjacency),
                polyline: Vec::new(),
                snaps: Vec::new(),
                axial: edge.axial,
                smooth: edge.smooth,
            }));
            let polyline = polyline.iter().map(moved).collect();
            (edge, polyline, anchor.map(|anchor| anchor.moved(moved)))
        });
        self.edges.extend(edges);
        let unnamed = source.unnamed_edges.iter();
        self.unnamed_edges
            .extend(unnamed.map(|polyline| polyline.iter().map(moved).collect()));
        self.unnamed += source.unnamed;
    }

    fn placed_normals<'a>(
        &'a self,
        placement: &Isometry3<f64>,
    ) -> impl Iterator<Item = glam::Vec3> + 'a {
        let rotation = glam::Quat::from_array(placement.rotation.coords.cast::<f32>().into());
        self.normals.iter().map(move |&n| rotation * n)
    }

    /// The body of each node with the bodies numbered from `first`.
    fn bodies_from(&self, first: u32) -> impl Iterator<Item = u32> + '_ {
        self.bodies.iter().map(move |&body| match body {
            LOOSE_FACE => LOOSE_FACE,
            body => first + body,
        })
    }

    /// Meshes `built`, which places no others, and names its faces and edges.
    #[must_use]
    pub(crate) fn of(built: &BuiltModel) -> Self {
        // A shape the kernel can't mesh draws nothing, its failure logged.
        let mapped = built.shape.mesh_mapped_with_normals(VIEW_DEFLECTION).ok();
        let mapped = mapped.as_ref();
        let nodes = mapped.map_or(&[][..], MappedMesh::vertices).to_vec();
        let indices: Vec<u32> = mapped
            .map_or(&[][..], MappedMesh::indices)
            .iter()
            .map(|i| *i as u32)
            .collect();
        let around = built.names.neighbors(&built.shape);
        let mut unnamed = 0;
        let mut faces = Vec::new();
        let spans = mapped.map_or_else(Vec::new, MappedMesh::face_spans);
        let bodies = node_bodies(built, &spans, &indices, nodes.len());
        for (span, face) in spans.iter().zip(built.shape.faces()) {
            let sub = Shape::from_face(&face);
            if let Some((name, fingerprint)) = built.names.live_of(&sub) {
                let planar = face.surface().as_plane().is_some();
                faces.push((
                    PickableFace {
                        names: Arc::new(FaceNames {
                            name: name.clone(),
                            adjacency: around.of(&sub),
                            edges: face
                                .edges()
                                .filter_map(|e| semantic_name(&built.names, &Shape::from_edge(&e)))
                                .collect(),
                        }),
                        fingerprint,
                        planar,
                        axial: planar || face.revolution_axis().is_some(),
                        cylinder: cylinder(&face),
                        snap: None,
                        start: span.start,
                        count: span.count,
                    },
                    face_anchor(&face, planar),
                ));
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
        for (polyline, edge) in polylines.into_iter().zip(built.shape.edges()) {
            let sub = Shape::from_edge(&edge);
            // Degenerate edges have no geometry, and seams only split a face where its surface closes.
            if polyline.len() < 2 || seams.contains(&sub.identity_hash()) {
                continue;
            }
            if let Some((name, fingerprint)) = built.names.live_of(&sub) {
                edges.push((
                    PickableEdge(Arc::new(EdgeData {
                        name: name.clone(),
                        fingerprint,
                        adjacency: around.of(&sub),
                        polyline: Vec::new(),
                        snaps: Vec::new(),
                        axial: edge.is_line() || edge.circle_axis().is_some(),
                        smooth: smooth.contains(&sub.identity_hash()),
                    })),
                    polyline.to_vec(),
                    edge_anchor(&edge),
                ));
            } else {
                unnamed_edges.push(polyline.to_vec());
                unnamed += 1;
            }
        }
        Self {
            id: uuid::Uuid::new_v4(),
            nodes,
            normals: bytemuck::cast_slice(mapped.map_or(&[][..], MappedMesh::normals)).to_vec(),
            bodies,
            indices,
            faces,
            edges,
            unnamed_edges,
            unnamed,
        }
    }

    /// The mesh of `built`, which this meshes, where it stands.
    pub(crate) fn alone(&self, built: &BuiltModel) -> RichMesh {
        let id = uuid::Uuid::new_v4();
        let mut mesh = RichMesh {
            mesh: MeshData {
                vertices: Vec::new(),
                indices: Vec::new(),
                id,
            },
            normals: Vec::new(),
            bodies: Vec::new(),
            faces: Vec::new(),
            edges: Vec::new(),
            unnamed_edges: Vec::new(),
            unnamed: 0,
            errors: built.errors.clone(),
            warnings: built.warnings.clone(),
            notes: built.notes.clone(),
            datum_frames: built.datum_frames.clone(),
            parts: parts(built),
            model: None,
            preview: built.preview.as_ref().map(|preview| PreviewMesh {
                added: GhostMesh::of(&preview.added),
                removed: GhostMesh::of(&preview.removed),
                handle: preview.handle,
                number_handles: preview.number_handles.clone(),
            }),
            pieces: Vec::new(),
        };
        self.add(&mut mesh, None, 0, key(&id), None);
        mesh.normals.clone_from(&self.normals);
        mesh
    }

    /// Adds this mesh where `occurrence` places it to `into`, its names those of the instance,
    /// its body ids from `first`. Copied from the mesh of `before` holding the same piece, if any.
    fn place(
        self: &Arc<Self>,
        occurrence: &Occurrence,
        into: &mut RichMesh,
        first: u32,
        before: &HashMap<u64, (&RichMesh, &MeshPiece)>,
    ) {
        let mut hasher = std::hash::DefaultHasher::new();
        (self.id, occurrence.id, first).hash(&mut hasher);
        for value in occurrence
            .placement
            .translation
            .vector
            .iter()
            .chain(occurrence.placement.rotation.coords.iter())
        {
            value.to_bits().hash(&mut hasher);
        }
        let key = hasher.finish();
        if let Some((from, piece)) = before.get(&key) {
            into.copy(from, piece, self);
            return;
        }
        self.add(
            into,
            Some((occurrence.id, &occurrence.placement)),
            first,
            key,
            Some(Arc::clone(self)),
        );
    }

    fn add(
        &self,
        into: &mut RichMesh,
        at: Option<(uuid::Uuid, &Isometry3<f64>)>,
        first: u32,
        key: u64,
        mesh: Option<Arc<Self>>,
    ) {
        let moved = |p: &Exact| match at {
            Some((_, placement)) => point(&placed_point(placement, p)),
            None => point(p),
        };
        let name = |n: &TopoName| match at {
            Some((instance, _)) => placed_name(instance, n),
            None => n.clone(),
        };
        let fingerprint = |f: Fingerprint| at.map_or(f, |(_, placement)| f.transformed(placement));
        let snaps = |anchor: Option<Anchor>| anchor.map_or_else(Vec::new, |a| a.snaps(&moved));
        let start = into.ends();
        let offset = vertex_index(start.vertices);
        into.mesh.vertices.extend(self.nodes.iter().map(moved));
        if let Some((_, placement)) = at {
            into.normals.extend(self.placed_normals(placement));
        }
        into.bodies.extend(self.bodies_from(first));
        into.mesh
            .indices
            .extend(self.indices.iter().map(|i| offset + i));
        into.faces
            .extend(self.faces.iter().map(|(face, anchor)| PickableFace {
                names: Arc::new(FaceNames {
                    name: name(&face.name),
                    adjacency: face.adjacency.iter().map(name).collect(),
                    edges: face.edges.iter().map(name).collect(),
                }),
                fingerprint: fingerprint(face.fingerprint),
                planar: face.planar,
                axial: face.axial,
                cylinder: face.cylinder,
                snap: snaps(*anchor).into_iter().next(),
                start: start.indices + face.start,
                count: face.count,
            }));
        into.edges
            .extend(self.edges.iter().map(|(edge, polyline, anchor)| {
                PickableEdge(Arc::new(EdgeData {
                    name: name(&edge.name),
                    fingerprint: fingerprint(edge.fingerprint),
                    adjacency: edge.adjacency.iter().map(name).collect(),
                    polyline: polyline.iter().map(moved).collect(),
                    snaps: snaps(*anchor),
                    axial: edge.axial,
                    smooth: edge.smooth,
                }))
            }));
        into.unnamed_edges.extend(
            self.unnamed_edges
                .iter()
                .map(|polyline| polyline.iter().map(moved).collect()),
        );
        into.unnamed += self.unnamed;
        into.end_piece(&start, key, self.id, mesh);
    }
}

fn placed_point(placement: &Isometry3<f64>, p: &Exact) -> Exact {
    let p = nalgebra::Point3::from(*p);
    placement.transform_point(&p).coords.into()
}

/// The name a face or edge named `name` has on `instance`.
fn placed_name(instance: uuid::Uuid, name: &TopoName) -> TopoName {
    TopoName {
        step: instance,
        kind: name.kind,
        tag: NameTag::Inserted,
        parents: vec![name.clone()],
    }
}

/// The key of the one piece of a part's mesh `id`.
fn key(id: &uuid::Uuid) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}
