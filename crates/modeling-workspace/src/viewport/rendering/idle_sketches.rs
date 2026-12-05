use iced::wgpu::{self, util::DeviceExt};
use uuid::Uuid;

use super::Vertex;
use crate::viewport::{
    state::{ModelingViewportState, PickMode},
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

/// Strokes of the idle sketches drawn through the model, highlighted when hovered or picked.
pub(super) fn idle_through_strokes(
    device: &wgpu::Device,
    sketch: &crate::viewport::sketch_overlay::SketchDrawData,
    state: &ModelingViewportState,
) -> Option<StrokeBuffer> {
    let strokes = sketch
        .idle_curve_ids
        .iter()
        .zip(&sketch.idle_curves)
        .filter(|((step, _), _)| state.sees_through(*step))
        .map(|(id, polyline)| {
            let stroke = if state.picked_curves.contains(id) {
                Stroke::Selected
            } else if state.hovered_curve.as_ref() == Some(id)
                || state
                    .box_drag
                    .as_ref()
                    .is_some_and(|b| b.picks.curves.contains(id))
            {
                Stroke::Hovered
            } else {
                Stroke::Idle
            };
            (
                stroke,
                Segment::polyline(polyline, stroke.width()).collect(),
            )
        });
    let points = sketch
        .idle_points
        .iter()
        .filter(|(step, ..)| state.sees_through(*step))
        .filter_map(|(sketch_id, point_id, at)| {
            let stroke = point_stroke(state, *sketch_id, *point_id)?;
            Some((
                stroke,
                vec![Segment {
                    a: *at,
                    b: *at,
                    width: stroke.dot_width(),
                }],
            ))
        });
    StrokeBuffer::build(device, strokes.chain(points))
}

/// How a point of a shown sketch draws outside sketch mode, `None` when it draws nothing.
fn point_stroke(state: &ModelingViewportState, sketch_id: Uuid, point_id: Uuid) -> Option<Stroke> {
    let picked = state.picked_points.iter().any(|p| {
        matches!(p, crate::viewport::state::PointPick::Sketch { sketch, point }
            if *sketch == sketch_id && *point == point_id)
    });
    let boxed = state
        .box_drag
        .as_ref()
        .is_some_and(|b| b.picks.points.contains(&(sketch_id, point_id)));
    if picked {
        Some(Stroke::Selected)
    } else if boxed {
        Some(Stroke::Hovered)
    } else if state.pick_mode == PickMode::Points {
        // A field picking sketch points shows every point it can take.
        Some(Stroke::Sketch)
    } else {
        None
    }
}

/// Why a region is filled, which sets its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fill {
    /// A region of the selected sketch.
    Shown,
    Hovered,
    /// The hovered region of the selected sketch, standing out from its other regions.
    HoveredShown,
    Picked,
}

/// A draw range of region fills.
#[derive(Debug)]
pub(super) struct FillRange {
    pub(super) range: std::ops::Range<u32>,
    pub(super) fill: Fill,
    /// Its sketch draws through the model.
    pub(super) through: bool,
}

/// A triangle list buffer with per-region draw ranges.
pub(super) type RegionFills = (wgpu::Buffer, Vec<FillRange>);

/// Triangle fills of the idle sketch regions under the cursor or picked,
/// and of every region of the selected sketch.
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
        let selected = state.selected_sketch == Some(*step);
        let fill = match (picked, hovered, selected) {
            (true, _, _) => Fill::Picked,
            (false, true, true) => Fill::HoveredShown,
            (false, true, false) => Fill::Hovered,
            (false, false, true) => Fill::Shown,
            (false, false, false) => continue,
        };
        let start = vertices.len() as u32;
        vertices.extend(mesh.indices.iter().map(|i| Vertex {
            pos: mesh.vertices[*i as usize],
        }));
        ranges.push(FillRange {
            range: start..vertices.len() as u32,
            fill,
            through: state.sees_through(*step),
        });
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
        } else if state.hovered_curve.as_ref() == Some(id)
            || state
                .box_drag
                .as_ref()
                .is_some_and(|b| b.picks.curves.contains(id))
        {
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
        let Some(stroke) = point_stroke(state, *sketch_id, *point_id) else {
            continue;
        };
        strokes.push((
            stroke,
            vec![Segment {
                a: *at,
                b: *at,
                width: stroke.dot_width(),
            }],
        ));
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
