use std::ops::Range;
use std::sync::Arc;

use iced::wgpu::{self, util::DeviceExt};

use crate::viewport::rendering::vertex_bytes;
use scene::{Geometry, Occurrence};

#[derive(Debug)]
pub(super) struct MeshBuffers {
    /// The buffers of each drawable piece, with the span of the mesh's indices it holds.
    pub(super) pieces: Vec<(Arc<PieceBuffers>, Range<u32>)>,
    /// Corresponds to [`Geometry::id`].
    pub(super) id: uuid::Uuid,
}

/// The buffers of one occurrence, which every mesh holding the occurrence's piece draws.
#[derive(Debug)]
pub(super) struct PieceBuffers {
    key: u64,
    vertex: wgpu::Buffer,
    /// The body of each vertex, which only the face pipeline reads.
    body: wgpu::Buffer,
    index: wgpu::Buffer,
}

impl MeshBuffers {
    /// The buffers of each occurrence of `geometry`, taking those of an occurrence `kept` holds
    /// over building them again.
    pub(super) fn build(
        device: &wgpu::Device,
        geometry: &Geometry,
        kept: impl Fn(u64) -> Option<Arc<PieceBuffers>>,
    ) -> Self {
        let pieces = geometry
            .occurrences()
            .iter()
            .filter(|occurrence| {
                !occurrence.world.vertices.is_empty() && !occurrence.world.indices.is_empty()
            })
            .map(|occurrence| {
                let buffers = kept(occurrence.key)
                    .unwrap_or_else(|| Arc::new(PieceBuffers::build(device, geometry, occurrence)));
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
}

impl PieceBuffers {
    /// The triangles of `occurrence` in `geometry`.
    fn build(device: &wgpu::Device, geometry: &Geometry, occurrence: &Occurrence) -> Self {
        let run = &occurrence.world;
        let positions = &geometry.world_positions()[run.vertices.clone()];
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
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Index Buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            key: occurrence.key,
            vertex,
            body,
            index,
        }
    }

    fn bind(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_vertex_buffer(0, self.vertex.slice(..));
        render_pass.set_vertex_buffer(1, self.body.slice(..));
        render_pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
    }
}
