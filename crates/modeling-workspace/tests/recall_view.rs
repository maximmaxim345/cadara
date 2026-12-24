use glam::Vec3;
use modeling_module::persistent_user_data::SavedView;
use modeling_workspace::viewport::state::{ModelingViewportState, ViewPlace};

const SCENE: (Vec3, Vec3) = (Vec3::new(-60.0, -40.0, 0.0), Vec3::new(60.0, 40.0, 30.0));
const DESKTOP: iced::Size = iced::Size::new(1440.0, 900.0);
const TABLET: iced::Size = iced::Size::new(820.0, 1180.0);
const PHONE: iced::Size = iced::Size::new(390.0, 844.0);

/// The view of a window of `size` whose free area is `free`, in fractions of the view.
fn state(size: iced::Size, free: iced::Rectangle) -> ModelingViewportState {
    let mut state = ModelingViewportState::default();
    state.view.camera.set_aspect(size.width, size.height);
    state.inbox.view_size = size;
    state.view.scene_bounds = Some(SCENE);
    state.inbox.free_frame = Some(free);
    state
}

/// Beside a 256 px left column and a 300 px dialog on the right.
fn desktop_free() -> iced::Rectangle {
    iced::Rectangle::new(
        iced::Point::new(256.0 / DESKTOP.width, 0.0),
        iced::Size::new((DESKTOP.width - 556.0) / DESKTOP.width, 1.0),
    )
}

/// Beside a 256 px left column.
fn tablet_free() -> iced::Rectangle {
    iced::Rectangle::new(
        iced::Point::new(256.0 / TABLET.width, 0.0),
        iced::Size::new(1.0 - 256.0 / TABLET.width, 1.0),
    )
}

/// Above a drawer covering the lower 40 %.
fn phone_free() -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(1.0, 0.6))
}

