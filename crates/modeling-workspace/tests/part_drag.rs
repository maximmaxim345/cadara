use glam::Vec3;
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::joint_handle::JointHandle;
use modeling_workspace::viewport::part_drag::{AcrossMotion, BallMotion, PartDrag, PartMotion};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use uuid::Uuid;

fn bounds() -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0))
}

fn camera(view: StandardView) -> Camera {
    let mut camera = Camera::default();
    camera.set_view(view);
    camera
}

fn screen(camera: &Camera, p: Vec3) -> iced::Point {
    camera
        .world_to_screen([p.x.into(), p.y.into(), p.z.into()], bounds())
        .expect("in view")
}

/// A joint motion about or along world `axis` through the origin.
fn joint(axis: Vector3<f64>, turns: bool, slides: bool) -> PartMotion {
    let rotation = UnitQuaternion::rotation_between(&Vector3::z(), &axis).unwrap_or_else(|| {
        UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
    });
    PartMotion::Joint {
        joint: Uuid::nil(),
        axis: Isometry3::from_parts(Translation3::identity(), rotation),
        turns,
        slides,
        angle_deg: 0.0,
        offset: 0.0,
        angle_range: [f64::NEG_INFINITY, f64::INFINITY],
        offset_range: [f64::NEG_INFINITY, f64::INFINITY],
        across: None,
        ball: None,
    }
}

/// Drags the part grabbed at `grab` until the cursor shows `to`.
fn drag(view: StandardView, motion: PartMotion, grab: Vec3, to: Vec3, fine: bool) -> PartDrag {
    let camera = camera(view);
    let mut drag = PartDrag::new(
        vec![Uuid::nil()],
        motion,
        grab,
        &camera,
        bounds(),
        screen(&camera, grab),
        false,
    );
    drag.update(&camera, bounds(), screen(&camera, to), fine);
    drag
}

#[test]
fn a_revolute_part_turns_as_far_as_the_cursor_sweeps_about_its_axis() {
    let grab = Vec3::new(10.0, 0.0, 0.0);
    let to = Vec3::new(7.0, 7.4, 0.0);
    let turned = drag(
        StandardView::Top,
        joint(Vector3::z(), true, false),
        grab,
        to,
        false,
    );
    assert_eq!(turned.angle_deg, 45.0);
    assert_eq!(turned.offset, 0.0);
}

#[test]
fn a_revolute_part_seen_along_its_side_turns_toward_the_cursor() {
    let grab = Vec3::new(10.0, 0.0, 0.0);
    let to = Vec3::new(0.0, 0.0, 0.0);
    let turned = drag(
        StandardView::Front,
        joint(Vector3::z(), true, false),
        grab,
        to,
        true,
    );
    assert!(
        (turned.angle_deg.abs() - 90.0).abs() < 1.0,
        "{}",
        turned.angle_deg
    );
}

#[test]
fn a_slider_slides_by_the_cursor_travel_along_its_axis_only() {
    let grab = Vec3::new(0.0, 0.0, 5.0);
    let to = Vec3::new(7.3, 0.0, 9.0);
    let slid = drag(
        StandardView::Front,
        joint(Vector3::x(), false, true),
        grab,
        to,
        true,
    );
    assert!((slid.offset - 7.3).abs() < 0.05, "{}", slid.offset);
    assert_eq!(slid.angle_deg, 0.0);
}

#[test]
fn a_cylindrical_part_slides_and_turns_in_one_drag() {
    let grab = Vec3::new(0.0, -10.0, 0.0);
    let to = Vec3::new(4.0, -7.0, 0.0);
    let moved = drag(
        StandardView::Top,
        joint(Vector3::x(), true, true),
        grab,
        to,
        true,
    );
    assert!((moved.offset - 4.0).abs() < 0.05, "{}", moved.offset);
    assert!(moved.angle_deg.abs() > 5.0, "{}", moved.angle_deg);
}

