use std::sync::Arc;

use iced::wgpu::{self, util::DeviceExt};

use crate::viewport::rendering::{normals::pack_normal, vertex_bytes};
use glam::DAffine3;
use scene::{Geometry, Run};

#[derive(Debug)]
pub(super) struct MeshBuffers {
    pieces: Vec<Piece>,
    /// Corresponds to [`Geometry::id`].
    pub(super) id: uuid::Uuid,
}

#[derive(Debug)]
struct Piece {
    buffers: Arc<PieceBuffers>,
    index_count: u32,
}

/// The buffers of one instance of the shown document, which every mesh holding it where it stands draws.
#[derive(Debug)]
pub(super) struct PieceBuffers {
    key: u64,
    vertex: wgpu::Buffer,
    /// The body of each vertex, which only the face pipelines read.
    body: wgpu::Buffer,
    /// The packed shading normal of each vertex, which only the face pipelines read.
    normal: wgpu::Buffer,
    index: wgpu::Buffer,
}

impl MeshBuffers {
    /// The buffers of each instance of `geometry`, taking those of an instance `kept` holds
    /// over building them again.
    pub(super) fn build(
        device: &wgpu::Device,
        geometry: &Geometry,
        kept: impl Fn(u64) -> Option<Arc<PieceBuffers>>,
    ) -> Self {
        let pieces = geometry
            .instances()
            .filter(|(_, run)| !run.vertices.is_empty() && !run.indices.is_empty())
            .map(|(key, run)| {
                let buffers = kept(key).unwrap_or_else(|| {
                    Arc::new(PieceBuffers::build(device, geometry, key, &run, None))
                });
                Piece::new(buffers, &run)
            })
            .collect();
        Self {
            pieces,
            id: geometry.id(),
        }
    }

    /// The buffers of each instance of `geometry` with its positions and normals moved by
    /// `transform`, sharing none with other meshes.
    pub(super) fn moved(device: &wgpu::Device, geometry: &Geometry, transform: DAffine3) -> Self {
        let pieces = geometry
            .instances()
            .filter(|(_, run)| !run.vertices.is_empty() && !run.indices.is_empty())
            .map(|(key, run)| {
                let buffers = PieceBuffers::build(device, geometry, key, &run, Some(transform));
                Piece::new(Arc::new(buffers), &run)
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
            .find(|piece| piece.buffers.key == key)
            .map(|piece| Arc::clone(&piece.buffers))
    }

    /// Whether the mesh has triangles to draw.
    pub(super) const fn drawable(&self) -> bool {
        !self.pieces.is_empty()
    }

    /// Draws each instance.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for piece in &self.pieces {
            piece.buffers.bind(pass);
            pass.draw_indexed(0..piece.index_count, 0, 0..1);
        }
    }
}

impl Piece {
    fn new(buffers: Arc<PieceBuffers>, run: &Run) -> Self {
        Self {
            buffers,
            index_count: u32::try_from(run.indices.len()).expect("the piece fits in a draw call"),
        }
    }
}

impl PieceBuffers {
    /// The triangles of `run` in `geometry`, moved by `moved` when given.
    fn build(
        device: &wgpu::Device,
        geometry: &Geometry,
        key: u64,
        run: &Run,
        moved: Option<DAffine3>,
    ) -> Self {
        let positions = &geometry.world_positions()[run.vertices.clone()];
        let moved_positions: Option<Vec<glam::Vec3>> = moved.map(|transform| {
            positions
                .iter()
                .map(|p| transform.transform_point3(p.as_dvec3()).as_vec3())
                .collect()
        });
        let positions = moved_positions.as_deref().unwrap_or(positions);
        #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
        let first = run.vertices.start as u32;
        let indices: Vec<u32> = geometry.world_indices()[run.indices.clone()]
            .iter()
            .map(|i| i - first)
            .collect();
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
        let normals: Vec<u32> = geometry.world_normals()[run.vertices.clone()]
            .iter()
            .map(|&normal| {
                pack_normal(moved.map_or(normal, |transform| {
                    transform.transform_vector3(normal.as_dvec3()).as_vec3()
                }))
            })
            .collect();
        let normal = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Normal Buffer"),
            contents: bytemuck::cast_slice(&normals),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Index Buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            key,
            vertex,
            body,
            normal,
            index,
        }
    }

    fn bind(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_vertex_buffer(0, self.vertex.slice(..));
        render_pass.set_vertex_buffer(1, self.body.slice(..));
        render_pass.set_vertex_buffer(2, self.normal.slice(..));
        render_pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
    }
}
