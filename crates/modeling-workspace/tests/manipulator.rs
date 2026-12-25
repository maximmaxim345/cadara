mod common;
use common::shown;
use glam::Vec3;
use modeling_module::occurrence::isometry;
use modeling_module::placement::Placement;
use modeling_module::tool::sizes::Rounding;
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::manipulator::{
    handles, Drag, Handle, Manipulator, Moved, PlaneAxes,
};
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

/// Screen point `px` pixels out from `start` along the world `direction`.
fn along(camera: &Camera, start: Vec3, direction: Vec3, px: f32) -> iced::Point {
    let unit = camera.world_per_pixel_at(start, 800.0);
    screen(camera, start + direction * px * unit)
}

fn drag(
    camera: &Camera,
    handle: Handle,
    start: Placement,
    from: iced::Point,
    to: iced::Point,
    fine: bool,
) -> (Drag, Moved) {
    let mut drag = Drag::new(handle, &on_axes(start, None), camera, bounds(), from);
    let moved = drag
        .update(camera, bounds(), to, fine, Uuid::nil(), None)
        .expect("the view answers the drag");
    (drag, moved)
}

fn on_axes(placement: Placement, plane: Option<PlaneAxes>) -> Manipulator {
    Manipulator {
        step: Uuid::nil(),
        placement,
        pivot: [0.0; 3],
        plane,
        touch_sized: false,
    }
}

/// The XZ plane, its axes along world X and Z.
const XZ: PlaneAxes = PlaneAxes {
    x: Vec3::X,
    y: Vec3::Z,
};

fn at(x: f64) -> Placement {
    Placement {
        translation: [x, 0.0, 0.0],
        rotation_deg: [0.0; 3],
    }
}

#[test]
fn arrow_drags_move_by_twentieths_of_an_inch_in_a_document_in_inches() {
    let camera = camera(StandardView::Iso);
    let start = at(0.0);
    let from = along(&camera, Vec3::ZERO, Vec3::X, 40.0);
    let mut drag = Drag::new(
        Handle::Arrow(0),
        &on_axes(start, None),
        &camera,
        bounds(),
        from,
    );
    drag.rounding = Rounding::Inches;
    let to = along(&camera, Vec3::ZERO, Vec3::X, 140.0);
    let moved = drag
        .update(&camera, bounds(), to, false, Uuid::nil(), None)
        .expect("the view answers the drag");
    let steps = moved.placement.translation[0] / (0.05 * 25.4);
    assert!(
        steps.round() != 0.0 && (steps - steps.round()).abs() < 1e-9,
        "{steps}"
    );
}

#[test]
fn arrow_drags_move_along_their_axis_only() {
    let camera = camera(StandardView::Iso);
    let start = at(5.0);
    let origin = Vec3::new(5.0, 0.0, 0.0);
    let grab = along(&camera, origin, Vec3::X, 50.0);
    let outward = along(&camera, origin, Vec3::X, 90.0);
    let (drag, moved) = drag(&camera, Handle::Arrow(0), start, grab, outward, true);
    let [x, y, z] = moved.placement.translation;
    assert!(x > 5.0, "{x}");
    assert!(y.abs() < 1e-9 && z.abs() < 1e-9);
    assert!((drag.value - (x - 5.0)).abs() < 1e-9);
    assert!(moved.first);

    let inward = along(&camera, origin, Vec3::X, 10.0);
    let (_, back) = self::drag(&camera, Handle::Arrow(0), start, grab, inward, true);
    assert!(back.placement.translation[0] < 5.0);
}

#[test]
fn ring_drags_turn_about_the_world_axis() {
    let camera = camera(StandardView::Iso);
    let start = Placement {
        translation: [0.0; 3],
        rotation_deg: [0.0, 0.0, 90.0],
    };
    let from = along(
        &camera,
        Vec3::ZERO,
        Vec3::new(0.0, 1.0, 1.0).normalize(),
        40.0,
    );
    let to = along(
        &camera,
        Vec3::ZERO,
        Vec3::new(0.0, 0.2, 1.0).normalize(),
        40.0,
    );
    let (drag, moved) = drag(&camera, Handle::Ring(0), start, from, to, true);
    let turned = nalgebra::UnitQuaternion::from_axis_angle(
        &nalgebra::Vector3::x_axis(),
        drag.value.to_radians(),
    ) * isometry(&start).rotation;
    assert!(drag.value.abs() > 1.0);
    assert!(isometry(&moved.placement).rotation.angle_to(&turned) < 1e-9);
    assert_eq!(moved.placement.translation, start.translation);
}