#[test]
fn a_drag_past_the_limits_holds_the_part_at_them() {
    let PartMotion::Joint { axis, .. } = joint(Vector3::x(), true, true) else {
        unreachable!("`joint` makes a joint motion");
    };
    let limited = PartMotion::Joint {
        joint: Uuid::nil(),
        axis,
        turns: true,
        slides: true,
        angle_deg: 0.0,
        offset: 0.0,
        angle_range: [-2.5, 2.5],
        offset_range: [-1.0, 1.0],
        across: None,
        ball: None,
    };
    let moved = drag(
        StandardView::Top,
        limited,
        Vec3::new(0.0, -10.0, 0.0),
        Vec3::new(4.0, -7.0, 0.0),
        false,
    );
    assert_eq!(moved.offset, 1.0);
    assert_eq!(moved.angle_deg.abs(), 2.5);
}

#[test]
fn a_drag_back_to_its_start_keeps_the_stored_values() {
    let mut camera = camera(StandardView::Front);
    camera.set_distance(20.0);
    let PartMotion::Joint { axis, .. } = joint(Vector3::x(), true, true) else {
        unreachable!("`joint` makes a joint motion");
    };
    let stored = PartMotion::Joint {
        joint: Uuid::nil(),
        axis,
        turns: true,
        slides: true,
        angle_deg: 45.0,
        offset: 0.3,
        angle_range: [f64::NEG_INFINITY, f64::INFINITY],
        offset_range: [f64::NEG_INFINITY, f64::INFINITY],
        across: None,
        ball: None,
    };
    let grab = Vec3::new(0.0, -6.0, 8.0);
    let mut drag = PartDrag::new(
        vec![Uuid::nil()],
        stored,
        grab,
        &camera,
        bounds(),
        screen(&camera, grab),
        false,
    );
    let out = Vec3::new(2.0, -6.0, 5.0);
    drag.update(&camera, bounds(), screen(&camera, out), false);
    assert_ne!((drag.angle_deg, drag.offset), (45.0, 0.3));
    drag.update(&camera, bounds(), screen(&camera, grab), false);
    assert_eq!((drag.angle_deg, drag.offset), (45.0, 0.3));
}

/// A Cylindrical joint about world X with typed numbers, within limits when `limited`.
fn typed(limited: bool) -> PartMotion {
    let mut motion = joint(Vector3::x(), true, true);
    if let PartMotion::Joint {
        angle_deg,
        offset,
        angle_range,
        offset_range,
        ..
    } = &mut motion
    {
        (*angle_deg, *offset) = (12.34, 5.67);
        if limited {
            (*angle_range, *offset_range) = ([-20.0, 20.0], [0.0, 9.0]);
        }
    }
    motion
}

#[test]
fn a_drag_along_the_axis_keeps_the_typed_angle() {
    let grab = Vec3::new(0.0, -10.0, 0.0);
    // The cursor wanders a little off the line.
    for aside in [0.0, 0.02, -0.02] {
        for (limited, offset) in [(false, 9.7), (true, 9.0)] {
            let to = grab + Vec3::new(4.0, aside, 0.0);
            let moved = drag(StandardView::Top, typed(limited), grab, to, false);
            assert!((moved.offset - offset).abs() < 0.5, "{}", moved.offset);
            assert_eq!(moved.angle_deg, 12.34, "{aside} {limited}");
        }
    }
}

#[test]
fn a_turn_keeps_the_typed_offset() {
    let grab = Vec3::new(0.0, -10.0, 0.0);
    for along in [0.0, 0.02, -0.02] {
        for limited in [false, true] {
            let to = Vec3::new(along, -7.0, 0.0);
            let moved = drag(StandardView::Top, typed(limited), grab, to, false);
            let turned = (moved.angle_deg - 12.34).abs();
            assert!(turned > 5.0, "{}", moved.angle_deg);
            assert_eq!(moved.offset, 5.67, "{along} {limited}");
        }
    }
}

