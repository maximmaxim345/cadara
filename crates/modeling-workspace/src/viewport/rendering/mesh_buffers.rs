use std::ops::Range;
use std::sync::{Arc, OnceLock};

use iced::wgpu::{self, util::DeviceExt};

use crate::viewport::rendering::vertex_bytes;
use crate::viewport::strokes::{Segment, Stroke, StrokeBuffer};
use model_mesh::rich_mesh::{MeshPiece, RichMesh};
use scene::{Geometry, Occurrence};

#[derive(Debug)]
pub(super) struct MeshBuffers {
    /// The buffers of each drawable piece, with the span of the mesh's indices it holds.
    pub(super) pieces: Vec<(Arc<PieceBuffers>, Range<u32>)>,
    /// Corresponds to [`Geometry::id`].
    pub(super) id: uuid::Uuid,
}

/// The buffers of one [`MeshPiece`], which every mesh holding the piece draws.
#[derive(Debug)]
pub(super) struct PieceBuffers {
    key: u64,
    vertex: wgpu::Buffer,
    /// The body of each vertex, which only the face pipeline reads.
    body: wgpu::Buffer,
    index: wgpu::Buffer,
    /// Every edge polyline, `None` without edges.
    pub(super) edges: Option<StrokeBuffer>,
    /// The segments of `edges`.
    segments: Vec<Segment>,
    /// The normals of the triangles beside each of `segments`, found once a cut asks.
    beside: OnceLock<Vec<Vec<glam::Vec3>>>,
}

impl MeshBuffers {
    /// The buffers of each occurrence of `geometry`, with the edges of `mesh`, its world mesh,
    /// taking those of an occurrence `kept` holds over building them again.
    pub(super) fn build(
        device: &wgpu::Device,
        geometry: &Geometry,
        mesh: &RichMesh,
        kept: impl Fn(u64) -> Option<Arc<PieceBuffers>>,
    ) -> Self {
        debug_assert_eq!(
            geometry.id(),
            mesh.mesh.id,
            "the mesh is the scene's world mesh"
        );
        let pieces = geometry
            .occurrences()
            .iter()
            .zip(&mesh.pieces)
            .filter(|(occurrence, _)| {
                !occurrence.world.vertices.is_empty() && !occurrence.world.indices.is_empty()
            })
            .map(|(occurrence, piece)| {
                debug_assert_eq!(
                    occurrence.key, piece.key,
                    "an occurrence is a piece of the mesh"
                );
                let buffers = kept(occurrence.key).unwrap_or_else(|| {
                    Arc::new(PieceBuffers::build(
                        device, geometry, occurrence, mesh, piece,
                    ))
                });
                let indices = &occurrence.world.indices;
                #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
                let span = indices.start as u32..indices.end as u32;
                (buffers, span)
            })
            .collect();
        Self {
            pieces,
            id: geometry.id(),
        }
    }

    /// The buffers of the piece `key`, if this mesh holds it.
    pub(super) fn piece(&self, key: u64) -> Option<Arc<PieceBuffers>> {
        self.pieces
            .iter()
            .find(|(piece, _)| piece.key == key)
            .map(|(piece, _)| Arc::clone(piece))
    }

    /// Whether the mesh has triangles to draw.
    pub(super) const fn drawable(&self) -> bool {
        !self.pieces.is_empty()
    }

    /// Draws every triangle with the pipeline and bind groups set.
    pub(super) fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        for (piece, span) in &self.pieces {
            piece.bind(render_pass);
            render_pass.draw_indexed(0..span.len() as u32, 0, 0..1);
        }
    }

    /// Draws the triangles of `spans`, ranges of the mesh's indices, with the pipeline and bind groups set.
    pub(super) fn draw_spans(&self, render_pass: &mut wgpu::RenderPass<'_>, spans: &[Range<u32>]) {
        for (piece, held) in &self.pieces {
            let mut bound = false;
            for span in spans {
                let (start, end) = (span.start.max(held.start), span.end.min(held.end));
                if start >= end {
                    continue;
                }
                if !bound {
                    piece.bind(render_pass);
                    bound = true;
                }
                render_pass.draw_indexed(start - held.start..end - held.start, 0, 0..1);
            }
        }
    }

    /// The segments of every edge with the normals of the triangles beside them in `mesh`, the mesh these buffers hold.
    pub(super) fn edge_segments<'a>(
        &'a self,
        mesh: &'a RichMesh,
    ) -> impl Iterator<Item = (&'a Segment, &'a [glam::Vec3])> {
        self.pieces.iter().flat_map(move |(buffers, _)| {
            let beside = mesh
                .pieces
                .iter()
                .find(|piece| piece.key == buffers.key)
                .map_or(&[][..], |piece| buffers.beside(mesh, piece));
            buffers
                .segments
                .iter()
                .enumerate()
                .map(move |(index, segment)| {
                    (segment, beside.get(index).map_or(&[][..], Vec::as_slice))
                })
        })
    }
}

