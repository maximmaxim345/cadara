use glam::Vec3;
use modeling_module::persistent_user_data::SavedView;
use modeling_workspace::viewport::camera::{Camera, Projection, StandardView};
use modeling_workspace::viewport::manipulator::{handles, Handle, Manipulator};
use modeling_workspace::viewport::navigation::{fit_if_covered, unrolled};
use modeling_workspace::viewport::picking::screen_ray;
use modeling_workspace::viewport::state::{FitIfCovered, ModelingViewportState};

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

/// Right three quarters and bottom two thirds of the view, like the area
/// left free by the header and side panel.
fn free_frame() -> iced::Rectangle {
    iced::Rectangle {
        x: 0.25,
        y: 0.33,
        width: 0.75,
        height: 0.67,
    }
}

/// Every corner of the box lands inside the free frame, and the box spans
/// most of the frame along its tighter axis.
fn assert_frames(camera: &Camera, min: Vec3, max: Vec3) {
    let frame = free_frame();
    let px = iced::Rectangle {
        x: frame.x * bounds().width,
        y: frame.y * bounds().height,
        width: frame.width * bounds().width,
        height: frame.height * bounds().height,
    };
    let corners: Vec<iced::Point> = (0..8)
        .map(|i| {
            world_to_screen(
                camera,
                Vec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                ),
            )
        })
        .collect();
    for c in &corners {
        assert!(px.contains(*c), "{c:?} outside {px:?}");
    }
    let span = |f: fn(&iced::Point) -> f32| {
        let values = corners.iter().map(f);
        values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
    };
    let fill = (span(|p| p.x) / px.width).max(span(|p| p.y) / px.height);
    assert!(fill > 0.8, "box fills only {fill} of the frame");
}

#[test]
fn perspective_fit_frames_a_deep_box_in_the_free_area() {
    let mut camera = camera();
    camera.set_view(StandardView::Top);
    let (min, max) = (Vec3::new(10.0, -3.0, 0.0), Vec3::new(14.0, 1.0, 30.0));

    camera.fit(min, max, free_frame());

    assert_frames(&camera, min, max);
}

#[test]
fn orthographic_fit_frames_the_box_in_the_free_area() {
    let mut camera = camera();
    camera.projection = Projection::Orthographic { height: 4.0 };
    let (min, max) = (Vec3::new(-40.0, 5.0, -2.0), Vec3::new(-10.0, 25.0, 2.0));

    camera.fit(min, max, free_frame());

    assert_frames(&camera, min, max);
}

#[test]
fn orbiting_after_a_fit_keeps_the_box_center_in_place() {
    let mut camera = camera();
    let (min, max) = (Vec3::new(10.0, -3.0, 0.0), Vec3::new(14.0, 1.0, 30.0));
    camera.fit(min, max, free_frame());
    let center = world_to_screen(&camera, (min + max) / 2.0);

    camera.rotate(0.4, -0.2);

    assert_near(world_to_screen(&camera, (min + max) / 2.0), center);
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

#[test]
fn sketch_camera_stays_above_tall_geometry() {
    use modeling_module::operation::sketch::{Plane, ResolvedFrame};
    let mut camera = camera();
    let tall = (Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 12.0));
    camera.align_to(&ResolvedFrame::world(Plane::XY), Some(tall));
    let top = world_to_screen(&camera, Vec3::new(0.5, 0.5, 12.0));
    let bottom = world_to_screen(&camera, Vec3::new(0.5, 0.5, 0.0));
    assert_near(top, bottom);
}

fn assert_opens_like(
    frame: &modeling_module::operation::sketch::ResolvedFrame,
    view: StandardView,
) {
    #[allow(clippy::cast_possible_truncation)]
    let vec = |v: nalgebra::Vector3<f64>| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
    let mut sketch = camera();
    sketch.align_to(frame, None);
    let mut standard = camera();
    standard.set_view(view);
    assert!(
        sketch.front().dot(standard.front()) > 0.999,
        "{view:?}: looks along {}",
        sketch.front()
    );
    assert!(
        sketch.right().dot(vec(frame.x_axis)) > 0.999 && sketch.up().dot(vec(frame.y_axis)) > 0.999,
        "{view:?}: sketch axes {:?} {:?} against screen {} {}",
        frame.x_axis,
        frame.y_axis,
        sketch.right(),
        sketch.up()
    );
    assert!(
        standard.right().dot(vec(frame.x_axis)) > 0.999,
        "{view:?}: sketch X {:?} against the view's right {}",
        frame.x_axis,
        standard.right()
    );
}

#[test]
fn face_sketches_open_like_the_standard_view_of_their_side() {
    use modeling_module::operation::sketch::{PlaneFrame, ResolvedFrame};
    use nalgebra::{Point3, Vector3};
    let hint = PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]);
    for (normal, view) in [
        (Vector3::x(), StandardView::Right),
        (-Vector3::x(), StandardView::Left),
        (Vector3::y(), StandardView::Back),
        (-Vector3::y(), StandardView::Front),
        (Vector3::z(), StandardView::Top),
        (-Vector3::z(), StandardView::Bottom),
    ] {
        let frame = ResolvedFrame::on_plane(Point3::from(normal), normal, &hint);
        assert_opens_like(&frame, view);
    }
}

#[test]
fn origin_plane_sketches_open_like_the_standard_views() {
    use modeling_module::operation::sketch::{Plane, ResolvedFrame};
    for (plane, view) in [
        (Plane::XY, StandardView::Top),
        (Plane::XZ, StandardView::Front),
        (Plane::YZ, StandardView::Right),
    ] {
        assert_opens_like(&ResolvedFrame::world(plane), view);
    }
}

