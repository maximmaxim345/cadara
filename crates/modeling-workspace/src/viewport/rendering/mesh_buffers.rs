use std::ops::Range;
use std::sync::Arc;

use iced::wgpu::{self, util::DeviceExt};

use crate::viewport::rendering::Vertex;
use crate::viewport::rich_mesh::{MeshPiece, RichMesh};
use crate::viewport::strokes::{Segment, Stroke, StrokeBuffer};

#[derive(Debug)]
pub(super) struct MeshBuffers {
    /// The buffers of each drawable piece, with the span of the mesh's indices it holds.
    pub(super) pieces: Vec<(Arc<PieceBuffers>, Range<u32>)>,
    /// Corresponds to [`super::MeshData::id`]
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
    /// The segments of `edges` with the normals of the triangles beside them.
    pub(super) edge_segments: Vec<(Segment, Vec<glam::Vec3>)>,
}

impl MeshBuffers {
    /// The buffers of `mesh`, taking those of a piece `kept` holds over building them again.
    pub(super) fn build(
        device: &wgpu::Device,
        mesh: &RichMesh,
        kept: impl Fn(u64) -> Option<Arc<PieceBuffers>>,
    ) -> Self {
        let pieces = mesh
            .pieces
            .iter()
            .filter(|piece| !piece.vertices.is_empty() && !piece.indices.is_empty())
            .map(|piece| {
                let buffers = kept(piece.key)
                    .unwrap_or_else(|| Arc::new(PieceBuffers::build(device, mesh, piece)));
                #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
                let span = piece.indices.start as u32..piece.indices.end as u32;
                (buffers, span)
            })
            .collect();
        Self {
            pieces,
            id: mesh.mesh.id,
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

    /// The segments of every edge with the normals of the triangles beside them.
    pub(super) fn edge_segments(&self) -> impl Iterator<Item = &(Segment, Vec<glam::Vec3>)> {
        self.pieces
            .iter()
            .flat_map(|(piece, _)| &piece.edge_segments)
    }
}

impl PieceBuffers {
    fn build(device: &wgpu::Device, mesh: &RichMesh, piece: &MeshPiece) -> Self {
        let vertices = &mesh.mesh.vertices[piece.vertices.clone()];
        #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
        let first = piece.vertices.start as u32;
        let indices: Vec<u32> = mesh.mesh.indices[piece.indices.clone()]
            .iter()
            .map(|i| i - first)
            .collect();
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Vertex Buffer"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let body = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Body Buffer"),
            contents: bytemuck::cast_slice(&mesh.bodies[piece.vertices.clone()]),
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
        let normals = side_normals(vertices, &indices, &segments);
        let edge_segments = segments
            .into_iter()
            .map(|segment| {
                let beside = normals
                    .get(&side_key(segment.a, segment.b))
                    .cloned()
                    .unwrap_or_default();
                (segment, beside)
            })
            .collect();

        Self {
            key: piece.key,
            vertex,
            body,
            index,
            edges,
            edge_segments,
        }
    }

    fn bind(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_vertex_buffer(0, self.vertex.slice(..));
        render_pass.set_vertex_buffer(1, self.body.slice(..));
        render_pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
    }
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
    vertices: &[Vertex],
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
        .map(|vertex| ends.contains(&vertex.pos.to_array().map(f32::to_bits)))
        .collect();
    for triangle in indices.as_chunks::<3>().0 {
        let [first, second, third] = triangle.map(|i| i as usize);
        let sides = [(first, second), (second, third), (third, first)]
            .map(|(from, to)| (on_edge[from] && on_edge[to]).then_some((from, to)));
        if sides.iter().all(Option::is_none) {
            continue;
        }
        let [a, b, c] = [first, second, third].map(|i| vertices[i].pos);
        let normal = (b - a).cross(c - a);
        for (from, to) in sides.into_iter().flatten() {
            if let Some(beside) = normals.get_mut(&side_key(vertices[from].pos, vertices[to].pos)) {
                beside.push(normal);
            }
        }
    }
    normals
}
