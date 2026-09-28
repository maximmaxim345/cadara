use glam::Vec3;
use modeling_workspace::viewport::camera::{Camera, Projection, StandardView};
use modeling_workspace::viewport::picking::screen_ray;

fn bounds() -> iced::Rectangle {
    iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 600.0,
    }
}

fn camera() -> Camera {
    let mut camera = Camera::default();
    camera.set_aspect(bounds().width, bounds().height);
    camera
}

fn assert_near(a: iced::Point, b: iced::Point) {
    assert!(a.distance(b) < 0.5, "{a:?} != {b:?}");
}

fn world_to_screen(camera: &Camera, p: Vec3) -> iced::Point {
    camera
        .world_to_screen([p.x.into(), p.y.into(), p.z.into()], bounds())
        .expect("point is in front of the camera")
}

#[test]
fn perspective_zoom_keeps_cursor_point_and_scales_distance() {
    let mut camera = camera();
    let cursor = iced::Point::new(820.0, 130.0);
    let ray = screen_ray(&camera, cursor, bounds());
    let point = camera.focal_point(ray.origin, ray.dir);
    let distance = camera.distance();

    camera.zoom_at(0.5, point);

    assert_near(world_to_screen(&camera, point), cursor);
    assert!((camera.distance() - distance * 0.5).abs() < 1e-3);
}

#[test]
fn orthographic_zoom_keeps_cursor_point_and_scales_height() {
    let mut camera = camera();
    camera.projection = Projection::Orthographic { height: 40.0 };
    let cursor = iced::Point::new(150.0, 480.0);
    let ray = screen_ray(&camera, cursor, bounds());
    let point = camera.focal_point(ray.origin, ray.dir);

    camera.zoom_at(0.25, point);

    assert_near(world_to_screen(&camera, point), cursor);
    assert_eq!(camera.projection, Projection::Orthographic { height: 10.0 });
}

#[test]
fn drag_pan_moves_target_depth_point_with_the_cursor() {
    let mut camera = camera();
    let cursor = iced::Point::new(500.0, 300.0);
    let ray = screen_ray(&camera, cursor, bounds());
    let point = camera.focal_point(ray.origin, ray.dir);
    let delta = iced::Vector::new(120.0, -80.0);

    camera.drag_pan(delta, bounds().height);

    assert_near(world_to_screen(&camera, point), cursor + delta);
}

#[test]
fn basis_stays_continuous_leaving_top_and_bottom() {
    for view in [StandardView::Top, StandardView::Bottom] {
        let mut camera = camera();
        camera.set_view(view);
        assert!(
            camera.right().dot(Vec3::X) > 0.999,
            "{view:?} has +X to the left"
        );
        let (right, up) = (camera.right(), camera.up());

        let away_from_pole = if view == StandardView::Top {
            0.05
        } else {
            -0.05
        };
        camera.rotate(0.0, away_from_pole);

        assert!(
            camera.right().dot(right) > 0.99 && camera.up().dot(up) > 0.99,
            "{view:?} flips when orbiting away"
        );
    }
}
