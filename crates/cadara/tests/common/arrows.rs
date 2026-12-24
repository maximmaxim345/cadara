//! Where the arrows of the shown manipulator lie on screen.

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_workspace::viewport::manipulator::{handles, Handle};

/// The middle of the shaft and the tip of the arrow along axis `i`.
pub fn arrow(part: &WorkspaceHarness, i: usize) -> [Point; 2] {
    let state = part.view_state();
    let manipulator = state.inbox.manipulator.expect("the arrows show");
    let scale = state.manipulator_scale(&manipulator);
    let bounds = iced::Rectangle::new(Point::ORIGIN, iced::Size::new(1280.0, 800.0));
    let drawn = handles(&state.view.camera, bounds, &manipulator, scale);
    let (_, line) = drawn
        .iter()
        .find(|(handle, _)| *handle == Handle::Arrow(i))
        .expect("the arrow shows");
    let on_screen = |at: glam::Vec3| part.on_screen(at.to_array().map(f64::from));
    [on_screen((line[0] + line[1]) / 2.0), on_screen(line[2])]
}