#[test]
fn restored_view_shows_the_scene_where_it_was_saved() {
    let new_state = || {
        let mut state = ModelingViewportState::default();
        state
            .view
            .camera
            .set_aspect(bounds().width, bounds().height);
        state.inbox.free_frame = Some(free_frame());
        state.view.scene_bounds = Some((Vec3::new(10.0, -3.0, 0.0), Vec3::new(14.0, 1.0, 3.0)));
        state
    };
    let mut saved = new_state();
    saved.fit_all();
    let corner = Vec3::new(14.0, 1.0, 3.0);
    let mut reopened = new_state();
    reopened.restore_view(&saved.saved_view(), Vec::new());
    assert_near(
        world_to_screen(&reopened.view.camera, corner),
        world_to_screen(&saved.view.camera, corner),
    );
}

#[test]
fn a_saved_view_shows_as_much_at_its_target_as_a_sixty_degree_lens_did_and_saves_back_alike() {
    let view = SavedView {
        target: [12.0, -1.0, 1.5],
        yaw: 0.4,
        pitch: -0.5,
        roll: 0.0,
        distance: 80.0,
        orthographic: false,
        window: None,
        face_view: false,
    };
    let mut state = ModelingViewportState::default();
    state
        .view
        .camera
        .set_aspect(bounds().width, bounds().height);
    state.inbox.free_frame = Some(free_frame());
    state.restore_view(&view, Vec::new());
    let sixty_degree_height = 2.0 * 80.0 * (std::f32::consts::FRAC_PI_6).tan();
    assert!((state.view.camera.view_height() - sixty_degree_height).abs() < 1e-3);
    assert!(
        state.saved_view().same_as(&view),
        "{:?}",
        state.saved_view()
    );
}

#[test]
fn a_saved_view_keeps_its_window_and_one_saved_without_reads_and_saves_back_alike() {
    let mut state = ModelingViewportState::default();
    state
        .view
        .camera
        .set_aspect(bounds().width, bounds().height);
    state.inbox.view_size = bounds().size();
    assert_eq!(state.saved_view().window, Some([1000.0, 600.0]));

    let old = serde_json::json!({
        "target": [6.75, 1.5, 6.0],
        "yaw": 1.75,
        "pitch": 0.25,
        "roll": 0.0,
        "distance": 9.5,
        "orthographic": true
    });
    let read: SavedView = serde_json::from_value(old.clone()).expect("an old view reads");
    assert_eq!(read.window, None);
    assert_eq!(
        serde_json::to_value(read).expect("the view serializes"),
        old
    );
}

#[test]
fn a_view_opened_in_a_narrower_window_shows_what_it_showed_and_saves_back_as_stored() {
    let scene = (Vec3::new(-60.0, -40.0, 0.0), Vec3::new(60.0, 40.0, 8.0));
    let (wide, phone) = (
        iced::Size::new(1600.0, 1000.0),
        iced::Size::new(390.0, 844.0),
    );
    let state = |size: iced::Size| {
        let mut state = ModelingViewportState::default();
        state.view.camera.set_aspect(size.width, size.height);
        state.inbox.view_size = size;
        state.view.scene_bounds = Some(scene);
        state
    };
    let visible = |state: &ModelingViewportState| {
        let height = state.view.camera.view_height();
        (height * state.view.camera.aspect, height)
    };

    let mut saved = state(wide);
    saved.fit_all();
    let whole = saved.saved_view();
    let mut opened = state(phone);
    opened.restore_view(&whole, Vec::new());
    let screen = iced::Rectangle::new(iced::Point::ORIGIN, phone);
    for corner in [
        scene.0,
        scene.1,
        Vec3::new(-60.0, 40.0, 8.0),
        Vec3::new(60.0, -40.0, 0.0),
    ] {
        let at = opened
            .view
            .camera
            .world_to_screen([corner.x.into(), corner.y.into(), corner.z.into()], screen)
            .expect("the corner is in front of the camera");
        assert!(screen.contains(at), "{corner} shows at {at:?}");
    }

    let target = saved.view.camera.target;
    saved.view.camera.zoom_at(0.1, target);
    let close = saved.saved_view();
    let mut opened = state(phone);
    opened.restore_view(&close, Vec::new());
    let ((width, height), (was_width, was_height)) = (visible(&opened), visible(&saved));
    assert!(width >= was_width * 0.999 && height >= was_height * 0.999);
    assert!(
        width < scene.1.x - scene.0.x,
        "the close-up shows the whole scene"
    );
    let kept = opened.saved_view();
    assert!(
        kept.same_as(&close) && kept.window == close.window,
        "{kept:?}"
    );
}

/// A 200 x 60 mm plate seen from the top in a window of `size` with a 256 px left column.
fn plate(size: iced::Size) -> ModelingViewportState {
    let mut state = ModelingViewportState::default();
    state.view.camera.set_aspect(size.width, size.height);
    state.view.camera.set_view(StandardView::Top);
    state.inbox.view_size = size;
    state.view.scene_bounds = Some(plate_box());
    state.inbox.free_frame = Some(beside_left_column(size, 1.0));
    state
}

fn plate_box() -> (Vec3, Vec3) {
    (Vec3::new(-100.0, -30.0, 0.0), Vec3::new(100.0, 30.0, 2.0))
}

/// The free frame between a 256 px left column and `right`, in fractions of the view.
fn beside_left_column(size: iced::Size, right: f32) -> iced::Rectangle {
    let x = 256.0 / size.width;
    iced::Rectangle {
        x,
        y: 0.0,
        width: right - x,
        height: 1.0,
    }
}

fn left_column(size: iced::Size) -> iced::Rectangle {
    iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 256.0 / size.width,
        height: 1.0,
    }
}

fn settle(state: &mut ModelingViewportState) {
    let (min, max) = plate_box();
    let event = iced::Event::Mouse(iced::mouse::Event::CursorEntered);
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, state.inbox.view_size);
    fit_if_covered(
        state,
        &event,
        true,
        |_| true,
        &box_corners(min, max),
        &[],
        bounds,
    );
    let start = iced::time::Instant::now();
    state.animate_view(start);
    state.animate_view(start + iced::time::Duration::from_secs(1));
}