#[test]
fn a_free_part_follows_the_cursor_in_the_view_plane() {
    let grab = Vec3::new(1.0, 2.0, 3.0);
    let to = Vec3::new(6.0, -2.0, 3.0);
    let moved = drag(
        StandardView::Top,
        PartMotion::Free { root: Uuid::nil() },
        grab,
        to,
        false,
    );
    let expected = [5.0, -4.0, 0.0];
    for (got, want) in moved.shift.iter().zip(expected) {
        assert!((got - want).abs() < 1e-3, "{:?}", moved.shift);
    }
}

/// A point `right` and `up` px from the origin of the view from above.
fn px(camera: &Camera, [right, up]: [f32; 2]) -> Vec3 {
    Vec3::new(right, up, 0.0) * camera.world_per_pixel_at(Vec3::ZERO, 800.0)
}

/// Drags a part turning about Z, seen from above, by the first of `points` through the others.
/// Returns the drag after each of them.
fn dragged_over(motion: PartMotion, points: &[[f32; 2]], touch: bool) -> Vec<PartDrag> {
    let camera = camera(StandardView::Top);
    let at = |point| screen(&camera, px(&camera, point));
    let grab = px(&camera, points[0]);
    let path = vec![Uuid::nil()];
    let mut drag = PartDrag::new(path, motion, grab, &camera, bounds(), at(points[0]), touch);
    (points[1..].iter())
        .map(|point| {
            drag.update(&camera, bounds(), at(*point), true);
            drag.clone()
        })
        .collect()
}

/// From the right rim of a part 10 px across over its axis, once around below it and to the top.
const ACROSS: [[f32; 2]; 5] = [
    [5.0, 0.0],
    [-8.0, -1.0],
    [-20.0, 0.0],
    [0.0, -20.0],
    [20.0, 0.0],
];

fn assert_turned(drags: &[PartDrag], expected: &[f64]) {
    assert_eq!(drags.len(), expected.len());
    for (drag, expected) in drags.iter().zip(expected) {
        let turned = drag.angle_deg;
        assert!((turned - expected).abs() < 0.5, "{turned} for {expected}");
    }
}

#[test]
fn a_finger_turns_a_small_part_only_once_clear_of_its_axis() {
    let drags = dragged_over(joint(Vector3::z(), true, false), &ACROSS, true);
    assert_turned(&drags, &[0.0, 0.0, 90.0, 180.0]);
}

#[test]
fn a_mouse_turns_a_small_part_from_its_first_move() {
    let drags = dragged_over(joint(Vector3::z(), true, false), &ACROSS, false);
    assert_turned(&drags, &[-172.9, -180.0, -90.0, 0.0]);
}

#[test]
fn a_finger_beside_the_axis_turns_a_part_from_where_it_grabbed_it() {
    let points = [[30.0, 0.0], [30.0, 10.0], [0.0, 30.0]];
    let drags = dragged_over(joint(Vector3::z(), true, false), &points, true);
    assert_turned(&drags, &[18.4, 90.0]);
}

#[test]
fn a_finger_on_a_thin_part_seen_from_its_side_turns_it_from_its_first_move() {
    let camera = camera(StandardView::Front);
    let unit = camera.world_per_pixel_at(Vec3::ZERO, 800.0);
    let grab = Vec3::NEG_Y * 10.0 * unit;
    let path = vec![Uuid::nil()];
    let motion = joint(Vector3::z(), true, false);
    let press = screen(&camera, grab);
    let mut drag = PartDrag::new(path, motion, grab, &camera, bounds(), press, true);
    let beside = iced::Point::new(press.x + 5.0, press.y);
    drag.update(&camera, bounds(), beside, true);
    assert!((drag.angle_deg - 30.0).abs() < 1.0, "{}", drag.angle_deg);
}

