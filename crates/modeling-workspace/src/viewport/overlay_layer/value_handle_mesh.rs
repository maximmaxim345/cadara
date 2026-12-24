use super::colors::{AXIS_COLORS, HALO_COLOR, MANIPULATOR_ACTIVE_COLOR, VALUE_HANDLE_COLOR};
use super::soft_shapes::SoftShapes;
use super::ColorVertex;
use crate::viewport::pattern_handles;
use crate::viewport::value_handle::{HandleShape, HandleTarget, ValueHandle, KNOB_PX};
use crate::viewport::{camera::Camera, state::ModelingViewportState};
use glam::Vec3;

/// Width of the white halo around a handle, in logical pixels.
const HALO_PX: f32 = 2.0;

/// Triangles of the draft's value handle, in the highlight color while hovered or dragged.
pub(super) fn value_handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    // A drag draws where the cursor put the value, ahead of the rebuilt model.
    let Some((handle, value)) = state
        .tools
        .value_drag
        .as_ref()
        .map(|drag| (&drag.handle, drag.value))
        .or_else(|| state.tools.value_handle.as_ref().map(|h| (h, h.value)))
    else {
        return Vec::new();
    };
    let highlighted = state.tools.value_handle_hover || state.tools.value_drag.is_some();
    handle_triangles(camera, bounds, state, handle, value, highlighted)
}

/// Triangles of the handles of the open sketch pattern or Explode dialog at the dialog's values,
/// which a drag sets.
pub(super) fn pattern_handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    let dragged = state.tools.value_drag.as_ref().map(|d| d.handle.target);
    pattern_handles::drawn(state)
        .iter()
        .flat_map(|handle| {
            let highlighted =
                dragged.map_or(state.tools.pattern_handle_hover, Some) == Some(handle.target);
            handle_triangles(camera, bounds, state, handle, handle.value, highlighted)
        })
        .collect()
}

/// Triangles of `handle` at `value`, in the highlight color when `highlighted`.
fn handle_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    state: &ModelingViewportState,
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
        match handle.target {
            HandleTarget::Explode(line) => AXIS_COLORS
                .get(usize::from(line))
                .copied()
                .unwrap_or(VALUE_HANDLE_COLOR),
            _ => VALUE_HANDLE_COLOR,
        }
    };
    let at = handle.at(value);
    let scale = if state.inbox.touch_density { 1.5 } else { 1.0 };
    let unit = camera.world_per_pixel_at(at, bounds.height) * scale;
    let width = if highlighted { 5.0 } else { 3.0 } * unit;
    let mut shapes = SoftShapes::new(camera.front(), unit / scale);
    for (grow, color) in [(HALO_PX * unit, HALO_COLOR), (0.0, color)] {
        match handle.shape {
            HandleShape::Arrow { .. } => {
                if let &[start, base, tip] = line.as_slice() {
                    shapes.arrow(
                        [reach_back(start, base, grow), base],
                        2.0f32.mul_add(grow, width),
                        widen_head(base, tip, grow),
                        5.0f32.mul_add(unit, 2.0 * grow),
                        color,
                    );
                }
            }
            HandleShape::Arc { .. } => {
                shapes.strip(&line, 0.6f32.mul_add(width, 2.0 * grow), color);
                let knob = KNOB_PX.mul_add(unit, grow);
                shapes.rectangle(
                    at,
                    camera.right() * knob,
                    camera.up() * knob,
                    [true; 2],
                    color,
                );
            }
            HandleShape::Knob { .. } | HandleShape::Steps { .. } | HandleShape::Path(_) => {
                if let &[start, base, tip] = line.as_slice() {
                    shapes.arrow(
                        [start, base],
                        0.6f32.mul_add(width, 2.0 * grow),
                        widen_head(base, tip, grow),
                        4.0f32.mul_add(unit, 2.0 * grow),
                        color,
                    );
                }
                shapes.disc(at, KNOB_PX.mul_add(unit, grow), color);
            }
        }
    }
    shapes.triangles
}

/// `start` moved `grow` further away from `next`, so a halo wraps the end there.
fn reach_back(start: Vec3, next: Vec3, grow: f32) -> Vec3 {
    start - (next - start).normalize_or_zero() * grow
}

/// The base and tip of an arrowhead grown by `grow` all round, for its halo.
fn widen_head(base: Vec3, tip: Vec3, grow: f32) -> [Vec3; 2] {
    let along = (tip - base).normalize_or_zero();
    [base - along * grow, tip + along * 2.0 * grow]
}