fn plate_on_screen(state: &ModelingViewportState) -> iced::Rectangle {
    let (min, max) = plate_box();
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, state.inbox.view_size);
    state
        .view
        .camera
        .screen_box(&box_corners(min, max), bounds)
        .expect("the plate is in front of the camera")
}

const DEFAULT_WINDOW: iced::Size = iced::Size::new(1024.0, 768.0);

#[test]
fn a_restored_close_up_larger_than_the_view_stays_where_it_was_saved() {
    let mut saved = plate(iced::Size::new(1600.0, 1000.0));
    saved.fit_all();
    saved.view.camera.zoom_at(0.3, Vec3::new(100.0, 0.0, 2.0));
    saved.view.camera.pan(30.0, 0.0);
    let mut opened = plate(DEFAULT_WINDOW);
    opened.restore_view(&saved.saved_view(), vec![left_column(DEFAULT_WINDOW)]);
    let (screen, free) = (
        plate_on_screen(&opened),
        opened.free_rect(iced::Rectangle::new(iced::Point::ORIGIN, DEFAULT_WINDOW)),
    );
    let edge = screen.x + screen.width;
    assert!(
        free.x < edge && edge < free.x + free.width,
        "the plate's edge shows outside the free area at {edge}"
    );
    let shown = opened.view.camera.clone();

    settle(&mut opened);

    assert_eq!(opened.view.camera, shown);
}

#[test]
fn a_restored_whole_scene_ends_inside_the_free_area_of_a_smaller_window() {
    let mut saved = plate(iced::Size::new(2560.0, 1440.0));
    saved.fit_all();
    let stored = saved.saved_view();
    let mut opened = plate(DEFAULT_WINDOW);
    opened.restore_view(&stored, vec![left_column(DEFAULT_WINDOW)]);

    settle(&mut opened);

    let free = opened.free_rect(iced::Rectangle::new(iced::Point::ORIGIN, DEFAULT_WINDOW));
    let screen = plate_on_screen(&opened);
    assert!(screen.is_within(&free), "{screen:?} outside {free:?}");
    let kept = opened.saved_view();
    assert!(
        kept.same_as(&stored) && kept.window == stored.window,
        "{kept:?}"
    );
}

#[test]
fn a_framing_after_a_restore_saves_the_view_it_framed() {
    let mut saved = plate(DEFAULT_WINDOW);
    saved.fit_all();
    let stored = saved.saved_view();
    let mut opened = plate(DEFAULT_WINDOW);
    opened.restore_view(&stored, vec![left_column(DEFAULT_WINDOW)]);
    let dialog = iced::Rectangle {
        x: 0.6,
        y: 0.0,
        width: 0.4,
        height: 1.0,
    };
    opened.inbox.free_frame = Some(beside_left_column(DEFAULT_WINDOW, dialog.x));
    opened.inbox.fit_if_covered = Some(FitIfCovered {
        covers: vec![left_column(DEFAULT_WINDOW), dialog],
        ..FitIfCovered::default()
    });

    settle(&mut opened);

    let framed = opened.view_of(&opened.view.camera);
    assert!(!framed.same_as(&stored), "the dialog framed nothing");
    assert_eq!(opened.saved_view(), framed);
}

#[test]
fn a_small_scene_is_framed_only_when_asked_and_never_at_a_zoom_the_user_chose() {
    let width = |chosen: bool, zoom_in: bool| {
        let mut state = plate(DEFAULT_WINDOW);
        state.fit_all();
        state.view.camera.zoom_at(8.0, Vec3::ZERO);
        if !chosen {
            state.view.framed_zoom = Some(state.view.camera.view_height());
        }
        let before = plate_on_screen(&state).width;
        state.inbox.fit_if_covered = Some(FitIfCovered {
            zoom_in,
            ..FitIfCovered::default()
        });
        settle(&mut state);
        plate_on_screen(&state).width / before
    };

    assert!(width(false, true) > 4.0);
    assert!((width(false, false) - 1.0).abs() < 1e-3);
    assert!((width(true, true) - 1.0).abs() < 1e-3);
}

#[test]
fn projection_toggle_keeps_the_target_size_and_round_trips() {
    let mut state = ModelingViewportState::default();
    state
        .view
        .camera
        .set_aspect(bounds().width, bounds().height);
    let (distance, scale) = (
        state.view.camera.distance(),
        state.view.camera.world_per_pixel(bounds().height),
    );

    state.toggle_projection();
    let orthographic = state.view.camera.projection;
    let ortho_scale = state.view.camera.world_per_pixel(bounds().height);
    state.toggle_projection();

    assert!(matches!(orthographic, Projection::Orthographic { .. }));
    assert!((ortho_scale - scale).abs() < 1e-4);
    assert!(matches!(
        state.view.camera.projection,
        Projection::Perspective { .. }
    ));
    assert!((state.view.camera.distance() - distance).abs() < 1e-3);
}

#[test]
fn sketch_mode_keeps_its_projection_and_leaving_restores_the_choice() {
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            last_active_sketch: Some(uuid::Uuid::nil()),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };

    state.toggle_projection();
    assert!(!state.view.orthographic);

    state.view.last_active_sketch = None;
    state.toggle_projection();
    state.fit_default_view();
    assert!(matches!(
        state.view.camera.projection,
        Projection::Orthographic { .. }
    ));
}

#[test]
fn orthographic_depth_range_returns_after_a_zoom_out_and_back() {
    let mut camera = camera();
    camera.set_orthographic(true);
    let scene = Some((Vec3::splat(-50.0), Vec3::splat(50.0)));
    camera.clip_to(scene);
    let (distance, far) = (camera.distance(), camera.far);

    camera.zoom_at(1000.0, camera.target);
    camera.clip_to(scene);
    camera.zoom_at(0.001, camera.target);
    camera.clip_to(scene);

    assert!((camera.distance() - distance).abs() < distance * 1e-3);
    assert!((camera.far - far).abs() < far * 1e-3);
}

