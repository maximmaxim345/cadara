use iced::wgpu::{self, util::DeviceExt};

use super::Vertex;
use crate::viewport::{
    plane_pick::{plane_quads, PlaneCandidate},
    rich_mesh::RichMesh,
    state::{ModelingViewportState, PickMode},
};

/// Origin plane quads plus the hovered plane, drawn while choosing a sketch plane.
#[derive(Debug, Default)]
pub(super) struct PlanePickBuffers {
    pub(super) fill: Option<(wgpu::Buffer, u32)>,
    pub(super) hover: Option<(wgpu::Buffer, u32)>,
    pub(super) outline: Option<(wgpu::Buffer, u32)>,
}

impl PlanePickBuffers {
    pub(super) fn build(
        device: &wgpu::Device,
        state: &ModelingViewportState,
        mesh: &RichMesh,
    ) -> Self {
        if state.pick_mode != PickMode::Plane {
            return Self::default();
        }
        let quads = plane_quads(state.scene_bounds, mesh);
        let hovered = |c: &PlaneCandidate| state.plane_hover.as_ref() == Some(c);
        let origin: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| matches!(c, PlaneCandidate::World(_)) && !hovered(c))
            .map(|(_, q)| *q)
            .collect();
        let hover: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| hovered(c))
            .map(|(_, q)| *q)
            .collect();
        let all_origin: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| matches!(c, PlaneCandidate::World(_)))
            .map(|(_, q)| *q)
            .collect();
        Self {
            fill: datum_buffers(device, &origin).0,
            hover: datum_buffers(device, &hover).0,
            outline: datum_buffers(device, &all_origin).1,
        }
    }
}

/// Translucent fill and outline buffers of the datum quads.
#[allow(clippy::type_complexity)]
pub(super) fn datum_buffers(
    device: &wgpu::Device,
    quads: &[[glam::Vec3; 4]],
) -> (Option<(wgpu::Buffer, u32)>, Option<(wgpu::Buffer, u32)>) {
    let mut fill: Vec<Vertex> = Vec::new();
    let mut outline: Vec<Vertex> = Vec::new();
    for quad in quads {
        for i in [0usize, 1, 2, 0, 2, 3] {
            fill.push(Vertex { pos: quad[i] });
        }
        for i in 0..4usize {
            outline.push(Vertex { pos: quad[i] });
            outline.push(Vertex {
                pos: quad[(i + 1) % 4],
            });
        }
    }
    let buffer = |vertices: &[Vertex], label| {
        #[allow(clippy::cast_possible_truncation)]
        let count = vertices.len() as u32;
        (count > 0).then(|| {
            (
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytemuck::cast_slice(vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                count,
            )
        })
    };
    (
        buffer(&fill, "datum fill"),
        buffer(&outline, "datum outline"),
    )
}
