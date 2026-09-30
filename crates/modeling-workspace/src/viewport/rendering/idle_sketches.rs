use iced::wgpu::{self, util::DeviceExt};

use super::Vertex;
use crate::viewport::{
    state::ModelingViewportState,
    strokes::{Segment, Stroke, StrokeBuffer},
};

pub(super) fn idle_strokes(
    device: &wgpu::Device,
    idle_curves: &[Vec<glam::Vec3>],
) -> Option<StrokeBuffer> {
    let segments = idle_curves
        .iter()
        .flat_map(|polyline| Segment::polyline(polyline, Stroke::Idle.width()))
        .collect();
    StrokeBuffer::build(device, [(Stroke::Idle, segments)])
}

/// A triangle list buffer with per-region draw ranges, flagged when picked.
pub(super) type RegionFills = (wgpu::Buffer, Vec<(std::ops::Range<u32>, bool)>);

/// Triangle fills of the idle sketch regions under the cursor or picked.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn idle_region_fills(
    device: &wgpu::Device,
    sketch: &crate::viewport::sketch_overlay::SketchDrawData,
    state: &ModelingViewportState,
) -> Option<RegionFills> {
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut ranges = Vec::new();
    for (step, mesh) in &sketch.idle_regions {
        let picked = state
            .picked_regions
            .iter()
            .any(|(s, r)| s == step && r.boundary == mesh.boundary);
        let hovered = state
            .hovered_region
            .as_ref()
            .is_some_and(|(s, boundary)| s == step && *boundary == mesh.boundary);
        if !picked && !hovered {
            continue;
        }
        let start = vertices.len() as u32;
        vertices.extend(mesh.indices.iter().map(|i| Vertex {
            pos: mesh.vertices[*i as usize],
        }));
        ranges.push((start..vertices.len() as u32, picked));
    }
    (!vertices.is_empty()).then(|| {
        (
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("idle region fills"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            ranges,
        )
    })
}

/// Highlight strokes of the hovered and picked idle curves and points.
pub(super) fn idle_pick_strokes(
    device: &wgpu::Device,
    sketch: &crate::viewport::sketch_overlay::SketchDrawData,
    state: &ModelingViewportState,
) -> Option<StrokeBuffer> {
    let mut strokes: Vec<(Stroke, Vec<Segment>)> = Vec::new();
    for (id, polyline) in sketch.idle_curve_ids.iter().zip(&sketch.idle_curves) {
        let stroke = if state.picked_curves.contains(id) {
            Stroke::Selected
        } else if state.hovered_curve.as_ref() == Some(id) {
            Stroke::Hovered
        } else {
            continue;
        };
        strokes.push((
            stroke,
            Segment::polyline(polyline, stroke.width()).collect(),
        ));
    }
    for (sketch_id, point_id, at) in &sketch.idle_points {
        let picked = state.picked_points.iter().any(|p| {
            matches!(p, crate::viewport::state::PointPick::Sketch { sketch, point }
                if sketch == sketch_id && point == point_id)
        });
        if picked {
            strokes.push((
                Stroke::Selected,
                vec![Segment {
                    a: *at,
                    b: *at,
                    width: Stroke::Selected.dot_width(),
                }],
            ));
        }
    }
    for pick in &state.picked_points {
        if let crate::viewport::state::PointPick::Face { at, .. } = pick {
            #[allow(clippy::cast_possible_truncation)]
            let at = glam::Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32);
            strokes.push((
                Stroke::Selected,
                vec![Segment {
                    a: at,
                    b: at,
                    width: Stroke::Selected.dot_width(),
                }],
            ));
        }
    }
    StrokeBuffer::build(device, strokes)
}
