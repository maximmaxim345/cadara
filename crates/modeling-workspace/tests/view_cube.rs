use glam::Vec3;
use iced::time::{Duration, Instant};
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::navigation::view_cube::{
    cube_camera, cube_rect, region_at, region_tapped, CubeRegion,
};
use modeling_workspace::viewport::state::ModelingViewportState;

fn rect() -> iced::Rectangle {
    cube_rect(
        iced::Rectangle {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 700.0,
        },
        140.0,
        150.0,
    )
}

fn looking(view: StandardView) -> Camera {
    let mut camera = Camera::default();
    camera.set_view(view);
    camera
}

/// The cube region under the screen point of a point on the cube surface.
fn region_under(camera: &Camera, point: Vec3) -> Option<CubeRegion> {
    let screen = cube_camera(camera)
        .world_to_screen(point.to_array().map(f64::from), rect())
        .expect("the cube lies inside its camera's depth range");
    region_at(camera, rect(), screen)
}

fn assert_near(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-4, "{a:?} != {b:?}");
}

#[test]
fn region_at_splits_faces_into_face_edge_and_corner_bands() {
    let camera = looking(StandardView::Front);

    assert_eq!(
        region_under(&camera, Vec3::new(0.2, -1.0, -0.3)),
        Some(CubeRegion([0, -1, 0]))
    );
    assert_eq!(
        region_under(&camera, Vec3::new(0.0, -1.0, 0.9)),
        Some(CubeRegion([0, -1, 1]))
    );
    assert_eq!(
        region_under(&camera, Vec3::new(-0.9, -1.0, -0.9)),
        Some(CubeRegion([-1, -1, -1]))
    );
    assert_eq!(
        region_at(
            &camera,
            rect(),
            iced::Point::new(rect().x + 2.0, rect().y + 2.0)
        ),
        None
    );
}

#[test]
fn a_tap_beside_the_cube_takes_the_nearest_face_the_camera_sees() {
    let camera = looking(StandardView::Iso);
    let rect = rect();
    let tapped = |x: f32, y: f32| {
        let at = iced::Point::new(rect.x + x * rect.width, rect.y + y * rect.height);
        assert_eq!(region_at(&camera, rect, at), None, "({x}, {y}) lies beside");
        region_tapped(&camera, rect, at)
    };

    assert_eq!(tapped(0.4, 0.02), Some(CubeRegion([0, 0, 1])));
    assert_eq!(tapped(0.04, 0.7), Some(CubeRegion([0, -1, 0])));
    assert_eq!(tapped(0.96, 0.7), Some(CubeRegion([1, 0, 0])));
    let outside = iced::Point::new(rect.x - 2.0, rect.center_y());
    assert_eq!(region_tapped(&camera, rect, outside), None);
}

#[test]
fn a_tap_on_the_cube_takes_its_edges_and_corners_like_a_click() {
    let camera = looking(StandardView::Iso);
    let center = rect().center();
    assert_eq!(
        region_tapped(&camera, rect(), center),
        Some(CubeRegion([1, -1, 1]))
    );
}

#[test]
fn region_at_turns_with_the_camera() {
    let rect = rect();
    let center = rect.center();

    assert_eq!(
        region_at(&looking(StandardView::Iso), rect, center),
        Some(CubeRegion([1, -1, 1]))
    );
    assert_eq!(
        region_at(&looking(StandardView::Back), rect, center),
        Some(CubeRegion([0, 1, 0]))
    );
}

#[test]
fn clicked_region_turns_the_camera_to_look_at_it() {
    for region in [
        CubeRegion([0, 0, 1]),
        CubeRegion([0, -1, 1]),
        CubeRegion([1, -1, 1]),
    ] {
        let mut state = ModelingViewportState::default();
        state.view.camera.set_view(StandardView::Left);
        let start = Instant::now();

        state.orient(region.yaw_pitch(), region.is_face());
        state.animate_view(start);
        state.animate_view(start + Duration::from_secs(1));

        assert_near(state.view.camera.front(), -region.direction());
        assert!(state.view.view_animation.is_none());
    }
    let (yaw, pitch) = StandardView::Iso.yaw_pitch();
    let (corner_yaw, corner_pitch) = CubeRegion([1, -1, 1]).yaw_pitch();
    assert!((corner_yaw - yaw).abs() < 1e-5 && (corner_pitch - pitch).abs() < 1e-5);
    let mut top = Camera::default();
    (top.yaw, top.pitch) = CubeRegion([0, 0, 1]).yaw_pitch();
    assert_near(top.up(), Vec3::Y);
}

#[test]
fn view_turn_takes_the_short_way_around() {
    let mut state = ModelingViewportState::default();
    state.view.camera.yaw = 3.0;
    state.view.camera.pitch = 0.0;
    let start = Instant::now();

    state.orient(CubeRegion([0, 1, 0]).yaw_pitch(), true);
    state.animate_view(start);
    state.animate_view(start + Duration::from_millis(100));
    let halfway = state.view.camera.yaw;
    state.animate_view(start + Duration::from_secs(1));

    assert!(halfway > 3.0, "turned the long way: {halfway}");
    assert_near(state.view.camera.front(), Vec3::NEG_Y);
}

#[test]
fn face_click_goes_orthographic_until_the_next_orbit() {
    let end = |state: &mut ModelingViewportState| {
        let start = Instant::now();
        state.animate_view(start);
        state.animate_view(start + Duration::from_secs(1));
    };
    let mut state = ModelingViewportState::default();

    state.orient(CubeRegion([0, -1, 0]).yaw_pitch(), true);
    end(&mut state);
    assert!(state.view.camera.is_orthographic());
    state.orbit(0.1, 0.0);
    assert!(!state.view.camera.is_orthographic());

    let edge = CubeRegion([0, -1, 1]);
    state.orient(edge.yaw_pitch(), edge.is_face());
    end(&mut state);
    assert!(!state.view.camera.is_orthographic());
}
