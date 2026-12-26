use iced::wgpu::{self, util::DeviceExt};
use uuid::Uuid;

use super::{sketch_overlay::CONSTRUCTION_DASH_PX, Vertex};
use crate::viewport::{
    axis_pick::AxisCandidate,
    overlay_layer::strokes::{Segment, Stroke, StrokeBuffer},
    sketch_overlay::SketchDrawData,
    state::{ModelingViewportState, PickMode},
};

pub(super) fn idle_strokes(
    device: &wgpu::Device,
    sketch: &SketchDrawData,
    world_per_px: f32,
) -> Option<StrokeBuffer> {
    let points = sketch
        .idle_points
        .iter()
        .filter(|(step, point, _)| sketch.idle_lone.contains(&(*step, *point)))
        .map(|(.., at)| Segment {
            a: *at,
            b: *at,
            width: Stroke::Idle.dot_width(),
        });
    let segments = (0..sketch.idle_curves.len())
        .flat_map(|i| curve_segments(sketch, i, Stroke::Idle.width(), world_per_px))
        .chain(points)
        .collect();
    let datums = sketch
        .datum_axes
        .iter()
        .flat_map(|(_, ends)| axis_segments(ends, Stroke::Datum, world_per_px))
        .chain(
            sketch
                .datum_points
                .iter()
                .map(|(_, at)| dot(*at, Stroke::Datum)),
        )
        .collect();
    StrokeBuffer::build(device, [(Stroke::Idle, segments), (Stroke::Datum, datums)])
}

const fn dot(at: glam::Vec3, stroke: Stroke) -> Segment {
    Segment {
        a: at,
        b: at,
        width: stroke.dot_width(),
    }
}

/// Dash and gap length of a datum axis in logical pixels, longer than a construction curve's.
const DATUM_DASH_PX: f32 = 14.0;

fn axis_segments(ends: &[glam::Vec3; 2], stroke: Stroke, world_per_px: f32) -> Vec<Segment> {
    Segment::dashed(ends, stroke.width(), DATUM_DASH_PX * world_per_px)
}

/// Segments of idle curve `i`, dashed like in sketch mode for a construction curve.
fn curve_segments(
    sketch: &SketchDrawData,
    i: usize,
    width: f32,
    world_per_px: f32,
) -> Vec<Segment> {
    let polyline = &sketch.idle_curves[i];
    if sketch.idle_construction.get(i).copied().unwrap_or(false) {
        Segment::dashed(polyline, width, CONSTRUCTION_DASH_PX * world_per_px)
    } else {
        Segment::polyline(polyline, width).collect()
    }
}

/// Strokes of the idle sketches drawn through the model, highlighted when hovered or picked.
pub(super) fn idle_through_strokes(
    device: &wgpu::Device,
    sketch: &SketchDrawData,
    state: &ModelingViewportState,
    world_per_px: f32,
) -> Option<StrokeBuffer> {
    let strokes = sketch
        .idle_curve_ids
        .iter()
        .enumerate()
        .filter(|(_, (step, _))| state.sees_through(*step))
        .map(|(i, id)| {
            let stroke = if state.inbox.step_picks.curves.contains(id) {
                Stroke::Outline
            } else if state.view.picked_curves.contains(id) {
                Stroke::Selected
            } else if state.view.hovered_curve.as_ref() == Some(id)
                || state
                    .tools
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
                curve_segments(sketch, i, stroke.width(), world_per_px),
            )
        });
    let points = sketch
        .idle_points
        .iter()
        .filter(|(step, ..)| state.sees_through(*step))
        .filter_map(|(sketch_id, point_id, at)| {
            let stroke = point_stroke(state, sketch, *sketch_id, *point_id).or_else(|| {
                sketch
                    .idle_lone
                    .contains(&(*sketch_id, *point_id))
                    .then_some(Stroke::Idle)
            })?;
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
fn point_stroke(
    state: &ModelingViewportState,
    draw: &SketchDrawData,
    sketch_id: Uuid,
    point_id: Uuid,
) -> Option<Stroke> {
    let takes = match state.inbox.pick_mode {
        PickMode::Points | PickMode::ExactPoints | PickMode::Center => true,
        PickMode::Sections => draw.idle_sections.contains(&(sketch_id, point_id)),
        _ => false,
    };
    let picked = state.view.picked_points.iter().any(|p| {
        matches!(p, crate::viewport::state::PointPick::Sketch { sketch, point }
            if *sketch == sketch_id && *point == point_id)
    });
    let boxed = state
        .tools
        .box_drag
        .as_ref()
        .is_some_and(|b| b.picks.points.contains(&(sketch_id, point_id)));
    if picked {
        Some(Stroke::Selected)
    } else if boxed {
        Some(Stroke::Hovered)
    } else if takes {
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
            .view
            .picked_regions
            .iter()
            .chain(&state.inbox.step_picks.regions)
            .any(|(s, r)| s == step && r.boundary == mesh.boundary);
        let hovered = state.inbox.step_highlight.contains(step)
            || state
                .view
                .hovered_region
                .as_ref()
                .is_some_and(|(s, boundary)| s == step && *boundary == mesh.boundary);
        let selected = state.view.selected_sketch == Some(*step);
        let fill = match (picked, hovered, selected) {
            (true, _, _) => Fill::Picked,
            (false, true, true) => Fill::HoveredShown,
            (false, true, false) => Fill::Hovered,
            (false, false, true) => Fill::Shown,
            (false, false, false) => continue,
        };
        let start = vertices.len() as u32;
        vertices.extend(mesh.fill.indices.iter().map(|i| Vertex {
            pos: mesh.fill.vertices[*i as usize],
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

/// Highlight strokes of the hovered and picked idle curves and points and of the hovered datum axis and point.
pub(super) fn idle_pick_strokes(
    device: &wgpu::Device,
    sketch: &SketchDrawData,
    state: &ModelingViewportState,
    world_per_px: f32,
) -> Option<StrokeBuffer> {
    let mut strokes: Vec<(Stroke, Vec<Segment>)> = Vec::new();
    for (i, id) in sketch.idle_curve_ids.iter().enumerate() {
        let stroke = if state.inbox.step_picks.curves.contains(id) {
            Stroke::Outline
        } else if state.view.picked_curves.contains(id) {
            Stroke::Selected
        } else if state.view.hovered_curve.as_ref() == Some(id)
            || state.inbox.step_highlight.contains(&id.0)
            || state
                .tools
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
            curve_segments(sketch, i, stroke.width(), world_per_px),
        ));
    }
    for (id, ends) in &sketch.datum_axes {
        if state.inbox.step_highlight.contains(id)
            || state.view.axis_hover == Some(AxisCandidate::DatumAxis(*id))
        {
            let stroke = Stroke::Hovered;
            strokes.push((stroke, axis_segments(ends, stroke, world_per_px)));
        }
    }
    for (id, at) in &sketch.datum_points {
        if state.inbox.step_highlight.contains(id) {
            strokes.push((Stroke::Hovered, vec![dot(*at, Stroke::Hovered)]));
        }
    }
    for (sketch_id, point_id, at) in &sketch.idle_points {
        let Some(stroke) = point_stroke(state, sketch, *sketch_id, *point_id) else {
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
    for pick in &state.view.picked_points {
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
