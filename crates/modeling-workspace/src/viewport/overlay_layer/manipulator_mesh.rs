use super::colors::{
    MANIPULATOR_ACTIVE_COLOR, MANIPULATOR_CENTER_COLOR, X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR,
};
use super::ColorVertex;
use crate::viewport::{camera::Camera, state::ModelingViewportState};
use glam::Vec3;

/// Screen-facing triangles of flat handle shapes, drawn over the model.
pub(super) struct HandleTriangles {
    pub(super) triangles: Vec<ColorVertex>,
    /// Direction the camera looks along, which every shape faces.
    front: Vec3,
}

impl HandleTriangles {
    pub(super) const fn new(front: Vec3) -> Self {
        Self {
            triangles: Vec::new(),
            front,
        }
    }

    fn push(&mut self, corners: [Vec3; 3], color: [f32; 4]) {
        self.triangles.extend(corners.map(|pos| ColorVertex {
            pos,
            color,
            fade: [0.0; 3],
        }));
    }

    /// A band `width` wide along `line`.
    pub(super) fn strip(&mut self, line: &[Vec3], width: f32, color: [f32; 4]) {
        for pair in line.windows(2) {
            let Some(side) = (pair[1] - pair[0]).cross(self.front).try_normalize() else {
                continue;
            };
            let side = side * width / 2.0;
            self.push([pair[0] - side, pair[0] + side, pair[1] + side], color);
            self.push([pair[0] - side, pair[1] + side, pair[1] - side], color);
        }
    }

    /// An arrowhead from `base` to `tip`, `half` as wide on each side of its base.
    pub(super) fn arrowhead(&mut self, base: Vec3, tip: Vec3, half: f32, color: [f32; 4]) {
        if let Some(side) = (tip - base).cross(self.front).try_normalize() {
            let side = side * half;
            self.push([base - side, base + side, tip], color);
        }
    }

    /// A disc of `radius` around `at`, facing the camera.
    pub(super) fn disc(&mut self, at: Vec3, radius: f32, color: [f32; 4]) {
        let Some(right) = self.front.any_orthonormal_vector().try_normalize() else {
            return;
        };
        let up = self.front.cross(right).normalize_or_zero();
        let rim = |k: u16| {
            let turn = std::f32::consts::TAU * f32::from(k) / 20.0;
            at + (right * turn.cos() + up * turn.sin()) * radius
        };
        for k in 0..20 {
            self.push([at, rim(k), rim(k + 1)], color);
        }
    }

    /// A square around `at` with the half sides `right` and `up`.
    pub(super) fn square(&mut self, at: Vec3, right: Vec3, up: Vec3, color: [f32; 4]) {
        self.push([at - right - up, at + right - up, at + right + up], color);
        self.push([at - right - up, at + right + up, at - right + up], color);
    }
}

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
    let mut shapes = HandleTriangles::new(camera.front());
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
        let shaft = match handle {
            Handle::Arrow(_) => &line[..2],
            _ => &line[..],
        };
        shapes.strip(shaft, width, color);
        if let (Handle::Arrow(_), [_, base, tip]) = (handle, line.as_slice()) {
            shapes.arrowhead(*base, *tip, 5.0 * unit, color);
        }
    }
    // The application draws a point's dot.
    if manipulator.point {
        return shapes.triangles;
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
    shapes.square(at, r, u, color);
    shapes.triangles
}
