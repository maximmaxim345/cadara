use super::colors::{
    MANIPULATOR_ACTIVE_COLOR, MANIPULATOR_CENTER_COLOR, X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR,
};
use super::ColorVertex;
use crate::viewport::{camera::Camera, state::ModelingViewportState};

/// Triangles of the placement manipulator, the active handle in the highlight color.
pub(super) fn manipulator_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    manipulator: &crate::viewport::manipulator::Manipulator,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    use crate::viewport::manipulator::{handles, Handle, CENTER_PX};
    let colors = [X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR].map(|c| [c[0], c[1], c[2], 1.0]);
    let active = state
        .manipulator_drag
        .as_ref()
        .map(|d| d.handle)
        .or(state.manipulator_hover);
    let at = crate::viewport::manipulator::origin(&manipulator.placement);
    let unit = camera.world_per_pixel_at(at, bounds.height);
    let (front, right, up) = (camera.front(), camera.right(), camera.up());
    let mut triangles = Vec::new();
    let mut push = |corners: [glam::Vec3; 3], color: [f32; 4]| {
        triangles.extend(corners.map(|pos| ColorVertex {
            pos,
            color,
            fade: [0.0; 3],
        }));
    };
    for (handle, line) in handles(camera, bounds, manipulator) {
        let (axis, width) = match handle {
            Handle::Arrow(i) => (i, 3.0),
            Handle::Ring(i) => (i, 2.5),
            Handle::Center => continue,
        };
        let highlighted = active == Some(handle);
        let color = if highlighted {
            MANIPULATOR_ACTIVE_COLOR
        } else {
            colors[axis]
        };
        let width = if highlighted { width + 2.0 } else { width } * unit;
        let shaft = match handle {
            Handle::Arrow(_) => &line[..2],
            _ => &line[..],
        };
        for pair in shaft.windows(2) {
            let Some(side) = (pair[1] - pair[0]).cross(front).try_normalize() else {
                continue;
            };
            let side = side * width / 2.0;
            push([pair[0] - side, pair[0] + side, pair[1] + side], color);
            push([pair[0] - side, pair[1] + side, pair[1] - side], color);
        }
        if let (Handle::Arrow(_), [_, base, tip]) = (handle, line.as_slice()) {
            if let Some(side) = (*tip - *base).cross(front).try_normalize() {
                let side = side * 5.0 * unit;
                push([*base - side, *base + side, *tip], color);
            }
        }
    }
    let color = if active == Some(Handle::Center) {
        MANIPULATOR_ACTIVE_COLOR
    } else {
        MANIPULATOR_CENTER_COLOR
    };
    let (r, u) = (right * CENTER_PX * unit, up * CENTER_PX * unit);
    push([at - r - u, at + r - u, at + r + u], color);
    push([at - r - u, at + r + u, at - r + u], color);
    triangles
}