#[test]
fn orthographic_zoom_stops_at_a_finite_height_and_comes_back() {
    let mut camera = camera();
    camera.set_orthographic(true);
    for _ in 0..1000 {
        camera.zoom_at(1.2, Vec3::new(30.0, 20.0, 0.0));
    }
    let Projection::Orthographic { height: out } = camera.projection else {
        panic!("orthographic");
    };
    camera.zoom_at(0.5, camera.target);
    let Projection::Orthographic { height: back } = camera.projection else {
        panic!("orthographic");
    };

    assert!(out.is_finite() && camera.target.is_finite());
    assert!((back - out * 0.5).abs() < out * 1e-3);
}

#[test]
fn orthographic_clip_keeps_a_large_scene_in_front_of_the_camera_while_orbiting() {
    let mut camera = camera();
    camera.target = Vec3::new(0.0, -300.0, 0.0);
    camera.set_distance(150.0);
    camera.set_orthographic(true);
    let scene = (Vec3::splat(-400.0), Vec3::splat(400.0));

    camera.clip_to(Some(scene));
    camera.rotate(std::f32::consts::PI, 0.4);

    for i in 0..8 {
        let corner = Vec3::select(
            glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
            scene.1,
            scene.0,
        );
        assert!(
            camera
                .world_to_screen(corner.to_array().map(f64::from), bounds())
                .is_some(),
            "{corner:?} is clipped"
        );
    }
}

#[test]
fn empty_sketch_centers_its_origin_in_the_free_area() {
    use modeling_module::operation::sketch::{Plane, ResolvedFrame};
    let mut state = ModelingViewportState::default();
    state
        .view
        .camera
        .set_aspect(bounds().width, bounds().height);
    state.inbox.free_frame = Some(free_frame());

    state.align_to_sketch(&ResolvedFrame::world(Plane::XY));

    let frame = free_frame();
    assert_near(
        world_to_screen(&state.view.camera, Vec3::ZERO),
        iced::Point::new(
            frame.center_x() * bounds().width,
            frame.center_y() * bounds().height,
        ),
    );
}

#[test]
fn empty_sketch_opens_at_four_pixels_per_millimeter_up_to_200_mm() {
    use modeling_module::operation::sketch::{Plane, ResolvedFrame};
    let span = |view: iced::Size| {
        let mut state = ModelingViewportState::default();
        state.view.camera.set_aspect(view.width, view.height);
        state.inbox.free_frame = Some(free_frame());
        state.inbox.view_size = view;
        state.align_to_sketch(&ResolvedFrame::world(Plane::XY));
        let frame = free_frame();
        let shorter = (frame.width * view.width).min(frame.height * view.height);
        state.view.camera.world_per_pixel(view.height) * shorter
    };
    assert!((span(bounds().size()) - 0.67 * 600.0 / 4.0).abs() < 1e-3);
    assert!((span(iced::Size::new(3000.0, 2000.0)) - 200.0).abs() < 1e-3);
}

#[test]
fn a_sketch_restored_on_reopening_ends_in_the_saved_view() {
    let (front_yaw, front_pitch) = StandardView::Front.yaw_pitch();
    let mut saved = ModelingViewportState::default();
    saved.view.camera.set_view(StandardView::Front);
    let view = saved.saved_view();
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            last_active_sketch: Some(uuid::Uuid::nil()),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    state.view.camera.set_view(StandardView::Top);

    state.restore_view(&view, Vec::new());
    assert_eq!(state.saved_view(), view);
    state.view.last_active_sketch = None;
    state.leave_sketch();

    assert!((state.view.camera.yaw - front_yaw).abs() < 1e-5);
    assert!((state.view.camera.pitch - front_pitch).abs() < 1e-5);
}

#[test]
fn a_sketch_opened_from_a_face_view_ends_in_it_until_the_next_orbit() {
    let mut state = ModelingViewportState::default();
    state.view.camera.set_view(StandardView::Front);
    state.view.camera.set_orthographic(true);

    state.enter_sketch();
    state.view.last_active_sketch = Some(uuid::Uuid::nil());
    state.view.camera.set_view(StandardView::Top);
    state.view.last_active_sketch = None;
    state.leave_sketch();

    assert!(state.view.camera.is_orthographic());
    state.orbit(0.1, 0.0);
    assert!(!state.view.camera.is_orthographic());
}

#[test]
fn a_face_view_reopens_orthographic_as_it_showed_until_the_next_orbit() {
    let mut saved = plate(DEFAULT_WINDOW);
    saved.view.camera.set_view(StandardView::Front);
    saved.fit_all();
    saved.view.camera.set_orthographic(true);
    let stored = saved.saved_view();
    let mut opened = plate(DEFAULT_WINDOW);
    opened.view.camera.set_view(StandardView::Top);

    opened.restore_view(&stored, vec![left_column(DEFAULT_WINDOW)]);

    assert_eq!(opened.view.camera.projection, saved.view.camera.projection);
    let (shown, was) = (plate_on_screen(&opened), plate_on_screen(&saved));
    assert_near(shown.position(), was.position());
    assert_near(
        iced::Point::new(shown.width, shown.height),
        iced::Point::new(was.width, was.height),
    );
    assert_eq!(opened.saved_view(), stored);
    opened.orbit(0.1, 0.0);
    assert!(!opened.view.camera.is_orthographic());
}

fn box_corners(min: Vec3, max: Vec3) -> Vec<Vec3> {
    (0..8)
        .map(|i| {
            Vec3::select(
                glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
                max,
                min,
            )
        })
        .collect()
}

/// A box framed in the whole view, then panels covering all but the free frame.
fn dialog_over_box() -> (ModelingViewportState, Vec<Vec3>) {
    let (min, max) = (Vec3::splat(-10.0), Vec3::splat(10.0));
    let points = box_corners(min, max);
    let mut state = ModelingViewportState::default();
    state
        .view
        .camera
        .set_aspect(bounds().width, bounds().height);
    state.view.scene_bounds = Some((min, max));
    state.fit_all();
    state.inbox.free_frame = Some(free_frame());
    state.inbox.fit_if_covered = Some(FitIfCovered {
        draft: None,
        covers: vec![
            iced::Rectangle {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 0.33,
            },
            iced::Rectangle {
                x: 0.0,
                y: 0.0,
                width: 0.25,
                height: 1.0,
            },
        ],
        ..FitIfCovered::default()
    });
    (state, points)
}