fn corners() -> Vec<Vec3> {
    let (min, max) = SCENE;
    (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect()
}

fn window(state: &ModelingViewportState) -> iced::Rectangle {
    iced::Rectangle::with_size(state.inbox.view_size)
}

/// The free area of `state` in logical pixels, as a view stores it.
fn frame(state: &ModelingViewportState) -> [f32; 4] {
    let free = state.free_rect(window(state));
    [free.x, free.y, free.width, free.height]
}

fn settle(state: &mut ModelingViewportState) {
    let start = iced::time::Instant::now();
    state.animate_view(start);
    state.animate_view(start + iced::time::Duration::from_secs(1));
}

/// A view that looks at the center of `frame`.
fn whole(frame: Option<[f32; 4]>) -> ViewPlace {
    ViewPlace { frame, aim: None }
}

fn recalled(
    view: &SavedView,
    frame: [f32; 4],
    size: iced::Size,
    free: iced::Rectangle,
) -> ModelingViewportState {
    let mut state = state(size, free);
    state.recall_view(view, whole(Some(frame)));
    settle(&mut state);
    state
}

fn shown(state: &ModelingViewportState) -> iced::Rectangle {
    state
        .view
        .camera
        .screen_box(&corners(), window(state))
        .expect("the scene is in front of the camera")
}

fn assert_inside(shown: iced::Rectangle, area: iced::Rectangle) {
    assert!(
        shown.x >= area.x - 1.0
            && shown.y >= area.y - 1.0
            && shown.x + shown.width <= area.x + area.width + 1.0
            && shown.y + shown.height <= area.y + area.height + 1.0,
        "{shown:?} is not inside {area:?}"
    );
}

/// World width and height the free area of `state` shows at the target.
fn free_span(state: &ModelingViewportState) -> (f32, f32) {
    let free = state.free_rect(window(state));
    let per_pixel = state
        .view
        .camera
        .world_per_pixel_at(state.view.camera.target, state.inbox.view_size.height);
    (free.width * per_pixel, free.height * per_pixel)
}

#[test]
fn a_whole_scene_saved_on_a_desktop_shows_whole_in_the_free_area_of_a_tablet_and_a_phone() {
    let mut saved = state(DESKTOP, desktop_free());
    saved.fit_all();
    settle(&mut saved);
    let view = saved.view_of(&saved.view.camera);
    assert_inside(shown(&saved), saved.free_rect(window(&saved)));
    for (size, free) in [(TABLET, tablet_free()), (PHONE, phone_free())] {
        let opened = recalled(&view, frame(&saved), size, free);
        let area = opened.free_rect(window(&opened));
        let scene = shown(&opened);
        assert_inside(scene, area);
        assert!(
            scene.width > area.width * 0.5 || scene.height > area.height * 0.5,
            "{scene:?} is lost in {area:?}"
        );
        let turned = opened.view_of(&opened.view.camera);
        assert!(
            (turned.yaw - view.yaw).abs() < 1e-5
                && (turned.pitch - view.pitch).abs() < 1e-5
                && (turned.roll - view.roll).abs() < 1e-5,
            "{turned:?} looks along another direction than {view:?}"
        );
        assert_eq!(turned.orthographic, view.orthographic);
    }
}

#[test]
fn a_close_up_shows_as_much_across_and_down_on_another_shape_and_never_zooms_in() {
    let mut saved = state(DESKTOP, desktop_free());
    saved.fit_all();
    settle(&mut saved);
    saved.view.camera.zoom_at(0.2, Vec3::new(60.0, 40.0, 30.0));
    let view = saved.view_of(&saved.view.camera);
    let (across, down) = free_span(&saved);
    for (size, free) in [(TABLET, tablet_free()), (PHONE, phone_free())] {
        let opened = recalled(&view, frame(&saved), size, free);
        let (width, height) = free_span(&opened);
        assert!(
            width >= across * 0.999 && height >= down * 0.999,
            "{size:?} shows {width} x {height} of {across} x {down}"
        );
        assert!(
            width <= across * 1.001 || height <= down * 1.001,
            "{size:?} zooms out further than it needs"
        );
    }

    let mut back = state(PHONE, phone_free());
    back.fit_all();
    settle(&mut back);
    let small = back.view_of(&back.view.camera);
    let opened = recalled(&small, frame(&back), DESKTOP, desktop_free());
    let (width, height) = free_span(&opened);
    let (was_width, was_height) = free_span(&back);
    assert!(width >= was_width * 0.999 && height >= was_height * 0.999);
    assert!(
        opened.saved_view().distance >= small.distance * 0.999,
        "a phone view recalled on a desktop zooms in"
    );
}

#[test]
fn a_view_recalled_where_it_was_saved_is_the_saved_camera() {
    let mut saved = state(DESKTOP, desktop_free());
    saved.fit_all();
    settle(&mut saved);
    saved.view.camera.rotate(0.4, -0.2);
    let view = saved.view_of(&saved.view.camera);
    let mut opened = recalled(&view, frame(&saved), DESKTOP, desktop_free());
    assert!(
        opened.saved_view().same_as(&view),
        "{:?}",
        opened.saved_view()
    );

    opened.toggle_projection();
    let mut orthographic = opened.view_of(&opened.view.camera);
    assert!(orthographic.orthographic);
    orthographic.target = [5.0, 0.0, 0.0];
    let mut again = state(DESKTOP, desktop_free());
    again.recall_view(&orthographic, whole(Some(frame(&saved))));
    settle(&mut again);
    assert!(again.view.camera.is_orthographic());
    assert!(again.saved_view().same_as(&orthographic));
}

#[test]
fn a_view_without_a_free_area_counts_its_whole_window_free() {
    let mut saved = state(
        DESKTOP,
        iced::Rectangle::with_size(iced::Size::new(1.0, 1.0)),
    );
    saved.fit_all();
    settle(&mut saved);
    let view = saved.view_of(&saved.view.camera);
    let mut opened = state(PHONE, phone_free());
    opened.recall_view(&view, whole(None));
    settle(&mut opened);
    assert_inside(shown(&opened), opened.free_rect(window(&opened)));
}

/// Where the corners of the scene lie on screen, in logical pixels.
fn picture(state: &ModelingViewportState) -> Vec<iced::Point> {
    let bounds = window(state);
    corners()
        .iter()
        .map(|c| {
            state
                .view
                .camera
                .world_to_screen(c.to_array().map(f64::from), bounds)
                .expect("the scene is in front of the camera")
        })
        .collect()
}

fn assert_same_picture(before: &[iced::Point], after: &[iced::Point], what: &str) {
    for (b, a) in before.iter().zip(after) {
        assert!(
            b.distance(*a) < 0.5,
            "{what}: saved {before:?}, recalled {after:?}"
        );
    }
}

/// The scene on a desktop with its lens shifted by `shift`, as a dialog leaves it, orthographic
/// or not.
fn shifted(shift: glam::Vec2, orthographic: bool) -> ModelingViewportState {
    let mut saved = state(DESKTOP, desktop_free());
    saved.choose_projection(orthographic);
    saved.fit_all();
    saved.view.camera.rotate(0.3, 0.1);
    saved.view.camera.lens_shift += shift;
    saved
}

#[test]
fn a_view_with_a_shifted_lens_shows_the_same_picture_where_it_was_saved() {
    for orthographic in [false, true] {
        for shift in [(0.0, -0.4), (0.2, 0.0), (-0.15, 0.3)] {
            let saved = shifted(shift.into(), orthographic);
            let (view, place) = saved.named_view();
            let what = format!("shift {shift:?}, orthographic {orthographic}");
            assert_eq!(
                place.frame,
                Some(frame(&saved)),
                "{what}: the whole free area"
            );
            let mut opened = state(DESKTOP, desktop_free());
            opened.recall_view(&view, place);
            settle(&mut opened);
            assert_same_picture(&picture(&saved), &picture(&opened), &what);

            let (again, same) = opened.named_view();
            assert!(again.same_as(&view), "{what}: {again:?} is not {view:?}");
            assert_eq!(same.frame, place.frame);
            let (was, now) = (place.aim.unwrap(), same.aim.unwrap());
            assert!(
                (was[0] - now[0]).abs() < 0.5 && (was[1] - now[1]).abs() < 0.5,
                "{what}: updating the recalled view changes where it looks"
            );

            let mut roomier = state(
                DESKTOP,
                iced::Rectangle::with_size(iced::Size::new(1.0, 1.0)),
            );
            roomier.recall_view(&view, place);
            settle(&mut roomier);
            assert_same_picture(
                &picture(&saved),
                &picture(&roomier),
                &format!("{what}, with the dialog closed"),
            );
        }
    }
}

#[test]
fn a_view_saved_beside_a_dialog_moves_with_the_middle_of_the_free_area() {
    for orthographic in [false, true] {
        let saved = shifted((0.2, -0.3).into(), orthographic);
        let (view, place) = saved.named_view();
        let was = saved.free_rect(window(&saved)).center();
        // The suggestion bar came back below, so the frame is no longer free.
        let mut opened = state(
            DESKTOP,
            iced::Rectangle {
                height: 0.8,
                ..desktop_free()
            },
        );
        opened.recall_view(&view, place);
        settle(&mut opened);
        let now = opened.free_rect(window(&opened)).center();
        let scale = opened.view.camera.view_height() / saved.view.camera.view_height();
        assert!(
            (scale - 1.25).abs() < 1e-3,
            "as much down as before: {scale}"
        );
        let target = |state: &ModelingViewportState| {
            let camera = &state.view.camera;
            camera
                .world_to_screen(view.target.map(f64::from), window(state))
                .expect("the target is in front of the camera")
        };
        let (before, after) = ((target(&saved) - was), (target(&opened) - now));
        assert!(
            (before.x / scale - after.x).hypot(before.y / scale - after.y) < 0.5,
            "{before:?} from the middle when saved, {after:?} now"
        );
    }
}

/// The scene whole in the middle of the free area of a desktop, while the camera looks at a point
/// `x` and `y` of half the window beside it, as dialogs that opened and closed leave it.
fn aimed_beside(x: f32, y: f32, orthographic: bool) -> ModelingViewportState {
    let mut saved = shifted((x, y).into(), orthographic);
    let camera = &mut saved.view.camera;
    let half = camera.view_height() / 2.0;
    camera.pan(x * half * camera.aspect, y * half);
    saved
}

#[test]
fn a_whole_scene_beside_the_point_the_camera_looks_at_shows_whole_in_every_window() {
    for orthographic in [false, true] {
        for (x, y) in [(0.45, 0.0), (-0.5, 0.3), (0.2, -0.6), (0.9, 0.9)] {
            let saved = aimed_beside(x, y, orthographic);
            assert_inside(shown(&saved), saved.free_rect(window(&saved)));
            let (view, place) = saved.named_view();
            for (size, free) in [
                (TABLET, tablet_free()),
                (PHONE, phone_free()),
                (iced::Size::new(1000.0, 700.0), desktop_free()),
            ] {
                let mut opened = state(size, free);
                opened.recall_view(&view, place);
                settle(&mut opened);
                let (scene, area) = (shown(&opened), opened.free_rect(window(&opened)));
                assert_inside(scene, area);
                assert!(
                    scene.width > area.width * 0.4 || scene.height > area.height * 0.4,
                    "{scene:?} is lost in {area:?}"
                );
            }
            let mut back = state(DESKTOP, desktop_free());
            back.recall_view(&view, place);
            settle(&mut back);
            assert_same_picture(&picture(&saved), &picture(&back), "in the same window");
        }
    }
}

#[test]
fn a_scene_behind_the_point_the_camera_looks_at_shows_whole_in_every_window() {
    let mut saved = aimed_beside(0.45, 0.0, false);
    let camera = &mut saved.view.camera;
    // Closer, until the scene almost fills the free area, looking at a point in front of it.
    camera.pos += camera.front() * camera.distance() * 0.08;
    camera.target -= camera.front() * camera.distance() * 0.35;
    let free = saved.free_rect(window(&saved));
    assert_inside(shown(&saved), free);
    let (view, place) = saved.named_view();
    for (size, area) in [(TABLET, tablet_free()), (PHONE, phone_free())] {
        let mut opened = state(size, area);
        opened.recall_view(&view, place);
        settle(&mut opened);
        assert_inside(shown(&opened), opened.free_rect(window(&opened)));
    }
}
