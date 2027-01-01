use modeling_module::body::PartId;
use modeling_module::number::Number;
use modeling_module::occurrence::Leaf;
use modeling_module::operation::datum_axis::WorldLine;
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::operation::sweep::PathEnd;
use modeling_module::persistent_data::{
    BuiltModel, Derive, HandleAnchor, StepError, StepNote, StepWarning, WallThread,
};
use modeling_module::topo::cut_thread::CutThread;
use modeling_module::topo::name::{Fingerprint, TopoName};
use modeling_module::topo::registry::{NameRegistry, WallRun};
use modeling_module::VIEW_DEFLECTION;
use nalgebra::Isometry3;
use occara::shape::{Face, FaceSpan, MappedMesh, Shape};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::{Deref, Range};
use std::sync::{Arc, OnceLock};

use crate::{
    mesh_cache::{SharedModel, Sources},
    names_around::{placed, NamesAround},
    pick_index::{PickIndex, PickIndexSlot, PieceBoxes},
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

/// The points each datum plane and axis of a model is drawn out to, by its step.
pub type DatumReach = Vec<(uuid::Uuid, Vec<nalgebra::Point3<f64>>)>;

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
    /// Polylines of cosmetic threads, drawn but never pickable. They run along no triangle side.
    pub thread_lines: Vec<Vec<glam::Vec3>>,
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
    /// What [`BuiltModel::datum_reach`] holds.
    pub datum_reach: DatumReach,
    /// The line of every datum axis step.
    pub datum_axes: Vec<(uuid::Uuid, WorldLine)>,
    /// Where every datum point step lies.
    pub datum_points: Vec<(uuid::Uuid, nalgebra::Point3<f64>)>,
    /// Every part, hidden ones included, with the part number of bodies.
    pub parts: Vec<(PartId, u32)>,
    /// The model the mesh shows, `None` for a mesh built outside the scene graph.
    pub model: Option<SharedModel>,
    /// Translucent volumes of the previewed draft step.
    pub preview: Option<PreviewMesh>,
    /// The runs of the mesh each placed model makes, in order, one for a part.
    pub pieces: Vec<MeshPiece>,
    pub index: PickIndexSlot,
}

/// The run of a mesh one model makes where it is placed, the same key while it neither changes nor moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshPiece {
    pub key: u64,
    pub vertices: Range<usize>,
    pub indices: Range<usize>,
    pub edges: Range<usize>,
    pub unnamed_edges: Range<usize>,
    pub thread_lines: Range<usize>,
    /// The runs of the shown parts the model places at any depth, in the order of
    /// [`BuiltModel::leaves`], one for a part.
    pub parts: Vec<MeshPart>,
}

/// The run of a [`MeshPiece`] one part makes, the same key while it neither changes nor moves.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshPart {
    pub key: u64,
    /// The [`SourceMesh::id`] of the mesh it places.
    pub source: uuid::Uuid,
    /// That mesh, `None` for a Part, which is its own source.
    #[serde(skip)]
    pub mesh: Option<Arc<SourceMesh>>,
    /// Where it places that mesh, the identity for a Part.
    pub placement: Isometry3<f64>,
    /// How many instances lead to it, 0 for a Part.
    pub depth: usize,
    pub vertices: Range<usize>,
    pub indices: Range<usize>,
    pub faces: Range<usize>,
    pub edges: Range<usize>,
    pub unnamed_edges: Range<usize>,
    pub thread_lines: Range<usize>,
}

/// Two runs are equal whether or not they carry their source mesh, which `source` names. The
/// key tells their placements apart.
impl PartialEq for MeshPart {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.source == other.source
            && self.vertices == other.vertices
            && self.indices == other.indices
            && self.faces == other.faces
            && self.edges == other.edges
            && self.unnamed_edges == other.unnamed_edges
            && self.thread_lines == other.thread_lines
    }
}

impl Eq for MeshPart {}

/// The previewed draft's material, drawn translucent over the model.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewMesh {
    pub added: GhostMesh,
    pub removed: GhostMesh,
    pub handle: Option<HandleAnchor>,
    pub number_handles: Vec<(Number, HandleAnchor)>,
    pub path_start: Option<PathEnd>,
}

/// Triangles and edge polylines of preview solids, never pickable.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostMesh {
    pub mesh: MeshData,
    pub edges: Vec<Vec<glam::Vec3>>,
}

impl GhostMesh {
    /// The mesh of material a hole cuts out, with the lines of its thread.
    fn cut(shapes: &[Shape], thread: Option<&WallThread>) -> Self {
        let mut mesh = Self::of(shapes);
        if let Some(thread) = thread {
            for shape in shapes {
                let lines = crate::thread::cut_lines(shape, thread);
                mesh.edges
                    .extend(lines.iter().map(|line| line.iter().map(point).collect()));
            }
        }
        mesh
    }

