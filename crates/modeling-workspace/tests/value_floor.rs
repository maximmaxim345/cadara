//! A value that would lie under the suggestion bar shows on top of it, and the spot its lines
//! run to moves there with it.

use modeling_module::operation::sketch::{Plane, Point2D, ResolvedFrame, SketchConstraint};
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::ruler::{Measure, Ruler};
use modeling_workspace::viewport::value_floor::{centered, shown_at, top_above, Stack, ValueRoom};

const BOUNDS: iced::Rectangle = iced::Rectangle {
    x: 100.0,
    y: 50.0,
    width: 844.0,
    height: 390.0,
};

/// A header 60 px high and a bar over the bottom 40 % of the view, as on a landscape phone.
const ROOM: ValueRoom = ValueRoom {
    bar: Some(iced::Rectangle {
        x: 100.0,
        y: 284.0,
        width: 844.0,
        height: 156.0,
    }),
    ceiling: 110.0,
};

const HEIGHT: f32 = 44.0;

fn ruler(measure: Measure) -> Ruler {
    let ends = (Point2D::new(-1.0, 0.0), Point2D::new(1.0, 0.0));
    Ruler {
        constraint: SketchConstraint::Horizontal {
            line: uuid::Uuid::nil(),
        },
        measure,
        value: 2.0,
        from: ends.0,
        to: ends.1,
        anchors: ends,
        halved: false,
        corner: None,
    }
}

/// Where the value of a `measure` placed `down` pixels below the middle of the view shows, with
/// `stacked` pixels of values on top of it: its spot and the window point there.
fn shown(measure: Measure, down: f64, stacked: f32) -> (Point2D, Point2D, iced::Point) {
    let (camera, frame) = top_view();
    let world_per_px = f64::from(camera.world_per_pixel(BOUNDS.height));
    let placed = Point2D::new(0.0, -down * world_per_px);
    let pill = centered(60.0, f64::from(HEIGHT));
    let at = shown_at(
        &ruler(measure),
        placed,
        (pill, stacked),
        &ROOM,
        (&camera, &frame, BOUNDS),
    );
    (placed, at, on_screen(&camera, at))
}

fn top_view() -> (Camera, ResolvedFrame) {
    let frame = ResolvedFrame::world(Plane::XY);
    let mut camera = Camera::default();
    camera.set_aspect(BOUNDS.width, BOUNDS.height);
    camera.align_to(&frame, None);
    (camera, frame)
}

fn on_screen(camera: &Camera, at: Point2D) -> iced::Point {
    camera
        .world_to_screen([at.x, at.y, 0.0], BOUNDS)
        .expect("the point lies in front of the camera")
}

#[test]
fn a_pill_reaching_under_the_bar_sits_on_top_of_it() {
    let bar = iced::Rectangle::new(iced::Point::new(0.0, 300.0), iced::Size::new(844.0, 90.0));

    assert_eq!(
        top_above(iced::Point::new(100.0, 280.0), 60.0, 44.0, bar),
        256.0
    );
    assert_eq!(
        top_above(iced::Point::new(100.0, 200.0), 60.0, 44.0, bar),
        200.0,
        "a pill above the bar stays"
    );
}

#[test]
fn a_pill_beside_the_bar_stays() {
    let bar = iced::Rectangle::new(iced::Point::new(300.0, 300.0), iced::Size::new(200.0, 90.0));

    assert_eq!(
        top_above(iced::Point::new(100.0, 320.0), 60.0, 44.0, bar),
        320.0
    );
}

#[test]
fn the_lines_of_a_value_under_the_bar_run_to_where_it_shows() {
    let (_, _, at) = shown(Measure::Length, 150.0, 0.0);

    assert!((at.y - (284.0 - HEIGHT / 2.0)).abs() < 0.01, "{at:?}");
    assert!((at.x - BOUNDS.center_x()).abs() < 0.01, "{at:?}");
}

#[test]
fn the_lines_of_a_value_clear_of_the_bar_run_to_its_spot() {
    let (placed, at, _) = shown(Measure::Length, 5.0, 0.0);

    assert_eq!(at, placed);
}

#[test]
fn an_angle_under_the_bar_keeps_the_spot_that_sizes_its_arc() {
    let (placed, at, _) = shown(Measure::Angle, 150.0, 0.0);

    assert_eq!(at, placed);
}

#[test]
fn a_value_carrying_another_leaves_room_for_it_below_the_header() {
    let (_, _, at) = shown(Measure::Diameter, -130.0, 46.0);

    assert!(
        (at.y - HEIGHT / 2.0 - 46.0 - ROOM.ceiling).abs() < 0.01,
        "{at:?}"
    );
}

#[test]
fn values_without_room_for_a_stack_go_side_by_side_onto_the_bar() {
    let low = ValueRoom {
        ceiling: 200.0,
        ..ROOM
    };
    let on_bar = Stack {
        top: 284.0 - HEIGHT,
        fits: false,
    };
    let pill = iced::Rectangle::new(
        iced::Point::new(500.0, 320.0),
        iced::Size::new(60.0, HEIGHT),
    );

    let placed = low.stack(pill, 46.0);

    assert_eq!(placed, on_bar);
    let again = iced::Rectangle {
        y: placed.top,
        ..pill
    };
    assert_eq!(low.stack(again, 46.0), on_bar, "it stays when placed again");
    assert!(ROOM.stack(pill, 46.0).fits);
}