fn frame_for_dialog(state: &mut ModelingViewportState, points: &[Vec3]) {
    let event = iced::Event::Mouse(iced::mouse::Event::CursorEntered);
    fit_if_covered(state, &event, true, |_| true, points, &[], bounds());
    let start = iced::time::Instant::now();
    state.animate_view(start);
    state.animate_view(start + iced::time::Duration::from_secs(1));
}

#[test]
fn a_dialog_over_the_scene_frames_it_into_the_free_area() {
    let (mut state, points) = dialog_over_box();

    frame_for_dialog(&mut state, &points);

    let frame = free_frame();
    let free = iced::Rectangle {
        x: frame.x * bounds().width,
        y: frame.y * bounds().height,
        width: frame.width * bounds().width,
        height: frame.height * bounds().height,
    };
    let screen = state
        .view
        .camera
        .screen_box(&points, bounds())
        .expect("the box is in front of the camera");
    assert!(screen.is_within(&free), "{screen:?} outside {free:?}");
}

#[test]
fn a_stand_in_model_keeps_the_framing_for_the_model_that_lands() {
    let (mut state, points) = dialog_over_box();
    let event = iced::Event::Mouse(iced::mouse::Event::CursorEntered);
    fit_if_covered(&mut state, &event, false, |_| true, &points, &[], bounds());
    assert!(state.inbox.fit_if_covered.is_some());
}

#[test]
fn a_dialog_beside_the_scene_keeps_the_view() {
    let (mut state, points) = dialog_over_box();
    state.inbox.fit_if_covered = Some(FitIfCovered {
        draft: None,
        covers: vec![iced::Rectangle {
            x: 0.0,
            y: 0.0,
            width: 0.02,
            height: 0.02,
        }],
        ..FitIfCovered::default()
    });
    let before = state.view.camera.clone();

    frame_for_dialog(&mut state, &points);

    assert_eq!(state.view.camera, before);
}

#[test]
fn a_dialog_over_a_zoom_the_user_chose_only_pans() {
    let (mut state, points) = dialog_over_box();
    let target = state.view.camera.target;
    state.view.camera.zoom_at(0.8, target);
    let (height, left) = (
        state.view.camera.view_height(),
        state.view.camera.screen_box(&points, bounds()).unwrap().x,
    );

    frame_for_dialog(&mut state, &points);

    assert!((state.view.camera.view_height() - height).abs() < 1e-4);
    assert!(state.view.camera.screen_box(&points, bounds()).unwrap().x > left + 1.0);
}

/// A close-up of the box in which no part of the free area is empty, with the dialog of a small
/// step at `at` opening over it.
fn dialog_of_a_step_at(at: Vec3) -> (ModelingViewportState, Vec<Vec3>, Vec<Vec3>) {
    let (mut state, points) = dialog_over_box();
    let target = state.view.camera.target;
    state.view.camera.zoom_at(0.4, target);
    if let Some(request) = &mut state.inbox.fit_if_covered {
        request.draft = Some(uuid::Uuid::nil());
    }
    let step = box_corners(at - Vec3::splat(0.5), at + Vec3::splat(0.5));
    (state, points, step)
}

fn open_dialog_of(state: &mut ModelingViewportState, points: &[Vec3], step: &[Vec3]) {
    let event = iced::Event::Mouse(iced::mouse::Event::CursorEntered);
    fit_if_covered(state, &event, true, |_| true, points, step, bounds());
    let start = iced::time::Instant::now();
    state.animate_view(start);
    state.animate_view(start + iced::time::Duration::from_secs(1));
}

#[test]
fn a_dialog_over_its_step_in_a_close_up_pans_the_step_free() {
    for orthographic in [false, true] {
        let (mut state, points, step) = dialog_of_a_step_at(Vec3::new(-2.0, -1.0, 3.0));
        state.view.camera.set_orthographic(orthographic);
        let free = state.free_screen_rect(bounds());
        let before = state.view.camera.clone();
        let covered = before.screen_box(&step, bounds()).unwrap();
        assert!(covered.y + covered.height < free.y, "{covered:?} {free:?}");

        open_dialog_of(&mut state, &points, &step);

        let after = &state.view.camera;
        let shown = after.screen_box(&step, bounds()).unwrap();
        assert!(
            shown.is_within(&free.expand(1.0)),
            "{shown:?} outside {free:?}, orthographic: {orthographic}"
        );
        assert!((after.view_height() - before.view_height()).abs() < 1e-4);
        assert!((after.front() - before.front()).length() < 1e-4);
        assert!((after.up() - before.up()).length() < 1e-4);
    }
}

#[test]
fn a_dialog_beside_its_step_in_a_close_up_keeps_the_view() {
    let (mut state, points, step) = dialog_of_a_step_at(Vec3::new(0.0, 0.0, -3.0));
    let before = state.view.camera.clone();

    open_dialog_of(&mut state, &points, &step);

    assert_eq!(state.view.camera, before);
}