    #[must_use]
    pub fn of(shapes: &[Shape]) -> Self {
        let mut vertices: Vec<glam::Vec3> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut edges = Vec::new();
        for shape in shapes {
            let mapped = shape
                .triangulate_bounded(VIEW_DEFLECTION)
                .and_then(|()| shape.mesh_mapped(VIEW_DEFLECTION));
            let Ok(mapped) = mapped else {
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
    pub adjacency: NamesAround,
    /// Named edges bounding the face, whose snaps it offers too.
    pub edges: NamesAround,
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
    /// The thread it is a flank, an end or a strip of the wall of.
    pub thread: Option<OfThread>,
    /// Range into `mesh.indices`, length is a multiple of 3.
    pub start: usize,
    pub count: usize,
}

/// An edge, which every mesh showing it in the same place shares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickableEdge(Arc<EdgeData>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeData {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    /// Names of the faces around it, stored with picks for repair.
    pub adjacency: NamesAround,
    pub polyline: Vec<glam::Vec3>,
    pub snaps: Vec<SnapPoint>,
    /// Straight and circular edges give an axis.
    pub axial: bool,
    /// Its faces join tangentially, so a fillet or chamfer leaves it as it is.
    pub smooth: bool,
    /// The thread all its faces belong to.
    pub thread: Option<OfThread>,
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

/// The walls of `built` with a thread cut into them.
fn threaded_walls(built: &BuiltModel) -> Vec<WallRun> {
    let names = built.shape.faces().filter_map(|face| {
        let name = built.names.name_of(&Shape::from_face(&face))?;
        name.thread_face().is_some().then_some(name)
    });
    let threads: HashSet<&TopoName> = names.collect();
    let mut walls: HashSet<&TopoName> = HashSet::new();
    let mut threaded = Vec::new();
    for face in built.shape.faces().filter(|_| !threads.is_empty()) {
        let Some(name) = built.names.name_of(&Shape::from_face(&face)) else {
            continue;
        };
        if face.cylinder_span().is_none() || threads.contains(name) || !walls.insert(name) {
            continue;
        }
        let runs = built.names.wall_runs(name).into_iter();
        threaded.extend(runs.filter(|run| !run.thread.is_empty()));
    }
    threaded
}

/// The middle of the axis of the strips each thread left of its wall, by the identity of the strip.
fn thread_anchors(walls: &[WallRun]) -> HashMap<u64, Anchor> {
    let mut anchors = HashMap::new();
    for run in walls {
        if let Some((at, _)) = modeling_module::snap::axis_around(&run.strips) {
            let anchor = Anchor::Face(SnapKind::CylinderAxis, at.into());
            anchors.extend(run.strips.iter().map(|strip| (identity(strip), anchor)));
        }
    }
    anchors
}

/// The thread a face or an edge belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfThread {
    /// The face that stands for all of it, its index among the faces of the mesh: the largest strip of the
    /// wall, else the largest face of the thread.
    pub stands: usize,
    /// The Thread step that cut it.
    pub step: uuid::Uuid,
}

/// Which of `threads` each face belongs to, and whether as a strip of the wall, by the identity of the face.
fn thread_members(threads: &[CutThread]) -> HashMap<u64, (usize, bool)> {
    let of = |(index, thread): (usize, &CutThread)| {
        let made = thread.faces.iter().map(|face| (face, false));
        let strips = thread.strips.iter().map(|face| (face, true));
        let all = strips.chain(made);
        all.map(|(face, strip)| (identity(face), (index, strip)))
            .collect::<Vec<_>>()
    };
    threads.iter().enumerate().flat_map(of).collect()
}

/// Notes on each of `faces` the thread it belongs to, `members` telling which for each, and returns
/// what each of `threads` became.
fn note_threads(
    faces: &mut [(PickableFace, Option<Anchor>)],
    members: &[Option<(usize, bool)>],
    threads: &[CutThread],
) -> Vec<Option<OfThread>> {
    let mut largest: Vec<Option<((bool, usize), usize)>> = vec![None; threads.len()];
    for (index, ((face, _), member)) in faces.iter().zip(members).enumerate() {
        if let Some((of, strip)) = *member {
            let size = (strip, face.count);
            if largest[of].is_none_or(|(most, _)| most < size) {
                largest[of] = Some((size, index));
            }
        }
    }
    let threads: Vec<Option<OfThread>> = (threads.iter().zip(largest))
        .map(|(thread, largest)| {
            let (_, stands) = largest?;
            let step = thread.step;
            Some(OfThread { stands, step })
        })
        .collect();
    for ((face, _), member) in faces.iter_mut().zip(members) {
        face.thread = member.and_then(|(of, _)| threads[of]);
    }
    threads
}

fn identity(face: &Face) -> u64 {
    Shape::from_face(face).identity_hash()
}

/// The edges of `face`, by identity.
fn rim(face: &Face) -> Vec<u64> {
    face.edges()
        .map(|edge| Shape::from_edge(&edge).identity_hash())
        .collect()
}

/// The thread every face at each edge of it belongs to, by the identity of the edge.
fn thread_edges(built: &BuiltModel, members: &HashMap<u64, (usize, bool)>) -> HashMap<u64, usize> {
    let mut around: HashMap<u64, Option<usize>> = HashMap::new();
    for face in built.shape.faces().filter(|_| !members.is_empty()) {
        let of = members.get(&identity(&face)).map(|(of, _)| *of);
        for edge in rim(&face) {
            let shared = around.entry(edge).or_insert(of);
            if *shared != of {
                *shared = None;
            }
        }
    }
    let of_one = around
        .into_iter()
        .filter_map(|(edge, of)| Some((edge, of?)));
    of_one.collect()
}

fn cylinder(face: &occara::shape::Face) -> Option<Cylinder> {
    let span = face.cylinder_span()?;
    Some(if span.boss {
        Cylinder::Boss
    } else {
        Cylinder::Hole
    })
}

/// The center of a planar or spherical face, or the middle of a cylindrical or conical face's axis.
fn face_anchor(face: &Face, planar: bool) -> Option<Anchor> {
    if planar {
        let center = modeling_module::snap::face_center(face)?;
        return Some(Anchor::Face(
            SnapKind::FaceCenter,
            [center.x, center.y, center.z],
        ));
    }
    if let Some(axes) = face.sphere_axes() {
        return Some(Anchor::Face(SnapKind::SphereCenter, axes.center));
    }
    face.revolution_axis()
        .map(|axis| Anchor::Face(SnapKind::CylinderAxis, exact(&axis.location())))
}

fn semantic_name(names: &NameRegistry, sub: &Shape) -> Option<TopoName> {
    names.name_of(sub).cloned()
}

/// The edges where the surface of a face closes, by identity.
fn seams(built: &BuiltModel) -> HashSet<u64> {
    built
        .shape
        .faces()
        .flat_map(|face| {
            face.edges()
                .filter(|edge| face.is_seam(edge))
                .map(|edge| Shape::from_edge(&edge).identity_hash())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The edges whose faces join tangentially, by identity.
fn smooth_edges(built: &BuiltModel) -> HashSet<u64> {
    let edges = built.shape.smooth_edges();
    edges.iter().map(Shape::identity_hash).collect()
}

/// The edges where one turn of a thread goes on as the next, by identity.
fn between_turns(built: &BuiltModel) -> HashSet<u64> {
    let mut strips: HashMap<u64, TopoName> = HashMap::new();
    let mut between = HashSet::new();
    for face in built.shape.faces() {
        let name = built.names.name_of(&Shape::from_face(&face));
        let Some(name) = name.filter(|name| name.thread_face().is_some()) else {
            continue;
        };
        for edge in face.edges() {
            let edge = Shape::from_edge(&edge).identity_hash();
            if let Some(other) = strips.insert(edge, name.clone()) {
                if other.same_strip(name) {
                    between.insert(edge);
                }
            }
        }
    }
    between
}

/// Triangulates `built` and its preview until meshing them only reads, keeping the triangles in
/// the model. A model placing others shares the
/// triangles their own builds made.
pub fn triangulate(built: &BuiltModel) {
    if !built.occurrences.is_empty() {
        return;
    }
    let _ = built.shape.triangulate_bounded(VIEW_DEFLECTION);
    if let Some(preview) = &built.preview {
        for shape in preview.added.iter().chain(&preview.removed) {
            let _ = shape.triangulate_bounded(VIEW_DEFLECTION);
        }
    }
}

/// Meshes `built` and keeps the mesh with it, so a page it is sent to reads the mesh back.
///
/// A model holding one already keeps it, and one placing others keeps none, since the page moves
/// the meshes of their models into place.
pub fn mesh_with(built: &BuiltModel) {
    if !built.derived.is_empty() {
        return;
    }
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
    thread_lines: Vec<Vec<glam::Vec3>>,
    unnamed: usize,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    datum_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    datum_reach: DatumReach,
    datum_axes: Vec<(uuid::Uuid, WorldLine)>,
    datum_points: Vec<(uuid::Uuid, nalgebra::Point3<f64>)>,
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
    path_start: Option<PathEnd>,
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
            thread_lines: self.thread_lines.clone(),
            unnamed: self.unnamed,
            errors: self.errors.clone(),
            warnings: self.warnings.clone(),
            notes: self.notes.clone(),
            datum_frames: self.datum_frames.clone(),
            datum_reach: self.datum_reach.clone(),
            datum_axes: self.datum_axes.clone(),
            datum_points: self.datum_points.clone(),
            parts: self.parts.clone(),
            pieces: self.pieces.clone(),
            preview: self.preview.as_ref().map(|preview| SentPreview {
                added: preview.added.edges.clone(),
                removed: preview.removed.edges.clone(),
                handle: preview.handle.clone(),
                number_handles: preview.number_handles.clone(),
                path_start: preview.path_start,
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

    /// About how many bytes the mesh takes, without the source meshes its pieces share.
    fn size(&self) -> usize {
        fn mesh(mesh: &MeshData) -> usize {
            size_of_val(&mesh.vertices[..]) + size_of_val(&mesh.indices[..])
        }
        let named = || {
            let faces = self
                .faces
                .iter()
                .map(|face| face_size(face) + around_face(face));
            let edges = self.edges.iter().map(|edge| {
                let (points, snaps) = (edge.polyline.len(), edge.snaps.len());
                edge_size(edge, points, snaps) + edge.adjacency.size()
            });
            faces.chain(edges).sum::<usize>()
                + lines_size(&self.unnamed_edges)
                + lines_size(&self.thread_lines)
        };
        // Walking every name of an assembly takes longer than moving one of its parts.
        let parts = self.pieces.iter().flat_map(|piece| &piece.parts);
        let placed = parts.map(|part| Some(part.mesh.as_ref()?.placed_size(part.depth)));
        let ghosts = self.preview.iter().flat_map(|p| [&p.added, &p.removed]);
        mesh(&self.mesh)
            + size_of_val(&self.normals[..])
            + size_of_val(&self.bodies[..])
            + placed.sum::<Option<usize>>().unwrap_or_else(named)
            + ghosts
                .map(|g| mesh(&g.mesh) + lines_size(&g.edges))
                .sum::<usize>()
    }
}

/// A copy of `list`, whose items hold no room to grow in their own lists as those read from JSON do.
fn without_room<T: Clone>(list: &[T]) -> Vec<T> {
    list.to_vec()
}

/// The bytes of `lines` with a [`glam::Vec3`] for each point.
fn lines_size<P>(lines: &[Vec<P>]) -> usize {
    let points: usize = lines.iter().map(Vec::len).sum();
    size_of_val(lines) + points * size_of::<glam::Vec3>()
}

/// The bytes of `face` but for the names around it.
fn face_size(face: &PickableFace) -> usize {
    size_of_val(face) + size_of::<FaceNames>() + face.name.heap_size()
}

fn around_face(face: &PickableFace) -> usize {
    face.adjacency.size() + face.edges.size()
}

/// The bytes of `edge` with so many `points` and `snaps` but for the names around it.
fn edge_size(edge: &PickableEdge, points: usize, snaps: usize) -> usize {
    size_of_val(edge)
        + size_of::<EdgeData>()
        + edge.name.heap_size()
        + points * size_of::<glam::Vec3>()
        + snaps * size_of::<SnapPoint>()
}

impl RichMesh {
    /// The face that stands for the thread `face` belongs to, else `face` itself.
    #[must_use]
    pub fn whole<'a>(&'a self, face: &'a PickableFace) -> &'a PickableFace {
        let stands = face.thread.and_then(|of| self.faces.get(of.stands));
        stands.unwrap_or(face)
    }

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
                path_start: preview.path_start,
            }),
            None => None,
        };
        Some(Self {
            mesh,
            bodies: bytemuck::pod_collect_to_vec(bodies),
            normals: bytemuck::pod_collect_to_vec(normals),
            faces: (sent.faces.iter())
                .map(|face| PickableFace {
                    names: Arc::new(FaceNames::clone(&face.names)),
                    ..*face
                })
                .collect(),
            edges: (sent.edges.iter())
                .map(|edge| PickableEdge(Arc::new(EdgeData::clone(edge))))
                .collect(),
            unnamed_edges: without_room(&sent.unnamed_edges),
            thread_lines: sent.thread_lines,
            unnamed: sent.unnamed,
            errors: sent.errors,
            warnings: sent.warnings,
            notes: sent.notes,
            datum_frames: sent.datum_frames,
            datum_reach: sent.datum_reach,
            datum_axes: sent.datum_axes,
            datum_points: sent.datum_points,
            parts: sent.parts,
            model: None,
            preview,
            pieces: sent.pieces,
            index: PickIndexSlot::default(),
        })
    }

    /// Where the triangles and edges lie, made on the first call.
    #[must_use]
    pub fn pick_index(&self) -> &PickIndex {
        self.index.of(self)
    }

    /// The box around every vertex, `None` for an empty mesh. It needs no [`Self::pick_index`].
    #[must_use]
    pub fn bounds(&self) -> Option<(glam::Vec3, glam::Vec3)> {
        self.index.bounds(self)
    }

    /// The first face of each step. It needs no [`Self::pick_index`].
    #[must_use]
    pub fn step_faces(&self) -> &[usize] {
        self.index.step_faces(self)
    }
}

/// How far each list of a mesh reaches.
struct Ends {
    vertices: usize,
    indices: usize,
    faces: usize,
    edges: usize,
    unnamed_edges: usize,
    thread_lines: usize,
}

impl RichMesh {
    const fn ends(&self) -> Ends {
        Ends {
            vertices: self.mesh.vertices.len(),
            indices: self.mesh.indices.len(),
            faces: self.faces.len(),
            edges: self.edges.len(),
            unnamed_edges: self.unnamed_edges.len(),
            thread_lines: self.thread_lines.len(),
        }
    }

    /// Notes what was added since `start` as one piece of `parts`.
    fn end_piece(&mut self, start: &Ends, key: u64, parts: Vec<MeshPart>) {
        let end = self.ends();
        self.pieces.push(MeshPiece {
            key,
            vertices: start.vertices..end.vertices,
            indices: start.indices..end.indices,
            edges: start.edges..end.edges,
            unnamed_edges: start.unnamed_edges..end.unnamed_edges,
            thread_lines: start.thread_lines..end.thread_lines,
            parts,
        });
    }

    /// What was added since `start` as the run of one part.
    const fn part_since(
        &self,
        start: &Ends,
        key: u64,
        source: uuid::Uuid,
        mesh: Option<Arc<SourceMesh>>,
        placement: Isometry3<f64>,
        depth: usize,
    ) -> MeshPart {
        let end = self.ends();
        MeshPart {
            key,
            source,
            mesh,
            placement,
            depth,
            vertices: start.vertices..end.vertices,
            indices: start.indices..end.indices,
            faces: start.faces..end.faces,
            edges: start.edges..end.edges,
            unnamed_edges: start.unnamed_edges..end.unnamed_edges,
            thread_lines: start.thread_lines..end.thread_lines,
        }
    }

    /// Adds the run `part` makes in `from` by placing `source` after what this holds.
    fn copy(&mut self, from: &Self, part: &MeshPart, source: &Arc<SourceMesh>) -> MeshPart {
        let start = self.ends();
        let (vertices, indices) = (part.vertices.clone(), part.indices.clone());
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
        let later = |of: OfThread| OfThread {
            stands: of.stands - part.faces.start + start.faces,
            ..of
        };
        self.faces.extend(
            from.faces[part.faces.clone()]
                .iter()
                .map(|face| PickableFace {
                    start: face.start - indices.start + start.indices,
                    thread: face.thread.map(later),
                    ..face.clone()
                }),
        );
        let edges = from.edges[part.edges.clone()].iter();
        self.edges.extend(edges.map(|edge| match edge.thread {
            // Its thread stands elsewhere among the faces of this mesh.
            Some(of) if later(of) != of => PickableEdge(Arc::new(EdgeData {
                thread: Some(later(of)),
                ..(*edge.0).clone()
            })),
            _ => edge.clone(),
        }));
        self.unnamed_edges
            .extend_from_slice(&from.unnamed_edges[part.unnamed_edges.clone()]);
        self.thread_lines
            .extend_from_slice(&from.thread_lines[part.thread_lines.clone()]);
        self.unnamed += source.unnamed;
        let source_mesh = Some(Arc::clone(source));
        self.part_since(
            &start,
            part.key,
            source.id,
            source_mesh,
            part.placement,
            part.depth,
        )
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

/// The mesh of a model placing others, each shown part they hold at any depth the mesh `source`
/// gives for its model moved into place. One that lies the same in a mesh of `before` is copied
/// from there.
pub(crate) fn placed_mesh(
    built: &BuiltModel,
    before: &[&RichMesh],
    mut source: impl FnMut(&Arc<BuiltModel>) -> Arc<SourceMesh>,
) -> RichMesh {
    let before: HashMap<u64, (&RichMesh, &MeshPart)> = before
        .iter()
        .flat_map(|mesh| {
            let parts = mesh.pieces.iter().flat_map(|piece| &piece.parts);
            parts.map(|part| (part.key, (*mesh, part)))
        })
        .collect();
    let mut first = 0;
    let mut placed = Vec::new();
    for occurrence in &built.occurrences {
        let mut leaves = Vec::new();
        for leaf in occurrence.leaves() {
            let part = &leaf.occurrence().source;
            let bodies = body_count(part);
            if leaf.shown {
                let source = source(part);
                leaves.push((leaf, first, source));
            }
            first += bodies;
        }
        if occurrence.shown {
            placed.push((occurrence.id, leaves));
        }
    }
    let count = |of: fn(&SourceMesh) -> usize| {
        let leaves = placed.iter().flat_map(|(_, leaves)| leaves);
        leaves.map(|(_, _, source)| of(source)).sum()
    };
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
        thread_lines: Vec::new(),
        unnamed: 0,
        errors: built.errors.clone(),
        warnings: built.warnings.clone(),
        notes: built.notes.clone(),
        datum_frames: built.datum_frames.clone(),
        datum_reach: built.datum_reach.clone(),
        datum_axes: built.datum_axes.clone(),
        datum_points: built.datum_points.clone(),
        parts: parts(built),
        model: None,
        preview: None,
        pieces: Vec::new(),
        index: PickIndexSlot::default(),
    };
    for (id, leaves) in placed {
        let start = mesh.ends();
        let mut hasher = std::hash::DefaultHasher::new();
        id.hash(&mut hasher);
        let mut parts = Vec::with_capacity(leaves.len());
        for (leaf, first, source) in leaves {
            let part = source.place(&leaf, &mut mesh, first, &before);
            part.key.hash(&mut hasher);
            parts.push(part);
        }
        mesh.end_piece(&start, hasher.finish(), parts);
    }
    mesh
}

/// The body id of faces outside every solid.
pub const LOOSE_FACE: u32 = u32::MAX;

/// How many body ids a mesh of `built` counts, see [`BuiltModel::body_count`].
#[must_use]
pub fn body_count(built: &BuiltModel) -> u32 {
    body_id(built.body_count())
}

/// The index of the body holding each node, hidden ones counted, [`LOOSE_FACE`] outside every body.
fn node_bodies(built: &BuiltModel, spans: &[FaceSpan], indices: &[u32], nodes: usize) -> Vec<u32> {
    let mut body_of = HashMap::new();
    for (index, solid) in built.shape_bodies().iter().enumerate() {
        let body = body_id(index);
        for face in solid.shape.faces() {
            body_of
                .entry(Shape::from_face(&face).identity_hash())
                .or_insert(body);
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
    /// The body of each node, its index among the model's bodies, or [`LOOSE_FACE`].
    bodies: Vec<u32>,
    indices: Vec<u32>,
    /// Each face without its snap, which its anchor gives where the face is placed.
    faces: Vec<(PickableFace, Option<Anchor>)>,
    /// Each edge without its polyline and snaps, which follow from these where the edge is placed.
    edges: Vec<(PickableEdge, Vec<Exact>, Option<Anchor>)>,
    unnamed_edges: Vec<Vec<Exact>>,
    thread_lines: Vec<Vec<Exact>>,
    unnamed: usize,
    /// Shared by the pick index of every mesh placing this one, made on first use.
    boxes: OnceLock<Arc<PieceBoxes>>,
    /// The bytes of its faces, edges and lines, and of the names around those, counted on first use.
    size: OnceLock<(usize, usize)>,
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

    /// About how many bytes it takes.
    #[must_use]
    pub fn size(&self) -> usize {
        size_of_val(&self.nodes[..])
            + size_of_val(&self.normals[..])
            + size_of_val(&self.bodies[..])
            + size_of_val(&self.indices[..])
            + self.placed_size(0)
            + self.sizes().1
    }

    /// About how many bytes the faces and edges of a placement of it, `depth` instances down,
    /// take. The names around them are in this mesh alone.
    fn placed_size(&self, depth: usize) -> usize {
        // Each instance on the way wraps every name in one of its own.
        let names = self.faces.len() + self.edges.len();
        self.sizes().0 + names * depth * size_of::<TopoName>()
    }

    fn sizes(&self) -> (usize, usize) {
        *self.size.get_or_init(|| {
            let faces = self.faces.iter().map(|(face, _)| face_size(face));
            let edges = self.edges.iter().map(|(edge, polyline, anchor)| {
                let snaps = anchor.map_or(0, |a| a.snaps(&point).len());
                edge_size(edge, polyline.len(), snaps)
            });
            let size = faces.chain(edges).sum::<usize>()
                + lines_size(&self.unnamed_edges)
                + lines_size(&self.thread_lines);
            let faces = self.faces.iter().map(|(face, _)| face);
            let edges = self.edges.iter().map(|(edge, ..)| edge.adjacency.size());
            (size, faces.map(around_face).chain(edges).sum())
        })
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

    /// The body of each node, its index among the model's bodies, or [`LOOSE_FACE`].
    #[must_use]
    pub fn bodies(&self) -> &[u32] {
        &self.bodies
    }

    /// The faces with a name, each with its span of [`Self::indices`].
    pub fn faces(&self) -> impl Iterator<Item = &PickableFace> {
        self.faces.iter().map(|(face, _)| face)
    }

    /// Meshes `built`, which places no others, and names its faces and edges.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub(crate) fn of(built: &BuiltModel) -> Self {
        // A shape the kernel can't mesh draws nothing, its failure logged.
        let _ = built.shape.triangulate_bounded(VIEW_DEFLECTION);
        let mapped = built.shape.mesh_mapped_with_normals(VIEW_DEFLECTION).ok();
        let mapped = mapped.as_ref();
        let nodes = mapped.map_or(&[][..], MappedMesh::vertices).to_vec();
        let indices: Vec<u32> = mapped
            .map_or(&[][..], MappedMesh::indices)
            .iter()
            .map(|i| *i as u32)
            .collect();
        let around = built.neighbors();
        let mut unnamed = 0;
        let anchors = thread_anchors(&threaded_walls(built));
        let threads = CutThread::all(&built.names, &built.shape);
        let members = thread_members(&threads);
        let mut of_threads = Vec::new();
        let mut faces = Vec::new();
        let spans = mapped.map_or_else(Vec::new, MappedMesh::face_spans);
        let bodies = node_bodies(built, &spans, &indices, nodes.len());
        for (span, face) in spans.iter().zip(built.shape.faces()) {
            let sub = Shape::from_face(&face);
            if let Some((name, fingerprint)) = built.names.live_of(&sub) {
                let planar = face.surface().as_plane().is_some();
                of_threads.push(members.get(&sub.identity_hash()).copied());
                faces.push((
                    PickableFace {
                        names: Arc::new(FaceNames {
                            name: name.clone(),
                            adjacency: around.of(&sub).into(),
                            edges: face
                                .edges()
                                .filter_map(|e| semantic_name(&built.names, &Shape::from_edge(&e)))
                                .collect::<Vec<_>>()
                                .into(),
                        }),
                        fingerprint,
                        planar,
                        axial: planar || face.revolution_axis().is_some(),
                        cylinder: cylinder(&face),
                        snap: None,
                        thread: None,
                        start: span.start,
                        count: span.count,
                    },
                    anchors
                        .get(&sub.identity_hash())
                        .copied()
                        .or_else(|| face_anchor(&face, planar)),
                ));
            } else {
                unnamed += 1;
            }
        }
        let threads = note_threads(&mut faces, &of_threads, &threads);
        let threaded = thread_edges(built, &members);
        let mut seams = seams(built);
        seams.extend(between_turns(built));
        let smooth = smooth_edges(built);
        let mut edges = Vec::new();
        let mut unnamed_edges = Vec::new();
        let polylines = mapped.map_or_else(Vec::new, MappedMesh::edge_polylines);
        for (polyline, edge) in polylines.into_iter().zip(built.shape.edges()) {
            let sub = Shape::from_edge(&edge);
            // Degenerate edges have no geometry, and seams only split a face where its surface closes, like the turns of a thread.
            if polyline.len() < 2 || seams.contains(&sub.identity_hash()) {
                continue;
            }
            if let Some((name, fingerprint)) = built.names.live_of(&sub) {
                edges.push((
                    PickableEdge(Arc::new(EdgeData {
                        name: name.clone(),
                        fingerprint,
                        adjacency: around.of(&sub).into(),
                        polyline: Vec::new(),
                        snaps: Vec::new(),
                        axial: edge.is_line() || edge.circle_axis().is_some(),
                        smooth: smooth.contains(&sub.identity_hash()),
                        thread: threaded
                            .get(&sub.identity_hash())
                            .and_then(|&of| threads[of]),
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
            thread_lines: crate::thread::lines(built, &nodes, &indices, &spans),
            nodes,
            normals: bytemuck::cast_slice(mapped.map_or(&[][..], MappedMesh::normals)).to_vec(),
            bodies,
            indices,
            faces,
            edges,
            unnamed_edges,
            unnamed,
            boxes: OnceLock::new(),
            size: OnceLock::new(),
        }
    }

    /// Where the triangles and edges lie in the model's own frame.
    pub(crate) fn boxes(&self) -> Arc<PieceBoxes> {
        let boxes = self.boxes.get_or_init(|| {
            Arc::new(PieceBoxes::new(
                self.faces().map(|face| (face.start, face.count)),
                |index| point(&self.nodes[self.indices[index] as usize]),
                self.edges
                    .iter()
                    .map(|(_, polyline, _)| polyline.iter().map(point).collect()),
            ))
        });
        Arc::clone(boxes)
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
            thread_lines: Vec::new(),
            unnamed: 0,
            errors: built.errors.clone(),
            warnings: built.warnings.clone(),
            notes: built.notes.clone(),
            datum_frames: built.datum_frames.clone(),
            datum_reach: built.datum_reach.clone(),
            datum_axes: built.datum_axes.clone(),
            datum_points: built.datum_points.clone(),
            parts: parts(built),
            model: None,
            preview: built.preview.as_ref().map(|preview| PreviewMesh {
                added: GhostMesh::of(&preview.added),
                removed: GhostMesh::cut(&preview.removed, preview.thread.as_ref()),
                handle: preview.handle.clone(),
                number_handles: preview.number_handles.clone(),
                path_start: preview.path_start,
            }),
            pieces: Vec::new(),
            index: PickIndexSlot::default(),
        };
        let start = mesh.ends();
        let part = self.add(&mut mesh, None, 0, key(&id), None);
        mesh.end_piece(&start, part.key, vec![part]);
        mesh.normals.clone_from(&self.normals);
        mesh
    }

    /// Adds this mesh where `leaf` places it to `into`, its names those of the instances leading
    /// to it, its body ids from `first`. Copied from the mesh of `before` holding the same run, if
    /// any.
    fn place(
        self: &Arc<Self>,
        leaf: &Leaf<'_>,
        into: &mut RichMesh,
        first: u32,
        before: &HashMap<u64, (&RichMesh, &MeshPart)>,
    ) -> MeshPart {
        let mut hasher = std::hash::DefaultHasher::new();
        (self.id, leaf.ids(), first).hash(&mut hasher);
        for value in leaf
            .placement
            .translation
            .vector
            .iter()
            .chain(leaf.placement.rotation.coords.iter())
        {
            value.to_bits().hash(&mut hasher);
        }
        let key = hasher.finish();
        if let Some((from, part)) = before.get(&key) {
            return into.copy(from, part, self);
        }
        self.add(into, Some(leaf), first, key, Some(Arc::clone(self)))
    }

    fn add(
        &self,
        into: &mut RichMesh,
        at: Option<&Leaf<'_>>,
        first: u32,
        key: u64,
        mesh: Option<Arc<Self>>,
    ) -> MeshPart {
        let moved = |p: &Exact| {
            at.map_or_else(
                || point(p),
                |leaf| {
                    let p = nalgebra::Point3::from(*p);
                    point(&leaf.placement.transform_point(&p).coords.into())
                },
            )
        };
        // Each assembly on the way names what its instance shows, the innermost one first.
        let path = at.map_or(&[][..], |leaf| &leaf.path);
        let ids: Arc<[uuid::Uuid]> = path.iter().map(|placing| placing.id).collect();
        let name = |n: &TopoName| placed(n, &ids);
        // Placed step by step, so it equals the one the model's names hold to the last bit.
        let fingerprint = |f: Fingerprint| {
            path.iter()
                .rev()
                .fold(f, |f, placing| f.transformed(&placing.placement))
        };
        let snaps = |anchor: Option<Anchor>| anchor.map_or_else(Vec::new, |a| a.snaps(&moved));
        let start = into.ends();
        let offset = vertex_index(start.vertices);
        into.mesh.vertices.extend(self.nodes.iter().map(moved));
        if let Some(leaf) = at {
            let rotation =
                glam::Quat::from_array(leaf.placement.rotation.coords.cast::<f32>().into());
            into.normals
                .extend(self.normals.iter().map(|&n| rotation * n));
        }
        into.bodies
            .extend(self.bodies.iter().map(|&body| match body {
                LOOSE_FACE => LOOSE_FACE,
                body => first + body,
            }));
        into.mesh
            .indices
            .extend(self.indices.iter().map(|i| offset + i));
        let earlier = into.faces.len();
        let later = |of: OfThread| OfThread {
            stands: earlier + of.stands,
            ..of
        };
        into.faces
            .extend(self.faces.iter().map(|(face, anchor)| PickableFace {
                names: Arc::new(FaceNames {
                    name: name(&face.name),
                    adjacency: face.adjacency.placed_by(&ids),
                    edges: face.edges.placed_by(&ids),
                }),
                fingerprint: fingerprint(face.fingerprint),
                planar: face.planar,
                axial: face.axial,
                cylinder: face.cylinder,
                snap: snaps(*anchor).into_iter().next(),
                thread: face.thread.map(later),
                start: start.indices + face.start,
                count: face.count,
            }));
        into.edges
            .extend(self.edges.iter().map(|(edge, polyline, anchor)| {
                PickableEdge(Arc::new(EdgeData {
                    name: name(&edge.name),
                    fingerprint: fingerprint(edge.fingerprint),
                    adjacency: edge.adjacency.placed_by(&ids),
                    polyline: polyline.iter().map(moved).collect(),
                    snaps: snaps(*anchor),
                    axial: edge.axial,
                    smooth: edge.smooth,
                    thread: edge.thread.map(later),
                }))
            }));
        into.unnamed_edges.extend(
            self.unnamed_edges
                .iter()
                .map(|polyline| polyline.iter().map(moved).collect()),
        );
        into.thread_lines.extend(
            self.thread_lines
                .iter()
                .map(|polyline| polyline.iter().map(moved).collect()),
        );
        into.unnamed += self.unnamed;
        let placement = at.map_or_else(Isometry3::identity, |leaf| leaf.placement);
        into.part_since(&start, key, self.id, mesh, placement, path.len())
    }
}

/// The key of the one piece of a part's mesh `id`.
fn key(id: &uuid::Uuid) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}
