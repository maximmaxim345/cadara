use super::colors::{MANIPULATOR_ACTIVE_COLOR, VALUE_HANDLE_COLOR};
use super::manipulator_mesh::HandleTriangles;
use super::ColorVertex;
use crate::viewport::value_handle::{HandleShape, ValueHandle, KNOB_PX};
use crate::viewport::{camera::Camera, state::ModelingViewportState};

/// Triangles of the draft's value handle, in the highlight color while hovered or dragged.
pub(super) fn value_handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    // A drag draws where the cursor put the value, ahead of the rebuilt model.
    let Some((handle, value)) = state
        .value_drag
        .as_ref()
        .map(|drag| (drag.handle, drag.value))
        .or_else(|| state.value_handle.map(|h| (h, h.value)))
    else {
        return Vec::new();
    };
    let highlighted = state.value_handle_hover || state.value_drag.is_some();
    handle_triangles(camera, bounds, &handle, value, highlighted)
}

/// Triangles of the open sketch pattern dialog's handles at the dialog's values, which a drag sets.
pub(super) fn pattern_handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    let dragged = state.value_drag.as_ref().map(|d| d.handle.target);
    state
        .pattern_handles
        .iter()
        .flat_map(|handle| {
            let highlighted =
                dragged.map_or(state.pattern_handle_hover, Some) == Some(handle.target);
            handle_triangles(camera, bounds, handle, handle.value, highlighted)
        })
        .collect()
}

/// Triangles of `handle` at `value`, in the highlight color when `highlighted`.
fn handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    handle: &ValueHandle,
    value: f64,
    highlighted: bool,
) -> Vec<ColorVertex> {
    let Some(line) = handle.outline(value, camera, bounds) else {
        return Vec::new();
    };
    let color = if highlighted {
        MANIPULATOR_ACTIVE_COLOR
    } else {
        VALUE_HANDLE_COLOR
    };
    let at = handle.at(value);
    let unit = camera.world_per_pixel_at(at, bounds.height);
    let width = if highlighted { 5.0 } else { 3.0 } * unit;
    let mut shapes = HandleTriangles::new(camera.front());
    match handle.shape {
        HandleShape::Arrow { .. } => {
            shapes.strip(&line[..2], width, color);
            if let [_, base, tip] = line.as_slice() {
                shapes.arrowhead(*base, *tip, 5.0 * unit, color);
            }
        }
        HandleShape::Arc { .. } => {
            shapes.strip(&line, width * 0.6, color);
            let knob = KNOB_PX * unit;
            shapes.square(at, camera.right() * knob, camera.up() * knob, color);
        }
        HandleShape::Knob { .. } | HandleShape::Steps { .. } => {
            shapes.strip(&line[..2], width * 0.6, color);
            if let [_, base, tip] = line.as_slice() {
                shapes.arrowhead(*base, *tip, 4.0 * unit, color);
            }
            shapes.disc(at, KNOB_PX * unit, color);
        }
    }
    shapes.triangles
}
