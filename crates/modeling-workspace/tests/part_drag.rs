use glam::Vec3;
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::part_drag::{PartDrag, PartMotion};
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
    }
}

/// Drags the part grabbed at `grab` until the cursor shows `to`.
fn drag(view: StandardView, motion: PartMotion, grab: Vec3, to: Vec3, fine: bool) -> PartDrag {
    let camera = camera(view);
    let mut drag = PartDrag::new(
        Uuid::nil(),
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
    };
    let grab = Vec3::new(0.0, -6.0, 8.0);
    let mut drag = PartDrag::new(
        Uuid::nil(),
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
