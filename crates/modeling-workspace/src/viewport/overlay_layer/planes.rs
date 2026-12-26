use iced::wgpu::{self, util::DeviceExt};

use super::{
    strokes::{Segment, Stroke, StrokeBuffer},
    Vertex,
};
use crate::viewport::{
    axis_pick::AxisCandidate,
    plane_pick::{plane_quads, PlaneCandidate},
    state::{ModelingViewportState, PickMode},
};
use model_mesh::rich_mesh::RichMesh;

/// Origin plane quads plus the hovered and the held plane, drawn while choosing a
/// plane, the hovered datum while choosing an axis, and the hovered and selected datums
/// in plain selection and Measure, and the plane the open step keeps in any of them.
#[derive(Debug, Default)]
pub(super) struct PlanePickBuffers {
    pub(super) fill: Option<(wgpu::Buffer, u32)>,
    pub(super) picked: Option<(wgpu::Buffer, u32)>,
    pub(super) hover: Option<(wgpu::Buffer, u32)>,
    pub(super) outline: Option<(wgpu::Buffer, u32)>,
    pub(super) kept: Option<(wgpu::Buffer, u32)>,
    pub(super) kept_outline: Option<StrokeBuffer>,
}

impl PlanePickBuffers {
    pub(super) fn build(
        device: &wgpu::Device,
        state: &ModelingViewportState,
        mesh: &RichMesh,
    ) -> Self {
        let quads = plane_quads(state, mesh);
        let kept = state.inbox.step_picks.plane.as_ref();
        let kept = kept.and_then(|kept| quads.iter().find(|(c, _)| c == kept));
        let kept_outline = kept.and_then(|(_, [a, b, c, d])| {
            let corners = [*a, *b, *c, *d, *a];
            let border = Segment::polyline(&corners, Stroke::Outline.width()).collect();
            StrokeBuffer::build(device, [(Stroke::Outline, border)])
        });
        let fill = kept.filter(|(c, _)| state.view.plane_hover.as_ref() != Some(c));
        Self {
            kept: fill.and_then(|(_, quad)| datum_buffers(device, std::slice::from_ref(quad)).0),
            kept_outline,
            ..Self::offered(device, state, &quads)
        }
    }

    /// The buffers of the planes the pick mode offers and the field that picks holds.
    fn offered(
        device: &wgpu::Device,
        state: &ModelingViewportState,
        quads: &[(PlaneCandidate, [glam::Vec3; 4])],
    ) -> Self {
        if state.inbox.pick_mode == PickMode::Axis {
            let hover: Vec<[glam::Vec3; 4]> = quads
                .iter()
                .filter(|(c, _)| match (c, &state.view.axis_hover) {
                    (PlaneCandidate::Datum(id), Some(AxisCandidate::Datum(hovered))) => {
                        id == hovered
                    }
                    _ => false,
                })
                .map(|(_, q)| *q)
                .collect();
            return Self {
                hover: datum_buffers(device, &hover).0,
                ..Self::default()
            };
        }
        if matches!(
            state.inbox.pick_mode,
            PickMode::Normal | PickMode::Measure | PickMode::FacesOrDatums
        ) {
            let hovered = |c: &PlaneCandidate| state.view.plane_hover.as_ref() == Some(c);
            let quads_where = |keep: &dyn Fn(&PlaneCandidate) -> bool| -> Vec<[glam::Vec3; 4]> {
                quads
                    .iter()
                    .filter(|(c, _)| keep(c))
                    .map(|(_, q)| *q)
                    .collect()
            };
            let picked = quads_where(&|c| {
                matches!(c, PlaneCandidate::Datum(id) if state.view.selected_datums.contains(id))
                    && !hovered(c)
            });
            let hover = quads_where(&|c| matches!(c, PlaneCandidate::Datum(_)) && hovered(c));
            return Self {
                picked: datum_buffers(device, &picked).0,
                hover: datum_buffers(device, &hover).0,
                ..Self::default()
            };
        }
        if !state.inbox.pick_mode.offers_planes() {
            return Self::default();
        }
        let hovered = |c: &PlaneCandidate| state.view.plane_hover.as_ref() == Some(c);
        let held = |c: &PlaneCandidate| state.inbox.held_plane.as_ref() == Some(c);
        let kept = |c: &PlaneCandidate| state.inbox.step_picks.plane.as_ref() == Some(c);
        let origin: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| {
                matches!(c, PlaneCandidate::World(_)) && !hovered(c) && !held(c) && !kept(c)
            })
            .map(|(_, q)| *q)
            .collect();
        let picked: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| held(c) && !hovered(c) && !kept(c))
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
            picked: datum_buffers(device, &picked).0,
            hover: datum_buffers(device, &hover).0,
            outline: datum_buffers(device, &all_origin).1,
            ..Self::default()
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
