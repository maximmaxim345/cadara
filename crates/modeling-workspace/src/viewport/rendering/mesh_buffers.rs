use iced::wgpu::{self, util::DeviceExt};

use crate::viewport::rich_mesh::RichMesh;
use crate::viewport::strokes::{Segment, Stroke, StrokeBuffer};

#[derive(Debug)]
pub(super) struct MeshBuffers {
    pub(super) vertex: wgpu::Buffer,
    pub(super) index: wgpu::Buffer,
    /// Every edge polyline, `None` without edges.
    pub(super) edges: Option<StrokeBuffer>,
    /// The segments of `edges` with the normals of the triangles beside them.
    pub(super) edge_segments: Vec<(Segment, Vec<glam::Vec3>)>,
    /// Corresponds to [`super::MeshData::id`]
    pub(super) id: uuid::Uuid,
}

impl MeshBuffers {
    pub(super) fn build(device: &wgpu::Device, mesh: &RichMesh) -> Self {
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Vertex Buffer"),
            contents: bytemuck::cast_slice(&mesh.mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Index Buffer"),
            contents: bytemuck::cast_slice(&mesh.mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let polylines = mesh.edges.iter().map(|e| &e.polyline);
        let segments: Vec<Segment> = polylines
            .chain(&mesh.unnamed_edges)
            .flat_map(|polyline| Segment::polyline(polyline, Stroke::Edge.width()))
            .collect();
        let edges = StrokeBuffer::build(device, [(Stroke::Edge, segments.clone())]);
        let normals = side_normals(mesh, &segments);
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
            vertex,
            index,
            edges,
            edge_segments,
            id: mesh.mesh.id,
        }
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
    mesh: &RichMesh,
    segments: &[Segment],
) -> std::collections::HashMap<SideKey, Vec<glam::Vec3>> {
    let mut normals: std::collections::HashMap<SideKey, Vec<glam::Vec3>> = segments
        .iter()
        .map(|segment| (side_key(segment.a, segment.b), Vec::new()))
        .collect();
    for triangle in mesh.mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| mesh.mesh.vertices[i as usize].pos);
        let normal = (b - a).cross(c - a);
        for (from, to) in [(a, b), (b, c), (c, a)] {
            if let Some(beside) = normals.get_mut(&side_key(from, to)) {
                beside.push(normal);
            }
        }
    }
    normals
}
