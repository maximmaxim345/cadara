use std::ops::Range;

use iced::wgpu::{self, util::DeviceExt};

use super::model_edges::drawn_pieces;
use super::vertex_bytes;
use model_mesh::rich_mesh::RichMesh;

/// Triangles of a mesh drawn again over the surface, as tints and the veil of sketch mode.
#[derive(Debug, Default)]
pub(super) struct FaceFill {
    /// The mesh and the spans of its indices the triangles are of.
    taken: Option<(uuid::Uuid, Vec<Range<u32>>)>,
    triangles: Option<(wgpu::Buffer, u32)>,
}

impl FaceFill {
    /// Takes the triangles of `spans`, ranges of `mesh`'s indices, unless it holds them already.
    pub(super) fn fit(&mut self, device: &wgpu::Device, mesh: &RichMesh, spans: &[Range<u32>]) {
        if self
            .taken
            .as_ref()
            .is_some_and(|(id, taken)| *id == mesh.mesh.id && taken == spans)
        {
            return;
        }
        let mut positions = Vec::new();
        for piece in drawn_pieces(mesh) {
            #[allow(clippy::cast_possible_truncation, reason = "indices are u32")]
            let held = piece.indices.start as u32..piece.indices.end as u32;
            for span in spans {
                let (start, end) = (span.start.max(held.start), span.end.min(held.end));
                positions.extend(
                    mesh.mesh.indices[start as usize..end.max(start) as usize]
                        .iter()
                        .map(|&i| mesh.mesh.vertices[i as usize]),
                );
            }
        }
        #[allow(clippy::cast_possible_truncation, reason = "vertex counts are u32")]
        let count = positions.len() as u32;
        self.triangles = (count > 0).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("face fill"),
                contents: vertex_bytes(&positions),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, count)
        });
        self.taken = Some((mesh.mesh.id, spans.to_vec()));
    }

    /// Draws the triangles with the pipeline and bind groups set.
    pub(super) fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        if let Some((buffer, count)) = &self.triangles {
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }
    }
}