#[test]
fn a_finger_holds_a_linked_part_by_the_point_it_leaves_the_axis_at() {
    let turning = |turns_about| PartMotion::Linkage {
        joint: Uuid::nil(),
        turns_about,
    };
    let about_z = Some(Isometry3::identity());
    let camera = camera(StandardView::Top);
    let held = |drag: &PartDrag| Vec3::from_array(drag.grabbed().map(|c| c as f32));
    let near = |a: Vec3, b: Vec3| a.distance(b) < 0.1 * camera.world_per_pixel_at(a, 800.0);

    let drags = dragged_over(turning(about_z), &ACROSS, true);
    assert!(near(held(&drags[0]), px(&camera, ACROSS[0])));
    assert_eq!(drags[0].sight(), None, "on the axis nothing moves");
    for drag in &drags[1..] {
        assert!(near(held(drag), px(&camera, ACROSS[2])));
        assert!(drag.sight().is_some());
    }

    // A mouse, and a part the loop carries along, pull by the point they grabbed.
    for (motion, touch) in [(turning(about_z), false), (turning(None), true)] {
        for drag in dragged_over(motion, &ACROSS, touch) {
            assert!(near(held(&drag), px(&camera, ACROSS[0])));
            assert!(drag.sight().is_some());
        }
    }
}

/// A Planar motion in the plane across world Z, held within 5 mm of its start along X.
fn planar() -> PartMotion {
    let PartMotion::Joint { joint, axis, .. } = joint(Vector3::z(), true, false) else {
        unreachable!("`joint` makes a joint motion");
    };
    let free = [f64::NEG_INFINITY, f64::INFINITY];
    PartMotion::Joint {
        joint,
        axis,
        turns: true,
        slides: false,
        angle_deg: 20.0,
        offset: 1.0,
        angle_range: free,
        offset_range: free,
        across: Some(AcrossMotion {
            directions: [Vector3::x(), -Vector3::y()],
            offsets: [10.0, 20.0],
            ranges: [[5.0, 15.0], free],
        }),
        ball: None,
    }
}

#[test]
fn a_planar_part_slides_in_its_plane_without_turning() {
    let (grab, to) = (Vec3::new(3.0, 0.0, 2.0), Vec3::new(6.0, 4.0, 2.0));
    let slid = drag(StandardView::Top, planar(), grab, to, true);
    assert!((slid.across[0] - 13.0).abs() < 0.01, "{:?}", slid.across);
    assert!((slid.across[1] - 16.0).abs() < 0.01, "{:?}", slid.across);
    assert_eq!((slid.angle_deg, slid.offset), (20.0, 1.0));

    let held = drag(
        StandardView::Top,
        planar(),
        grab,
        Vec3::new(30.0, 0.0, 2.0),
        false,
    );
    assert_eq!(held.across, [15.0, 20.0]);
}

#[test]
fn a_planar_part_seen_along_its_plane_slides_across_the_view_only() {
    let slid = drag(
        StandardView::Front,
        planar(),
        Vec3::new(3.0, 0.0, 2.0),
        Vec3::new(6.0, 0.0, 9.0),
        true,
    );
    assert!((slid.across[0] - 13.0).abs() < 0.05, "{:?}", slid.across);
    assert!((slid.across[1] - 20.0).abs() < 0.05, "{:?}", slid.across);
}

#[test]
fn the_turn_handle_of_a_planar_part_turns_it_without_sliding() {
    let camera = camera(StandardView::Top);
    let grab = Vec3::new(10.0, 0.0, 0.0);
    let at = screen(&camera, grab);
    let mut drag = PartDrag::new(
        vec![Uuid::nil()],
        planar(),
        grab,
        &camera,
        bounds(),
        at,
        false,
    );
    drag.handle = Some(JointHandle::Turn);
    let to = screen(&camera, Vec3::new(0.0, 10.0, 0.0));
    drag.update(&camera, bounds(), to, true);
    assert!((drag.angle_deg - 110.0).abs() < 0.01, "{}", drag.angle_deg);
    assert_eq!(drag.across, [10.0, 20.0]);
}

/// [`planar`] free along both offsets, stored at `offsets` off every grid.
fn unlimited(offsets: [f64; 2]) -> PartMotion {
    let mut motion = planar();
    if let PartMotion::Joint {
        across: Some(across),
        ..
    } = &mut motion
    {
        across.offsets = offsets;
        across.ranges[0] = across.ranges[1];
    }
    motion
}