#[test]
fn ring_drags_putting_the_x_axis_upright_keep_the_turn_about_it() {
    let camera = camera(StandardView::Iso);
    let grab = |direction| along(&camera, Vec3::ZERO, direction, 40.0);
    for degrees in (0..360).map(f64::from) {
        for (ring, z, from, to) in [(1, 0.0, Vec3::X, Vec3::Z), (0, 90.0, Vec3::Y, Vec3::Z)] {
            let start = Placement {
                translation: [0.0; 3],
                rotation_deg: [degrees, 0.0, z],
            };
            let (drag, moved) = drag(
                &camera,
                Handle::Ring(ring),
                start,
                grab(from),
                grab(to),
                false,
            );
            assert_eq!(drag.value.abs(), 90.0);
            let turned = nalgebra::UnitQuaternion::from_axis_angle(
                &nalgebra::Vector3::ith_axis(ring),
                drag.value.to_radians(),
            ) * isometry(&start).rotation;
            assert!(isometry(&moved.placement).rotation.angle_to(&turned) < 1e-9);
        }
    }
}

#[test]
fn ring_drags_snap_to_15_degrees() {
    let camera = camera(StandardView::Iso);
    let from = along(&camera, Vec3::ZERO, Vec3::X, 40.0);
    let to = along(
        &camera,
        Vec3::ZERO,
        Vec3::new(1.0, 0.4, 0.0).normalize(),
        40.0,
    );
    let start = Placement {
        translation: [0.0; 3],
        rotation_deg: [0.0, 0.0, 7.0],
    };
    let (drag, moved) = drag(&camera, Handle::Ring(2), start, from, to, false);
    let z = moved.placement.rotation_deg[2];
    assert!(drag.value.abs() >= 1.0);
    assert!(
        (drag.value / 15.0 - (drag.value / 15.0).round()).abs() < 1e-9,
        "{z}"
    );
    assert!((z - 7.0 - drag.value).abs() < 1e-9);
}

#[test]
fn arrow_drags_snap_to_whole_millimeters() {
    let camera = camera(StandardView::Iso);
    let start = at(0.37);
    let origin = Vec3::new(0.37, 0.0, 0.0);
    let grab = along(&camera, origin, Vec3::X, 50.0);
    let outward = along(&camera, origin, Vec3::X, 413.0);
    let (drag, moved) = drag(&camera, Handle::Arrow(0), start, grab, outward, false);
    let x = moved.placement.translation[0];
    assert!(drag.value >= 1.0, "{x}");
    assert!((drag.value - drag.value.round()).abs() < 1e-9, "{x}");
    assert!((drag.value - (x - 0.37)).abs() < 1e-9);
}

#[test]
fn a_snapped_drag_back_to_its_press_returns_the_start_off_the_grid() {
    let camera = camera(StandardView::Iso);
    let start = Placement {
        translation: [0.37, 0.2, 0.0],
        rotation_deg: [10.0, 7.0, 3.0],
    };
    let origin = Vec3::new(0.37, 0.2, 0.0);
    let press = along(&camera, origin, Vec3::Y, 40.0);
    let away = along(&camera, origin, Vec3::new(0.3, 1.0, 0.6).normalize(), 90.0);
    for handle in [Handle::Arrow(0), Handle::Center, Handle::Ring(0)] {
        let mut drag = Drag::new(handle, &on_axes(start, None), &camera, bounds(), press);
        let out = drag.update(&camera, bounds(), away, false, Uuid::nil(), None);
        let back = drag
            .update(&camera, bounds(), press, false, Uuid::nil(), out)
            .expect("the view answers the drag");
        assert_eq!(back.placement, start, "{handle:?}");
    }
}

#[test]
fn center_drags_stay_in_the_view_plane() {
    let camera = camera(StandardView::Top);
    let origin = screen(&camera, Vec3::ZERO);
    let to = iced::Point::new(origin.x + 30.0, origin.y - 20.0);
    let (_, moved) = drag(&camera, Handle::Center, at(0.0), origin, to, true);
    let [x, y, z] = moved.placement.translation;
    assert!(x.abs() > 1e-3 && y.abs() > 1e-3);
    assert!(z.abs() < 1e-6, "{z}");
}

#[test]
fn a_manipulator_in_a_plane_offers_only_in_plane_handles() {
    let camera = camera(StandardView::Iso);
    let offered: Vec<Handle> = handles(&camera, bounds(), &on_axes(at(0.0), Some(XZ)), 1.0)
        .into_iter()
        .map(|(handle, _)| handle)
        .collect();
    assert_eq!(
        offered,
        [Handle::Arrow(0), Handle::Arrow(1), Handle::Ring(2)]
    );
}

