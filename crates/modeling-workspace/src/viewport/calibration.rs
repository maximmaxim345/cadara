//! Two points clicked on a reference image's plane, a known distance apart.

use super::picking::screen_ray;
use super::sketch_mode::cursor_on_plane;
use super::state::ModelingViewportState;
use modeling_module::operation::sketch::{Point2D, ResolvedFrame};

#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    pub frame: ResolvedFrame,
    /// The clicked points in the plane's frame, at most two.
    pub points: Vec<Point2D>,
    /// The cursor on the plane, where the line from the first point ends.
    pub cursor: Option<Point2D>,
}

impl Calibration {
    #[must_use]
    pub const fn new(frame: ResolvedFrame) -> Self {
        Self {
            frame,
            points: Vec::new(),
            cursor: None,
        }
    }

    /// The distance between the two points once both are clicked.
    #[must_use]
    pub fn measured(&self) -> Option<f64> {
        match self.points.as_slice() {
            [a, b] => Some(a.distance(*b)),
            _ => None,
        }
    }
}

/// Adds the point under the cursor until two are clicked.
pub(super) fn click(state: &mut ModelingViewportState, bounds: iced::Rectangle) {
    let ray = screen_ray(&state.view.camera, state.view.cursor_position, bounds);
    if let Some(calibration) = &mut state.tools.calibration {
        if calibration.points.len() < 2 {
            if let Some(point) = cursor_on_plane(&ray, &calibration.frame) {
                calibration.points.push(point);
            }
        }
    }
}

/// Follows the cursor on the plane.
pub(super) fn hover(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) {
    let ray = screen_ray(&state.view.camera, position, bounds);
    if let Some(calibration) = &mut state.tools.calibration {
        calibration.cursor = cursor_on_plane(&ray, &calibration.frame);
    }
}
