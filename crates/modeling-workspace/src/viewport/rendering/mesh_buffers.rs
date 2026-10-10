use iced::wgpu::{self, util::DeviceExt};

use super::Vertex;
use crate::viewport::rich_mesh::RichMesh;

#[derive(Debug)]
pub(super) struct MeshBuffers {
    pub(super) vertex: wgpu::Buffer,
    pub(super) index: wgpu::Buffer,
    /// Line-list vertex buffer of every edge polyline.
    pub(super) edge_vertex: wgpu::Buffer,
    pub(super) edge_vertex_count: u32,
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

        // Line-list buffer of every edge polyline.
        let mut edge_vertices: Vec<Vertex> = Vec::new();
        let polylines = mesh.edges.iter().map(|e| &e.polyline);
        for polyline in polylines.chain(&mesh.unnamed_edges) {
            for pair in polyline.windows(2) {
                edge_vertices.push(Vertex { pos: pair[0] });
                edge_vertices.push(Vertex { pos: pair[1] });
            }
        }
        let edge_vertex_count = edge_vertices.len() as u32;
        // An empty buffer is invalid, keep one degenerate segment.
        if edge_vertices.is_empty() {
            edge_vertices.extend(
                [Vertex {
                    pos: glam::Vec3::ZERO,
                }; 2],
            );
        }
        let edge_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Edge Vertex Buffer"),
            contents: bytemuck::cast_slice(&edge_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            vertex,
            index,
            edge_vertex,
            edge_vertex_count,
            id: mesh.mesh.id,
        }
    }
}