#[test]
fn a_slide_along_one_offset_keeps_the_other_as_stored() {
    let grab = Vec3::new(3.0, 0.0, 2.0);
    let slid = |to| drag(StandardView::Top, unlimited([4.7, 12.3]), grab, to, false).across;
    let [x, y] = slid(Vec3::new(33.0, 0.0, 2.0));
    assert_eq!((x.fract(), y), (0.0, 12.3));
    let [x, y] = slid(Vec3::new(3.0, -30.0, 2.0));
    assert_eq!((x, y.fract()), (4.7, 0.0));

    let there = drag(StandardView::Top, unlimited([4.7, 12.3]), grab, grab, false);
    assert_eq!(there.snapped_offset(12.3, 12.3 + 1e-3), Some(12.3));
    assert_ne!(there.snapped_offset(12.3, 22.3), Some(12.3));
    assert_eq!(there.snapped_angle(12.3, 12.4, 10.0), Some(12.3));
    assert_ne!(there.snapped_angle(12.3, 52.3, 10.0), Some(12.3));
}

#[test]
fn a_planar_part_dragged_past_the_horizon_of_its_plane_stays_in_reach() {
    let mut camera = camera(StandardView::Front);
    camera.set_orthographic(false);
    camera.rotate(0.0, -0.3);
    let grab = Vec3::new(0.0, 0.0, 2.0);
    let press = screen(&camera, grab);
    let motion = unlimited([0.0, 0.0]);
    let mut drag = PartDrag::new(
        vec![Uuid::nil()],
        motion,
        grab,
        &camera,
        bounds(),
        press,
        false,
    );
    let mut far = 0.0;
    for y in (0..=press.y as u16).rev().step_by(5) {
        let cursor = iced::Point::new(press.x, y.into());
        drag.update(&camera, bounds(), cursor, true);
        let [eye, _] = drag.sight().expect("the cursor moved");
        let reach = (eye[2] - 2.0).abs() * 10.0 + 1.0;
        let moved = drag.across[1].abs();
        assert!(moved <= reach && moved + 0.1 >= far, "{moved} at {y}");
        far = moved;
    }
    assert!(far > 0.0, "the part moved");
}

/// A Ball motion about the origin whose joint axis is world X.
fn ball(reversed: bool) -> PartMotion {
    let PartMotion::Joint { joint, axis, .. } = joint(Vector3::x(), true, false) else {
        unreachable!("`joint` makes a joint motion");
    };
    let free = [f64::NEG_INFINITY, f64::INFINITY];
    PartMotion::Joint {
        joint,
        axis,
        turns: true,
        slides: false,
        angle_deg: 20.0,
        offset: 1.0,
        angle_range: free,
        offset_range: free,
        across: None,
        ball: Some(BallMotion {
            frame: axis,
            reversed,
            swing_deg: [0.0; 2],
        }),
    }
}

/// How `drag` turns its part in the world.
fn rolled(drag: &PartDrag) -> UnitQuaternion<f64> {
    let PartMotion::Joint {
        ball: Some(ball), ..
    } = drag.motion
    else {
        panic!("the drag is of a Ball joint");
    };
    let turn = if ball.reversed {
        drag.roll.inverse()
    } else {
        drag.roll
    };
    ball.frame.rotation * turn * ball.frame.rotation.inverse()
}

/// `p` of the viewport's numbers as the joints count.
fn wide(p: Vec3) -> Vector3<f64> {
    Vector3::from(p.to_array().map(f64::from))
}

#[test]
fn a_ball_part_rolls_the_grab_under_the_cursor_the_shortest_way() {
    // Points of a sphere of 5 mm on the side the camera above sees.
    let (grab, to) = (Vec3::new(3.0, 0.0, 4.0), Vec3::new(0.0, -4.0, 3.0));
    for reversed in [false, true] {
        let drag = drag(StandardView::Top, ball(reversed), grab, to, true);
        let turn = rolled(&drag);
        let at = turn * wide(grab);
        assert!((at - wide(to)).norm() < 1e-3, "{at:?}");
        let axis = turn.axis().unwrap();
        assert!(axis.dot(&wide(grab)).abs() < 1e-3, "no spin about the grab");
        assert_eq!((drag.angle_deg, drag.offset), (20.0, 1.0));
    }
}

