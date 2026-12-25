use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use iced::wgpu;

use crate::viewport::overlay_layer::strokes::{Segment, Stroke, StrokeBuffer};
use model_mesh::rich_mesh::{MeshPiece, RichMesh};
use scene::clip::Clip;

/// The edges of each drawable piece of a mesh.
#[derive(Debug)]
pub(super) struct ModelEdges {
    pieces: Vec<Arc<PieceEdges>>,
    /// Corresponds to [`model_mesh::rich_mesh::MeshData::id`].
    pub(super) id: uuid::Uuid,
}

/// The edges of one [`MeshPiece`], which every mesh holding the piece draws.
#[derive(Debug)]
pub(super) struct PieceEdges {
    key: u64,
    /// Every edge polyline, `None` without edges.
    strokes: Option<StrokeBuffer>,
    /// The lines of cosmetic threads, which a cut never hides, `None` without any.
    threads: Option<StrokeBuffer>,
    /// The segments of `strokes`.
    segments: Vec<Segment>,
    /// The triangles beside each of `segments`, found once a cut asks.
    beside: OnceLock<Vec<Vec<Beside>>>,
}

/// A triangle with a side on an edge's segment.
#[derive(Debug, Clone, Copy)]
pub(super) struct Beside {
    /// The way out of the body, of any length.
    pub(super) normal: glam::Vec3,
    /// The corner off the segment.
    third: glam::Vec3,
}

impl ModelEdges {
    /// The edges of each piece of `mesh` with triangles, taking those `kept` holds over building them again.
    pub(super) fn build(
        device: &wgpu::Device,
        mesh: &RichMesh,
        kept: impl Fn(u64) -> Option<Arc<PieceEdges>>,
    ) -> Self {
        let pieces = drawn_pieces(mesh)
            .map(|piece| {
                kept(piece.key).unwrap_or_else(|| Arc::new(PieceEdges::build(device, mesh, piece)))
            })
            .collect();
        Self {
            pieces,
            id: mesh.mesh.id,
        }
    }

    /// The edges of the piece `key`, if this mesh holds it.
    pub(super) fn piece(&self, key: u64) -> Option<Arc<PieceEdges>> {
        self.pieces
            .iter()
            .find(|piece| piece.key == key)
            .map(Arc::clone)
    }

    /// Whether the model has triangles to draw.
    pub(super) const fn drawable(&self) -> bool {
        !self.pieces.is_empty()
    }

    /// The edge strokes of every piece.
    pub(super) fn strokes(&self) -> impl Iterator<Item = &StrokeBuffer> {
        self.pieces
            .iter()
            .filter_map(|piece| piece.strokes.as_ref())
    }

    /// The thread lines of every piece.
    pub(super) fn threads(&self) -> impl Iterator<Item = &StrokeBuffer> {
        self.pieces
            .iter()
            .filter_map(|piece| piece.threads.as_ref())
    }

    /// The segments on a plane of `clip` that bound only what it removes, as where a removed body
    /// touches a kept one.
    pub(super) fn cut_away(&self, mesh: &RichMesh, clip: &Clip) -> HashSet<SideKey> {
        let on_plane = || {
            self.segments(mesh)
                .filter(|(segment, beside)| {
                    !beside.is_empty() && clip.touches([segment.a, segment.b])
                })
                .map(|(segment, beside)| {
                    let reaches = beside.iter().any(|triangle| {
                        clip.reaches([segment.a, segment.b, triangle.third], triangle.normal)
                    });
                    (side_key(segment.a, segment.b), reaches)
                })
        };
        // The two bodies' edges often coincide, and the kept one's stays.
        let kept: HashSet<_> = on_plane().filter(|(_, kept)| *kept).map(|e| e.0).collect();
        on_plane()
            .map(|(key, _)| key)
            .filter(|key| !kept.contains(key))
            .collect()
    }

    /// The segments of every edge with the triangles beside them in `mesh`, the mesh these edges are of.
    pub(super) fn segments<'a>(
        &'a self,
        mesh: &'a RichMesh,
    ) -> impl Iterator<Item = (&'a Segment, &'a [Beside])> {
        self.pieces.iter().flat_map(move |edges| {
            let beside = mesh
                .pieces
                .iter()
                .find(|piece| piece.key == edges.key)
                .map_or(&[][..], |piece| edges.beside(mesh, piece));
            edges
                .segments
                .iter()
                .enumerate()
                .map(move |(index, segment)| {
                    (segment, beside.get(index).map_or(&[][..], Vec::as_slice))
                })
        })
    }
}

