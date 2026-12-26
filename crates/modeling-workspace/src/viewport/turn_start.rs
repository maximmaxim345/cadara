//! Where a finger's drag that turns something about an axis starts to count.

use super::camera::Camera;
use super::sketch_picks::to_screen;
use glam::Vec3;

/// Radius of the circle around the axis a finger has to leave before its drag turns anything, in
/// logical pixels. From there a wobble of 2 px stays under half a step of 15 degrees.
pub const FINGER_AXIS_PX: f32 = 16.0;

/// Whether a finger at `cursor` is too near the axis through `center` to say which way it turns.
///
/// A finger travels the drag slop before its drag starts, which can lead straight across the axis
/// of something small on screen and to its other side.
pub(super) fn finger_on_axis(
    camera: &Camera,
    bounds: iced::Rectangle,
    center: Vec3,
    cursor: iced::Point,
) -> bool {
    to_screen(camera, bounds, center)
        .is_some_and(|at| at.distance(glam::Vec2::new(cursor.x, cursor.y)) < FINGER_AXIS_PX)
}