#[test]
fn a_step_too_large_for_the_free_area_shows_its_handle() {
    use modeling_workspace::viewport::value_handle::{HandleShape, HandleTarget, ValueHandle};
    // The second zoom lies so close that the step reaches behind the camera.
    for (closer, value) in [(1.0, 10.0), (0.3, 2.0)] {
        let (mut state, points, _) = dialog_of_a_step_at(Vec3::ZERO);
        let target = state.view.camera.target;
        state.view.camera.zoom_at(closer, target);
        let ahead = state.view.camera.screen_box(&points, bounds()).is_some();
        assert_eq!(ahead, closer > 0.5);
        let handle = ValueHandle {
            target: HandleTarget::Step(uuid::Uuid::nil()),
            number: modeling_module::number::Number::Depth,
            value,
            shape: HandleShape::Arrow {
                zero: Vec3::ZERO,
                direction: Vec3::Z,
            },
        };
        state.tools.value_handle = Some(handle.clone());
        let tip = |state: &ModelingViewportState| {
            let (tip, _) = handle
                .tip_on_screen(handle.value, &state.view.camera, bounds())
                .expect("the arrow lies across the view");
            iced::Point::new(tip.x, tip.y)
        };
        let free = state.free_screen_rect(bounds());
        assert!(!free.contains(tip(&state)));
        let height = state.view.camera.view_height();

        open_dialog_of(&mut state, &points, &points);

        assert!(free.expand(1.0).contains(tip(&state)), "{:?}", tip(&state));
        assert!((state.view.camera.view_height() - height).abs() < 1e-3);
    }
}

#[test]
fn a_closed_dialog_pans_the_scene_out_from_under_a_panel_without_zooming_in() {
    let (mut state, points) = dialog_over_box();
    state.fit_all();
    let height = state.view.camera.view_height();
    state.inbox.free_frame = Some(iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 0.8,
    });
    let bar = iced::Rectangle {
        x: 0.3,
        y: 0.8,
        width: 0.4,
        height: 0.2,
    };
    state.view.camera.pan(0.0, 0.3 * height);
    assert!(state
        .view
        .camera
        .screen_box(&points, bounds())
        .unwrap()
        .intersects(&iced::Rectangle {
            x: 300.0,
            y: 480.0,
            width: 400.0,
            height: 120.0,
        }));
    state.inbox.fit_if_covered = Some(FitIfCovered {
        covers: vec![bar],
        pan_first: true,
        ..FitIfCovered::default()
    });

    frame_for_dialog(&mut state, &points);

    assert!((state.view.camera.view_height() - height).abs() < 1e-4);
    let screen = state.view.camera.screen_box(&points, bounds()).unwrap();
    assert!(screen.y + screen.height <= 480.0 + 1.0, "{screen:?}");
}

type Place = fn(&mut ModelingViewportState);

/// The ways a user places the view.
const PLACES: [(&str, Place); 3] = [
    ("pan", |state| {
        state.view.camera.pan(0.5, 0.0);
    }),
    ("zoom", |state| {
        let target = state.view.camera.target;
        state.view.camera.zoom_at(0.9, target);
    }),
    ("orbit", |state| state.orbit(0.2, 0.0)),
];

/// The box framed beside a dialog that then closes, leaving the whole view free.
fn closed_beside_box() -> (ModelingViewportState, Vec<Vec3>) {
    let (mut state, points) = dialog_over_box();
    frame_for_dialog(&mut state, &points);
    state.inbox.free_frame = None;
    state.inbox.fit_if_covered = Some(FitIfCovered {
        pan_first: true,
        closed: true,
        ..FitIfCovered::default()
    });
    (state, points)
}

#[test]
fn a_closed_dialog_frames_the_view_it_framed_again() {
    let (mut state, points) = closed_beside_box();
    let mut fitted = state.clone();
    fitted.fit_all();
    let beside = state.view.camera.view_height();

    frame_for_dialog(&mut state, &points);

    assert!(state.view.camera.view_height() < 0.9 * beside);
    assert_eq!(state.view.camera, fitted.view.camera);
}

#[test]
fn a_closed_dialog_keeps_a_view_the_user_placed_beside_it() {
    for (name, place) in PLACES {
        let (mut state, points) = closed_beside_box();
        place(&mut state);
        let placed = state.view.camera.clone();

        frame_for_dialog(&mut state, &points);

        assert_eq!(state.view.camera, placed, "{name}");
    }
}

#[test]
fn a_closed_dialog_that_framed_nothing_keeps_the_view() {
    let (mut state, points) = dialog_over_box();
    state.fit_all();
    state.view.scene_bounds = Some((Vec3::splat(-5.0), Vec3::splat(5.0)));
    if let Some(request) = &mut state.inbox.fit_if_covered {
        request.covers.clear();
        request.closed = true;
    }
    let before = state.view.camera.clone();

    frame_for_dialog(&mut state, &points);

    assert_eq!(state.view.camera, before);
}

#[test]
fn a_zoom_out_request_fits_a_scene_too_large_for_the_free_area() {
    let (mut state, points) = dialog_over_box();
    let target = state.view.camera.target;
    state.view.camera.zoom_at(0.8, target);
    if let Some(request) = &mut state.inbox.fit_if_covered {
        request.zoom_out = true;
    }

    frame_for_dialog(&mut state, &points);

    let free = state.free_screen_rect(bounds());
    let screen = state.view.camera.screen_box(&points, bounds()).unwrap();
    assert!(
        screen.width <= free.width + 1.0 && screen.height <= free.height + 1.0,
        "{screen:?} larger than {free:?}"
    );
}

#[test]
fn a_zoom_out_request_frames_a_scene_running_out_of_the_view() {
    let (mut state, points) = dialog_over_box();
    state.view.camera.set_orthographic(true);
    let target = state.view.camera.target;
    state.view.camera.zoom_at(0.3, target);
    state.inbox.fit_if_covered = Some(FitIfCovered {
        draft: None,
        covers: vec![],
        zoom_out: true,
        ..FitIfCovered::default()
    });

    frame_for_dialog(&mut state, &points);

    let screen = state.view.camera.screen_box(&points, bounds()).unwrap();
    assert!(
        screen.is_within(&bounds()),
        "{screen:?} runs out of the view"
    );
}