#[test]
fn a_ball_part_grabbed_on_its_far_side_follows_there() {
    let (grab, to) = (Vec3::new(3.0, 0.0, -4.0), Vec3::new(0.0, -4.0, -3.0));
    let turn = rolled(&drag(StandardView::Top, ball(false), grab, to, true));
    let at = turn * wide(grab);
    assert!((at - wide(to)).norm() < 1e-3, "{at:?}");
}

#[test]
fn a_ball_part_stays_at_the_outline_when_the_cursor_leaves_the_sphere() {
    let grab = Vec3::new(3.0, 0.0, 4.0);
    let to = Vec3::new(0.0, 20.0, 0.0);
    let turn = rolled(&drag(StandardView::Top, ball(false), grab, to, true));
    let at = turn * wide(grab);
    // The camera sees the outline a little nearer than the middle of the sphere.
    assert!(at.x.abs() < 1e-2 && at.y > 4.9, "{at:?}");
}

#[test]
fn a_ball_part_grabbed_at_its_center_does_not_roll() {
    let to = Vec3::new(5.0, 0.0, 0.0);
    let drag = drag(StandardView::Top, ball(false), Vec3::ZERO, to, true);
    assert_eq!(drag.roll, UnitQuaternion::identity());
}

#[test]
fn the_turn_handle_of_a_ball_part_turns_it_about_its_own_axis() {
    let camera = camera(StandardView::Right);
    let grab = Vec3::new(0.0, 10.0, 0.0);
    let at = screen(&camera, grab);
    let mut drag = PartDrag::new(
        vec![Uuid::nil()],
        ball(false),
        grab,
        &camera,
        bounds(),
        at,
        false,
    );
    drag.handle = Some(JointHandle::Turn);
    let to = screen(&camera, Vec3::new(0.0, 0.0, 10.0));
    drag.update(&camera, bounds(), to, true);
    assert!((drag.angle_deg - 110.0).abs() < 0.01, "{}", drag.angle_deg);
    assert_eq!(drag.roll, UnitQuaternion::identity());
}

#[test]
fn a_free_part_dragged_in_a_straight_view_stays_on_the_axis_into_the_screen() {
    let free = PartMotion::Free { root: Uuid::nil() };
    let views = [
        (StandardView::Top, 2),
        (StandardView::Front, 1),
        (StandardView::Right, 0),
    ];
    let low = Vec3::new(211.7, -343.3, 87.9);
    for (view, into) in views {
        for step in 1..200u8 {
            let k = f32::from(step);
            // In perspective, framed on parts away from the origin, the picked points round.
            let mut camera = camera(view);
            camera.set_orthographic(false);
            camera.fit(low + k * 0.3, low + 180.0 + k, bounds());
            let grab = low + 60.0 + k * 0.37;
            let mut by = Vec3::new(2.37, -4.11, 1.73) * k * 0.003;
            by[into] = 0.0;
            let at = screen(&camera, grab);
            let mut drag =
                PartDrag::new(vec![Uuid::nil()], free, grab, &camera, bounds(), at, false);
            drag.update(&camera, bounds(), screen(&camera, grab + by), false);
            for (i, moved) in drag.shift.into_iter().enumerate() {
                assert_eq!(moved == 0.0, i == into, "{view:?} {:?}", drag.shift);
            }
        }
    }
    let grab = Vec3::new(1.0, 2.0, 3.0);
    let shift = drag(
        StandardView::Iso,
        free,
        grab,
        Vec3::new(5.0, 9.0, 4.0),
        false,
    )
    .shift;
    assert!(shift.iter().all(|c| *c != 0.0), "{shift:?}");
}
