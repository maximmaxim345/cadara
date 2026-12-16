use std::{ops::Range, sync::Arc};

use iced::wgpu::{self, util::DeviceExt};

use super::model_edges::{drawn_pieces, local_indices};
use super::vertex_bytes;
use model_mesh::rich_mesh::{MeshPiece, RichMesh};

/// The overlay layer's own copy of the triangles of the shown mesh, which the tints and the
/// veil of sketch mode draw again over the surface.
#[derive(Debug)]
pub(super) struct ModelFaces {
    /// Each drawable piece with the range of the mesh's indices it holds.
    pieces: Vec<(Arc<PieceFaces>, Range<u32>)>,
    /// Corresponds to [`model_mesh::rich_mesh::MeshData::id`].
    pub(super) id: uuid::Uuid,
}

/// The triangles of one [`MeshPiece`], which every mesh holding the piece draws.
#[derive(Debug)]
pub(super) struct PieceFaces {
    key: u64,
    vertex: wgpu::Buffer,
    /// The piece's indices, counted from its first vertex.
    index: wgpu::Buffer,
}

impl ModelFaces {
    /// The triangles of each piece of `mesh` with triangles, taking those `kept` holds over copying them again.
    pub(super) fn build(
        device: &wgpu::Device,
        mesh: &RichMesh,
        kept: impl Fn(u64) -> Option<Arc<PieceFaces>>,
    ) -> Self {
        let pieces = drawn_pieces(mesh)
            .map(|piece| {
                #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
                let held = piece.indices.start as u32..piece.indices.end as u32;
                let faces = kept(piece.key)
                    .unwrap_or_else(|| Arc::new(PieceFaces::build(device, mesh, piece)));
                (faces, held)
            })
            .collect();
        Self {
            pieces,
            id: mesh.mesh.id,
        }
    }

    /// The triangles of the piece `key`, if this mesh holds it.
    pub(super) fn piece(&self, key: u64) -> Option<Arc<PieceFaces>> {
        self.pieces
            .iter()
            .find(|(piece, _)| piece.key == key)
            .map(|(piece, _)| Arc::clone(piece))
    }

    /// Draws the triangles of `spans`, ranges of the mesh's indices, with the pipeline and bind groups set.
    pub(super) fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>, spans: &[Range<u32>]) {
        for (piece, held) in &self.pieces {
            let mut bound = false;
            for span in spans {
                let (start, end) = (span.start.max(held.start), span.end.min(held.end));
                if start >= end {
                    continue;
                }
                if !bound {
                    render_pass.set_vertex_buffer(0, piece.vertex.slice(..));
                    render_pass.set_index_buffer(piece.index.slice(..), wgpu::IndexFormat::Uint32);
                    bound = true;
                }
                render_pass.draw_indexed(start - held.start..end - held.start, 0, 0..1);
            }
        }
    }
}

impl PieceFaces {
    fn build(device: &wgpu::Device, mesh: &RichMesh, piece: &MeshPiece) -> Self {
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("overlay face vertices"),
            contents: vertex_bytes(&mesh.mesh.vertices[piece.vertices.clone()]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("overlay face indices"),
            contents: bytemuck::cast_slice(&local_indices(mesh, piece)),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            key: piece.key,
            vertex,
            index,
        }
    }
}
