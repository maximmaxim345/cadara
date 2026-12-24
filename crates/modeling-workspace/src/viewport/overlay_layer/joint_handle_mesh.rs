use super::colors::{MANIPULATOR_ACTIVE_COLOR, VALUE_HANDLE_COLOR};
use super::soft_shapes::SoftShapes;
use super::ColorVertex;
use crate::viewport::joint_handle::{JointHandle, KNOB_PX};
use crate::viewport::part_drag::PartMotion;
use crate::viewport::{camera::Camera, state::ModelingViewportState};

/// Triangles of the selected part's joint handles, the hovered or dragged one in the highlight color.
pub(super) fn joint_handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    let Some(handles) = state.inbox.joint_handles else {
        return Vec::new();
    };
    let drag = state
        .tools
        .part_drag
        .as_ref()
        .filter(|d| d.instance == handles.instance && d.handle.is_some());
    let active = drag
        .and_then(|d| d.handle)
        .or(state.tools.joint_handle_hover);
    let turned = match (drag, handles.motion) {
        (Some(drag), PartMotion::Joint { angle_deg, .. }) => {
            #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
            let turned = (drag.angle_deg - angle_deg).to_radians() as f32;
            turned
        }
        _ => 0.0,
    };
    let color = |handle| {
        if active == Some(handle) {
            MANIPULATOR_ACTIVE_COLOR
        } else {
            VALUE_HANDLE_COLOR
        }
    };
    let width = |handle| if active == Some(handle) { 5.0 } else { 3.0 };
    let scale = state.handle_scale();
    let mut shapes = SoftShapes::new(camera.front(), 1.0);
    if let Some(turn) = handles.turn_arc(camera, bounds, scale, turned) {
        let pixel = camera.world_per_pixel_at(turn.knob, bounds.height);
        let unit = scale * pixel;
        shapes.set_pixel(pixel);
        let handle = JointHandle::Turn;
        shapes.strip(&turn.arc, width(handle) * unit, color(handle));
        shapes.disc(turn.knob, KNOB_PX * unit, color(handle));
    }
    if let Some([start, base, tip]) = handles.slide_arrow(camera, bounds, scale) {
        let pixel = camera.world_per_pixel_at(start, bounds.height);
        let unit = scale * pixel;
        shapes.set_pixel(pixel);
        let handle = JointHandle::Slide;
        shapes.arrow(
            [start, base],
            width(handle) * unit,
            [base, tip],
            5.0 * unit,
            color(handle),
        );
    }
    shapes.triangles
}
