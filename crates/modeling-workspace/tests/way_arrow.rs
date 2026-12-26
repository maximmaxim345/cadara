//! The arrows showing which way linked parts move, drawn beside each other on a small screen.

use glam::Vec3;
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::joint_handle::WayArrow;

/// The view above the dialog on a phone.
const BOUNDS: iced::Rectangle = iced::Rectangle {
    x: 0.0,
    y: 0.0,
    width: 390.0,
    height: 540.0,
};

/// Half the width of a drawn head with its rim, in pixels.
const HEAD: f32 = 10.0;

fn screen(camera: &Camera, p: Vec3) -> glam::Vec2 {
    let at = camera
        .world_to_screen(p.to_array().map(f64::from), BOUNDS)
        .expect("in view");
    glam::Vec2::new(at.x, at.y)
}

/// The least distance on screen between the head of the turn and the arrow of the rack.
fn apart(camera: &Camera, turn: &WayArrow, rack: &WayArrow) -> f32 {
    let (line, tip) = turn.line(camera, BOUNDS).expect("a turn always shows");
    let base = *line.last().expect("an arc");
    let (slide, end) = rack.line(camera, BOUNDS).expect("it slides across");
    let [from, to] = [slide[0], end].map(|p| screen(camera, p));
    [base, base.midpoint(tip), tip]
        .map(|p| {
            let (p, along) = (screen(camera, p), to - from);
            let at = (p - from).dot(along) / along.length_squared();
            p.distance(from + along * at.clamp(0.0, 1.0))
        })
        .into_iter()
        .fold(f32::MAX, f32::min)
}

#[test]
fn the_head_of_a_turn_stays_clear_of_the_arrow_of_the_rack() {
    let mut camera = Camera::default();
    camera.set_view(StandardView::Iso);
    for side in [-1.0, 1.0] {
        for turned in [Vec3::Z, Vec3::NEG_Z] {
            let rack = WayArrow {
                at: Vec3::new(20.0, side * 3.0, 0.0),
                along: Vec3::X,
                turns: false,
                reach: 40.0,
                clear_of: None,
            };
            let mut turn = WayArrow {
                at: Vec3::ZERO,
                along: turned,
                turns: true,
                reach: 5.0,
                clear_of: None,
            };
            turn.clear_of = Some(rack.nearest_to(turn.at));
            let apart = apart(&camera, &turn, &rack);
            assert!(apart > HEAD + 2.0, "{apart} px at {side} about {turned}");
        }
    }
}