#[test]
fn a_zoom_out_request_keeps_a_zoom_the_scene_fits_at() {
    let (mut state, points) = dialog_over_box();
    let target = state.view.camera.target;
    state.view.camera.zoom_at(2.5, target);
    let free = state.free_screen_rect(bounds());
    let screen = state.view.camera.screen_box(&points, bounds()).unwrap();
    let height = state.view.camera.view_height();
    state.view.camera.pan(0.0, -0.4 * height);
    let moved = state.view.camera.screen_box(&points, bounds()).unwrap();
    assert!(
        screen.width < free.width && moved.y < free.y,
        "{moved:?} {free:?}"
    );
    if let Some(request) = &mut state.inbox.fit_if_covered {
        request.zoom_out = true;
    }
    let height = state.view.camera.view_height();

    frame_for_dialog(&mut state, &points);

    assert!((state.view.camera.view_height() - height).abs() < 1e-4);
    assert!(state.view.camera.screen_box(&points, bounds()).unwrap().y > moved.y + 1.0);
}

/// The box on screen around the arrows of the placement manipulator.
fn arrows(state: &ModelingViewportState) -> iced::Rectangle {
    let manipulator = state.inbox.manipulator.expect("a manipulator shows");
    let scale = state.manipulator_scale(&manipulator);
    let ends: Vec<_> = handles(&state.view.camera, bounds(), &manipulator, scale)
        .into_iter()
        .filter(|(handle, _)| matches!(handle, Handle::Arrow(_)))
        .flat_map(|(_, line)| line)
        .collect();
    let on_screen = state.view.camera.screen_box(&ends, bounds());
    on_screen.expect("the arrows lie before the camera")
}

/// A box without panels over it and a manipulator on its corner, the box panned `x` of the view's
/// height to the right.
fn arrows_beside_box(x: f32) -> (ModelingViewportState, Vec<Vec3>) {
    let (mut state, points) = dialog_over_box();
    let height = state.view.camera.view_height();
    state.view.camera.pan(-x * height, 0.0);
    state.inbox.free_frame = Some(iced::Rectangle::with_size(iced::Size::UNIT));
    state.inbox.manipulator = Some(Manipulator {
        step: uuid::Uuid::nil(),
        placement: modeling_module::placement::Placement::default(),
        pivot: [10.0, 10.0, 0.0],
        plane: None,
        touch_sized: false,
    });
    state.inbox.fit_if_covered = Some(FitIfCovered {
        zoom_out: true,
        arrows: true,
        ..FitIfCovered::default()
    });
    (state, points)
}

fn is_seen(screen: iced::Rectangle) -> bool {
    screen.is_within(&bounds().expand(1.0))
}

#[test]
fn an_insert_pans_arrows_running_out_of_the_view_into_it() {
    let (mut state, points) = arrows_beside_box(0.35);
    let target = state.view.camera.target;
    state.view.camera.zoom_at(1.3, target);
    let shown = |state: &ModelingViewportState| {
        let screen = state.view.camera.screen_box(&points, bounds());
        screen.expect("the box lies before the camera")
    };
    while is_seen(arrows(&state)) {
        state.view.camera.pan(-0.5, 0.0);
    }
    assert!(
        is_seen(shown(&state)),
        "only the arrows run out of the view"
    );
    let height = state.view.camera.view_height();

    frame_for_dialog(&mut state, &points);

    assert!(is_seen(arrows(&state)), "{:?}", arrows(&state));
    assert!(is_seen(shown(&state)), "{:?}", shown(&state));
    assert!((state.view.camera.view_height() - height).abs() < 1e-4);
}

#[test]
fn an_insert_zooms_out_until_the_scene_and_the_arrows_fit() {
    let (mut state, points) = arrows_beside_box(0.0);
    let free = iced::Rectangle {
        x: 0.4,
        y: 0.0,
        width: 0.2,
        height: 1.0,
    };
    state.inbox.free_frame = Some(free);
    state.fit_all();
    let height = state.view.camera.view_height();
    if let Some(request) = &mut state.inbox.fit_if_covered {
        request.covers = vec![iced::Rectangle {
            x: 0.6,
            y: 0.0,
            width: 0.4,
            height: 1.0,
        }];
    }

    frame_for_dialog(&mut state, &points);

    let all = state.view.camera.screen_box(&points, bounds());
    let all = all.expect("the box shows").union(&arrows(&state));
    let free = state.free_rect(bounds()).expand(1.0);
    assert!(all.is_within(&free), "{all:?} runs out of {free:?}");
    assert!(state.view.camera.view_height() > height);
    assert!(state.zoom_is_framed(), "a dialog closing may zoom out");
}

/// The box framed on its own, then a window so much narrower that a panel covers it.
fn resized_over_box() -> (ModelingViewportState, Vec<Vec3>) {
    let (mut state, points) = dialog_over_box();
    if let Some(request) = &mut state.inbox.fit_if_covered {
        request.zoom_out = true;
        request.pan_first = true;
        request.resized = true;
    }
    (state, points)
}

#[test]
fn a_resized_window_frames_a_covered_view_again() {
    let (mut state, points) = resized_over_box();

    frame_for_dialog(&mut state, &points);

    let free = state.free_screen_rect(bounds());
    let screen = state.view.camera.screen_box(&points, bounds()).unwrap();
    assert!(
        screen.x >= free.x - 1.0 && screen.y >= free.y - 1.0,
        "{screen:?} outside {free:?}"
    );
    assert!(state.view_is_framed(), "the next resize may move it again");
}

#[test]
fn a_resized_window_keeps_a_view_the_user_placed() {
    for (name, place) in PLACES {
        let (mut state, points) = resized_over_box();
        place(&mut state);
        assert!(!state.view_is_framed(), "{name}");
        let placed = state.view.camera.clone();

        frame_for_dialog(&mut state, &points);

        assert_eq!(state.view.camera, placed, "{name}");
        assert_eq!(state.inbox.fit_if_covered, None, "{name}");
    }
}

