use super::colors::{
    MANIPULATOR_ACTIVE_COLOR, MANIPULATOR_CENTER_COLOR, X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR,
};
use super::soft_shapes::SoftShapes;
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
        .tools
        .manipulator_drag
        .as_ref()
        .map(|d| d.handle)
        .or(state.tools.manipulator_hover);
    let at = manipulator.origin();
    let scale = state.manipulator_scale(manipulator);
    let unit = scale * camera.world_per_pixel_at(at, bounds.height);
    let mut shapes = SoftShapes::new(camera.front(), unit / scale);
    for (handle, line) in handles(camera, bounds, manipulator, scale) {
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
        if let (Handle::Arrow(_), &[start, base, tip]) = (handle, line.as_slice()) {
            shapes.arrow([start, base], width, [base, tip], 5.0 * unit, color);
        } else {
            shapes.strip(&line, width, color);
        }
    }
    let color = if active == Some(Handle::Center) {
        MANIPULATOR_ACTIVE_COLOR
    } else {
        MANIPULATOR_CENTER_COLOR
    };
    let (r, u) = (
        camera.right() * CENTER_PX * unit,
        camera.up() * CENTER_PX * unit,
    );
    shapes.rectangle(at, r, u, [true; 2], color);
    shapes.triangles
}
