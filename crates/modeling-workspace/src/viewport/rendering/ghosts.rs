use iced::wgpu::{self, util::DeviceExt};

use super::{vertex_bytes, Vertex};
use crate::viewport::rich_mesh::GhostMesh;

/// GPU buffers of one preview volume and its edges.
#[derive(Debug)]
pub(super) struct GhostBuffers {
    pub(super) vertex: wgpu::Buffer,
    pub(super) index: wgpu::Buffer,
    pub(super) index_count: u32,
    pub(super) edge_vertex: Option<(wgpu::Buffer, u32)>,
    /// Corresponds to [`crate::viewport::rich_mesh::MeshData::id`]
    pub(super) id: uuid::Uuid,
}

impl GhostBuffers {
    /// Buffers of `ghost`, `None` when it has no triangles.
    pub(super) fn build(device: &wgpu::Device, ghost: &GhostMesh) -> Option<Self> {
        if ghost.mesh.indices.is_empty() {
            return None;
        }
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview volume vertices"),
            contents: vertex_bytes(&ghost.mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview volume indices"),
            contents: bytemuck::cast_slice(&ghost.mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let lines: Vec<Vertex> = ghost
            .edges
            .iter()
            .flat_map(|polyline| polyline.windows(2))
            .flat_map(|pair| [Vertex { pos: pair[0] }, Vertex { pos: pair[1] }])
            .collect();
        let edge_vertex = (!lines.is_empty()).then(|| {
            (
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("preview volume edges"),
                    contents: bytemuck::cast_slice(&lines),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                lines.len() as u32,
            )
        });
        Some(Self {
            vertex,
            index,
            index_count: ghost.mesh.indices.len() as u32,
            edge_vertex,
            id: ghost.mesh.id,
        })
    }
}