#[test]
fn a_typed_value_whose_change_stays_in_view_keeps_a_close_up() {
    let (mut state, points) = dialog_over_box();
    state.view.camera.set_orthographic(true);
    let target = state.view.camera.target;
    state.view.camera.zoom_at(0.2, target);
    let near = Vec3::splat(0.5);
    let changed = [near, -near];
    state.inbox.fit_if_covered = Some(FitIfCovered {
        covers: vec![],
        zoom_out: true,
        pan_first: true,
        changed: true,
        ..FitIfCovered::default()
    });
    assert!(!state
        .view
        .camera
        .screen_box(&points, bounds())
        .unwrap()
        .is_within(&bounds()));
    let before = state.view.camera.clone();
    let event = iced::Event::Mouse(iced::mouse::Event::CursorEntered);

    fit_if_covered(
        &mut state,
        &event,
        true,
        |_| true,
        &points,
        &changed,
        bounds(),
    );
    let start = iced::time::Instant::now();
    state.animate_view(start);
    state.animate_view(start + iced::time::Duration::from_secs(1));

    assert_eq!(state.view.camera, before);
}

#[test]
fn a_focus_too_large_for_the_free_area_keeps_a_close_up() {
    for orthographic in [false, true] {
        let (mut state, points) = dialog_over_box();
        state.view.camera.set_orthographic(orthographic);
        let target = state.view.camera.target;
        state.view.camera.zoom_at(0.2, target);
        if let Some(request) = &mut state.inbox.fit_if_covered {
            request.pan_first = true;
            request.focus = points.clone();
        }
        let before = state.view.camera.clone();

        frame_for_dialog(&mut state, &points);

        assert_eq!(state.view.camera, before, "orthographic: {orthographic}");
    }
}

#[test]
fn a_request_frames_a_scene_reaching_past_the_camera() {
    let (mut state, mut points) = dialog_over_box();
    for point in &mut points {
        if point.z > 0.0 {
            point.z = 4000.0;
        }
    }
    state.view.scene_bounds = Some((Vec3::splat(-10.0), Vec3::new(10.0, 10.0, 4000.0)));
    assert!(state.view.camera.screen_box(&points, bounds()).is_none());

    frame_for_dialog(&mut state, &points);

    let screen = state
        .view
        .camera
        .screen_box(&points, bounds())
        .expect("the framed scene lies in front of the camera");
    assert!(
        screen.is_within(&bounds()),
        "{screen:?} runs out of the view"
    );
}

#[test]
fn a_dialog_opened_during_a_turn_frames_once_it_ends() {
    let (mut state, points) = dialog_over_box();
    state.orient(StandardView::Front.yaw_pitch(), false);
    let event = iced::Event::Mouse(iced::mouse::Event::CursorEntered);

    fit_if_covered(&mut state, &event, true, |_| true, &points, &[], bounds());

    assert!(state.inbox.fit_if_covered.is_some());
}

#[test]
fn rotating_around_a_pivot_keeps_it_on_screen_and_takes_its_depth() {
    for orthographic in [false, true] {
        let mut camera = camera();
        camera.set_orthographic(orthographic);
        let pivot = Vec3::new(20.0, -10.0, 15.0);
        let before = world_to_screen(&camera, pivot);
        let depth = (pivot - camera.pos).dot(camera.front());
        camera.rotate_around(pivot, 0.4, -0.3);
        assert_near(world_to_screen(&camera, pivot), before);
        assert!(
            ((camera.target - camera.pos).dot(camera.front()) - depth).abs() < 1e-3,
            "the target sits at the pivot's depth"
        );
        assert_near(
            world_to_screen(&camera, camera.target),
            world_to_screen(&camera, camera.pos + camera.front() * 50.0),
        );
    }
}

#[test]
fn a_roll_keeps_its_pivot_in_place_and_turns_the_scene_counterclockwise() {
    let mut camera = camera();
    camera.set_orthographic(true);
    let pivot = camera.target + camera.up() * 0.5;
    let beside = pivot + camera.right();
    let (pivot_at, beside_at) = (
        world_to_screen(&camera, pivot),
        world_to_screen(&camera, beside),
    );
    camera.roll_around(pivot, 0.3);
    assert_near(world_to_screen(&camera, pivot), pivot_at);
    let (before, after) = (
        beside_at - pivot_at,
        world_to_screen(&camera, beside) - pivot_at,
    );
    // Screen y points down, so a counterclockwise turn lowers the angle.
    let turned = before.y.atan2(before.x) - after.y.atan2(after.x);
    assert!((turned - 0.3).abs() < 1e-3, "turned {turned}");
}

#[test]
fn an_orbit_of_a_rolled_view_moves_the_near_side_with_the_drag() {
    for drag in [iced::Vector::new(40.0, 0.0), iced::Vector::new(0.0, 40.0)] {
        let mut camera = camera();
        camera.roll_around(camera.target, std::f32::consts::FRAC_PI_2);
        let near = camera.target.lerp(camera.pos, 0.5);
        let before = world_to_screen(&camera, near);
        let turn = unrolled(&camera, drag);
        camera.rotate_around(camera.target, -turn.x * 0.002, -turn.y * 0.002);
        let moved = world_to_screen(&camera, near) - before;
        let along = moved.x.mul_add(drag.x, moved.y * drag.y) / drag.x.hypot(drag.y);
        let across = moved.x.mul_add(drag.y, -moved.y * drag.x) / drag.x.hypot(drag.y);
        assert!(
            along > 0.0 && across.abs() < along * 0.05,
            "{drag:?} moved {moved:?}"
        );
    }
}

/// A camera moved with its scene shows every moved point where it showed the point before.
#[test]
fn a_camera_moved_with_the_scene_shows_it_as_before() {
    let points = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(30.0, -10.0, 5.0),
        Vec3::new(-20.0, 15.0, -8.0),
    ];
    let turns = [
        glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        glam::Quat::from_rotation_x(0.7) * glam::Quat::from_rotation_y(-1.1),
        glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
    ];
    for view in [StandardView::Iso, StandardView::Top, StandardView::Front] {
        for rotation in turns {
            let mut before = camera();
            before.set_view(view);
            before.roll = 0.3;
            let translation = Vec3::new(12.0, -4.0, 7.0);
            let mut after = before.clone();
            after.moved_by(rotation, translation);
            for p in points {
                assert_near(
                    world_to_screen(&after, rotation * p + translation),
                    world_to_screen(&before, p),
                );
            }
        }
    }
}