/// The pieces of `mesh` with triangles, the ones the model draws.
pub(super) fn drawn_pieces(mesh: &RichMesh) -> impl Iterator<Item = &MeshPiece> {
    mesh.pieces
        .iter()
        .filter(|piece| !piece.vertices.is_empty() && !piece.indices.is_empty())
}

impl PieceEdges {
    fn build(device: &wgpu::Device, mesh: &RichMesh, piece: &MeshPiece) -> Self {
        let polylines = mesh.edges[piece.edges.clone()].iter().map(|e| &e.polyline);
        let segments: Vec<Segment> = polylines
            .chain(&mesh.unnamed_edges[piece.unnamed_edges.clone()])
            .flat_map(|polyline| Segment::polyline(polyline, Stroke::Edge.width()))
            .collect();
        let strokes = StrokeBuffer::build(device, [(Stroke::Edge, segments.clone())]);
        let threads = mesh.thread_lines[piece.thread_lines.clone()]
            .iter()
            .flat_map(|polyline| Segment::polyline(polyline, Stroke::Edge.width()))
            .collect();
        let threads = StrokeBuffer::build(device, [(Stroke::Edge, threads)]);
        Self {
            key: piece.key,
            strokes,
            threads,
            segments,
            beside: OnceLock::new(),
        }
    }

    /// The triangles beside each segment, `piece` being this piece in `mesh`.
    fn beside(&self, mesh: &RichMesh, piece: &MeshPiece) -> &[Vec<Beside>] {
        self.beside.get_or_init(|| {
            let vertices = &mesh.mesh.vertices[piece.vertices.clone()];
            let sides = triangles_on(vertices, &local_indices(mesh, piece), &self.segments);
            self.segments
                .iter()
                .map(|segment| {
                    sides
                        .get(&side_key(segment.a, segment.b))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect()
        })
    }
}

/// The indices of `piece`, counted from its first vertex.
pub(super) fn local_indices(mesh: &RichMesh, piece: &MeshPiece) -> Vec<u32> {
    #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
    let first = piece.vertices.start as u32;
    mesh.mesh.indices[piece.indices.clone()]
        .iter()
        .map(|i| i - first)
        .collect()
}

/// A triangle side by the exact coordinates of its ends, in either order.
pub(super) type SideKey = [[u32; 3]; 2];

pub(super) fn side_key(a: glam::Vec3, b: glam::Vec3) -> SideKey {
    let (a, b) = (
        a.to_array().map(f32::to_bits),
        b.to_array().map(f32::to_bits),
    );
    if a <= b {
        [a, b]
    } else {
        [b, a]
    }
}

/// The triangles on each side of every segment.
/// Edge polylines run through the triangulation's own points, so their
/// segments share the triangles' sides.
fn triangles_on(
    vertices: &[glam::Vec3],
    indices: &[u32],
    segments: &[Segment],
) -> HashMap<SideKey, Vec<Beside>> {
    let mut on: HashMap<SideKey, Vec<Beside>> = segments
        .iter()
        .map(|segment| (side_key(segment.a, segment.b), Vec::new()))
        .collect();
    let ends: HashSet<[u32; 3]> = segments
        .iter()
        .flat_map(|segment| [segment.a, segment.b])
        .map(|end| end.to_array().map(f32::to_bits))
        .collect();
    let on_edge: Vec<bool> = vertices
        .iter()
        .map(|vertex| ends.contains(&vertex.to_array().map(f32::to_bits)))
        .collect();
    for triangle in indices.as_chunks::<3>().0 {
        let [first, second, third] = triangle.map(|i| i as usize);
        let sides = [
            (first, second, third),
            (second, third, first),
            (third, first, second),
        ]
        .map(|side| (on_edge[side.0] && on_edge[side.1]).then_some(side));
        if sides.iter().all(Option::is_none) {
            continue;
        }
        let [a, b, c] = [first, second, third].map(|i| vertices[i]);
        let normal = (b - a).cross(c - a);
        for (from, to, off) in sides.into_iter().flatten() {
            if let Some(beside) = on.get_mut(&side_key(vertices[from], vertices[to])) {
                beside.push(Beside {
                    normal,
                    third: vertices[off],
                });
            }
        }
    }
    on
}
