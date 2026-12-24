use iced::wgpu;

use crate::viewport::{
    axis_pick::{origin_axes, AxisCandidate},
    camera::Camera,
    overlay_layer::strokes::{Segment, Stroke, StrokeBuffer},
    state::{ModelingViewportState, PickMode, ShownAxis},
};
use modeling_module::operation::pattern::WorldAxis;

/// Dash and gap length of the shown axis in logical pixels.
const DASH_PX: f32 = 8.0;
/// Length of the shown axis's arrow head in logical pixels.
const ARROW_PX: f32 = 14.0;
/// Half length of the shown axis in an empty scene.
const SHOWN_HALF_MIN: f32 = 10.0;

/// The shown axes, the hole's guide lines, and the origin axes offered while an axis field picks.
pub(super) fn axis_strokes(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    let offered = (state.inbox.pick_mode == PickMode::Axis)
        .then(|| origin_axes(state.view.scene_bounds))
        .into_iter()
        .flatten()
        .map(|(axis, [a, b])| {
            let stroke = if state.view.axis_hover == Some(AxisCandidate::World(axis)) {
                Stroke::Hovered
            } else {
                match axis {
                    WorldAxis::X => Stroke::AxisX,
                    WorldAxis::Y => Stroke::AxisY,
                    WorldAxis::Z => Stroke::AxisZ,
                }
            };
            (
                stroke,
                vec![Segment {
                    a,
                    b,
                    width: stroke.width(),
                }],
            )
        });
    let shown = state.inbox.shown_axes.iter().map(|axis| {
        (
            Stroke::Selected,
            shown_segments(state, axis, camera, bounds),
        )
    });
    let guides = (!state.inbox.guide_lines.is_empty()).then(|| {
        let width = Stroke::Dimension.width();
        (
            Stroke::Dimension,
            state
                .inbox
                .guide_lines
                .iter()
                .map(|[a, b]| Segment {
                    a: *a,
                    b: *b,
                    width,
                })
                .collect(),
        )
    });
    StrokeBuffer::build(device, offered.chain(shown).chain(guides))
}

/// A dashed line along `axis` across the scene, with an arrow head at the end it runs to.
fn shown_segments(
    state: &ModelingViewportState,
    axis: &ShownAxis,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Vec<Segment> {
    let direction = axis.direction.normalize_or_zero();
    let (center, half) =
        state
            .view
            .scene_bounds
            .map_or((axis.origin, SHOWN_HALF_MIN), |(min, max)| {
                let middle = (min + max) / 2.0;
                (
                    axis.origin + direction * direction.dot(middle - axis.origin),
                    (0.5 * (max - min).length()).max(SHOWN_HALF_MIN),
                )
            });
    let (tail, head) = (center - direction * half, center + direction * half);
    let width = Stroke::Selected.width();
    let dash = DASH_PX * camera.world_per_pixel_at(center, bounds.height);
    let mut segments = Segment::dashed(&[tail, head], width, dash);
    let pixel = camera.world_per_pixel_at(head, bounds.height);
    let mut side = direction.cross(camera.front()).normalize_or_zero();
    if side == glam::Vec3::ZERO {
        side = camera.up();
    }
    let back = head - direction * ARROW_PX * pixel;
    for wing in [side, -side] {
        segments.push(Segment {
            a: head,
            b: back + wing * ARROW_PX * pixel * 0.5,
            width,
        });
    }
    segments
}