#[test]
fn center_drags_in_a_plane_shift_along_its_axes() {
    let camera = camera(StandardView::Iso);
    let manipulator = on_axes(at(0.0), Some(XZ));
    let origin = screen(&camera, Vec3::ZERO);
    let to = iced::Point::new(origin.x + 30.0, origin.y - 20.0);
    let mut drag = Drag::new(Handle::Center, &manipulator, &camera, bounds(), origin);
    let moved = drag
        .update(&camera, bounds(), to, true, Uuid::nil(), None)
        .expect("the view answers the drag");
    let [x, z, normal] = moved.placement.translation;
    let world = Vec3::new(x as f32, 0.0, z as f32);
    assert!(x.abs() > 1e-3 && z > 1e-3, "{x} {z}");
    assert!(normal.abs() < 1e-12, "{normal}");
    // The dragged point stays under the cursor.
    let under = screen(&camera, world);
    assert!((under.x - to.x).abs() < 0.5 && (under.y - to.y).abs() < 0.5);
}

#[test]
fn snapped_center_drags_keep_the_depth_axis() {
    for (view, depth) in [
        (StandardView::Front, 1),
        (StandardView::Right, 0),
        (StandardView::Top, 2),
    ] {
        let camera = camera(view);
        let mut start = at(0.0);
        start.translation[depth] = 0.37;
        let mut point = Vec3::ZERO;
        point[depth] = 0.37;
        let origin = screen(&camera, point);
        let to = iced::Point::new(origin.x + 330.0, origin.y - 270.0);
        let (_, moved) = drag(&camera, Handle::Center, start, origin, to, false);
        let depth_value = moved.placement.translation[depth];
        assert!(
            (depth_value - 0.37).abs() < 1e-12,
            "{view:?}: {depth_value}"
        );
    }
}

#[test]
fn a_press_on_a_handle_neither_pans_nor_picks() {
    use modeling_module::ModelingModule;
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    let mut registry = project::ModuleRegistry::new();
    registry.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&registry).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &registry).unwrap();
    let view = std::sync::Arc::new(project.create_view(&registry).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);
    let mesh = std::sync::Arc::new(modeling_workspace::viewport::scene_nodes::rich_mesh(
        &modeling_module::persistent_data::PersistentData::default().build(),
    ));

    let camera = camera(StandardView::Iso);
    let grab = along(&camera, Vec3::ZERO, Vec3::Y, 50.0);
    let release = along(&camera, Vec3::ZERO, Vec3::Y, 90.0);
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera.clone(),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            manipulator: Some(on_axes(at(0.0), None)),
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let node = UpdateStateNode { data_uuid: data };
    for (event, cursor) in [
        (iced::mouse::Event::CursorMoved { position: grab }, grab),
        (
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
            grab,
        ),
        (
            iced::mouse::Event::CursorMoved { position: release },
            release,
        ),
        (
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
            release,
        ),
    ] {
        let event = ViewportEvent::new(
            iced::Event::Mouse(event),
            bounds(),
            iced::advanced::mouse::Cursor::Available(cursor),
        );
        state = node.run(
            &event,
            &state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        );
    }
    assert_eq!(state.view.camera.pos, camera.pos);
    assert!(state.view.selected.is_empty());
    let moved = state
        .outbox
        .iter()
        .find_map(|request| match request {
            modeling_workspace::viewport::outbox::ViewRequest::ManipulatorMoved(moved) => {
                Some(*moved)
            }
            _ => None,
        })
        .expect("the drag moved the insert");
    assert!(moved.placement.translation[1] > 0.0);
    assert!(state.tools.manipulator_drag.is_none());
}

#[test]
fn a_finger_turns_a_ring_only_once_clear_of_its_axis() {
    // Seen steeply from the side a ring passes close to its axis on screen.
    let camera = camera(StandardView::Top);
    let manipulator = on_axes(Placement::default(), None);
    let at = |right: f32, up: f32| {
        let unit = camera.world_per_pixel_at(Vec3::ZERO, 800.0);
        screen(&camera, Vec3::new(right, up, 0.0) * unit)
    };
    let press = at(10.0, 0.0);
    let ring = Drag::new(Handle::Ring(2), &manipulator, &camera, bounds(), press);
    let turned = |mut drag: Drag| {
        [(-8.0, -1.0), (-20.0, 0.0), (0.0, -20.0)].map(|(right, up)| {
            let _ = drag.update(&camera, bounds(), at(right, up), false, Uuid::nil(), None);
            drag.value
        })
    };
    let finger = ring.clone().by_finger(&camera, bounds(), press);
    assert_eq!(turned(finger), [0.0, 0.0, 90.0]);
    assert_eq!(turned(ring), [-180.0, -180.0, -90.0]);
}