impl PieceBuffers {
    /// The triangles of `occurrence` in `geometry`, and the edges of `piece`, the same piece of the world mesh `mesh`.
    fn build(
        device: &wgpu::Device,
        geometry: &Geometry,
        occurrence: &Occurrence,
        mesh: &RichMesh,
        piece: &MeshPiece,
    ) -> Self {
        let run = &occurrence.world;
        let positions = &geometry.world_positions()[run.vertices.clone()];
        let indices = local_indices(mesh, piece);
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Vertex Buffer"),
            contents: vertex_bytes(positions),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let body = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Body Buffer"),
            contents: bytemuck::cast_slice(&geometry.world_bodies()[run.vertices.clone()]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Index Buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let polylines = mesh.edges[piece.edges.clone()].iter().map(|e| &e.polyline);
        let segments: Vec<Segment> = polylines
            .chain(&mesh.unnamed_edges[piece.unnamed_edges.clone()])
            .flat_map(|polyline| Segment::polyline(polyline, Stroke::Edge.width()))
            .collect();
        let edges = StrokeBuffer::build(device, [(Stroke::Edge, segments.clone())]);

        Self {
            key: occurrence.key,
            vertex,
            body,
            index,
            edges,
            segments,
            beside: OnceLock::new(),
        }
    }

    /// The normals of the triangles beside each segment, `piece` being this piece in `mesh`.
    fn beside(&self, mesh: &RichMesh, piece: &MeshPiece) -> &[Vec<glam::Vec3>] {
        self.beside.get_or_init(|| {
            let vertices = &mesh.mesh.vertices[piece.vertices.clone()];
            let normals = side_normals(vertices, &local_indices(mesh, piece), &self.segments);
            self.segments
                .iter()
                .map(|segment| {
                    normals
                        .get(&side_key(segment.a, segment.b))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect()
        })
    }

    fn bind(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_vertex_buffer(0, self.vertex.slice(..));
        render_pass.set_vertex_buffer(1, self.body.slice(..));
        render_pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
    }
}

/// The indices of `piece`, counted from its first vertex.
fn local_indices(mesh: &RichMesh, piece: &MeshPiece) -> Vec<u32> {
    #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
    let first = piece.vertices.start as u32;
    mesh.mesh.indices[piece.indices.clone()]
        .iter()
        .map(|i| i - first)
        .collect()
}

/// A triangle side by the exact coordinates of its ends, in either order.
type SideKey = [[u32; 3]; 2];

fn side_key(a: glam::Vec3, b: glam::Vec3) -> SideKey {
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

/// The outward normals of the triangles on each side of every segment.
/// Edge polylines run through the triangulation's own points, so their
/// segments share the triangles' sides.
fn side_normals(
    vertices: &[glam::Vec3],
    indices: &[u32],
    segments: &[Segment],
) -> std::collections::HashMap<SideKey, Vec<glam::Vec3>> {
    let mut normals: std::collections::HashMap<SideKey, Vec<glam::Vec3>> = segments
        .iter()
        .map(|segment| (side_key(segment.a, segment.b), Vec::new()))
        .collect();
    let ends: std::collections::HashSet<[u32; 3]> = segments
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
        let sides = [(first, second), (second, third), (third, first)]
            .map(|(from, to)| (on_edge[from] && on_edge[to]).then_some((from, to)));
        if sides.iter().all(Option::is_none) {
            continue;
        }
        let [a, b, c] = [first, second, third].map(|i| vertices[i]);
        let normal = (b - a).cross(c - a);
        for (from, to) in sides.into_iter().flatten() {
            if let Some(beside) = normals.get_mut(&side_key(vertices[from], vertices[to])) {
                beside.push(normal);
            }
        }
    }
    normals
}
