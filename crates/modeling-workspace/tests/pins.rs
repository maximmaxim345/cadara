//! Which pins the view shows and where `Look at` moves the camera.

mod common;

use glam::Vec3;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::pins::{outward, sights, Sight};
use modeling_workspace::viewport::scene_nodes::RichMesh;
use modeling_workspace::viewport::state::ModelingViewportState;
use module::DataSection;
use scene::clip::{Clip, ClipPlane};
use std::sync::Arc;
use uuid::Uuid;

const BOUNDS: iced::Rectangle = iced::Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1000.0,
    height: 700.0,
};

/// A plate of 100 x 100 x 10 mm from the origin.
fn plate() -> Arc<RichMesh> {
    let corners = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (1..)
            .zip(corners)
            .map(|(id, (x, y))| {
                let pos = Point2D::new(x, y);
                (Uuid::from_u128(id), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                let line = SketchEntity::Line {
                    start: Uuid::from_u128(1 + i),
                    end: Uuid::from_u128(1 + (i + 1) % 4),
                };
                (Uuid::from_u128(11 + i), line)
            })
            .collect(),
        ..Sketch::default()
    };
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(100),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    let mut part = PersistentData::default();
    for (id, operation) in [
        (100, ModelingOperation::Sketch(sketch)),
        (200, ModelingOperation::Extrude(extrude)),
    ] {
        part.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    common::drawn(part.build())
}

/// The plate from above, `across` mm of it high around `target`.
fn above(target: Vec3, across: f32) -> ModelingViewportState {
    let mut state = ModelingViewportState::default();
    let camera: &mut Camera = &mut state.view.camera;
    camera.set_view(StandardView::Top);
    camera.set_aspect(BOUNDS.width, BOUNDS.height);
    camera.target = target;
    camera.set_distance(across);
    state
}

/// Runs the camera to where it moves.
fn arrive(state: &mut ModelingViewportState) {
    let start = iced::time::Instant::now();
    state.animate_view(start);
    state.animate_view(start + iced::time::Duration::from_secs(5));
    assert!(state.view.view_animation.is_none());
}

fn sees(state: &ModelingViewportState, clip: Clip, points: &[Vec3]) -> Vec<Sight> {
    sights(&plate(), &state.view.camera, BOUNDS, clip, points)
}

#[test]
fn a_point_off_the_screen_is_not_behind_the_model() {
    let state = above(Vec3::new(10.0, 10.0, 10.0), 30.0);
    let far = Vec3::new(95.0, 95.0, 10.0);
    let at = state.view.camera.to_screen(BOUNDS).at(far);
    assert!(at.is_some_and(|at| !BOUNDS.contains(at)));
    let points = [
        Vec3::new(10.0, 10.0, 10.0),
        far,
        Vec3::new(10.0, 10.0, 0.0),
        Vec3::new(95.0, 95.0, 0.0),
    ];
    assert_eq!(
        sees(&state, Clip::default(), &points),
        [Sight::Clear, Sight::Clear, Sight::Behind, Sight::Behind]
    );
}

#[test]
fn a_section_cuts_points_away_and_frees_those_behind_it() {
    let state = above(Vec3::new(50.0, 50.0, 0.0), 200.0);
    let half = Clip::of([ClipPlane {
        normal: Vec3::Z,
        distance: 5.0,
    }]);
    assert_eq!(
        sees(
            &state,
            half,
            &[Vec3::new(50.0, 50.0, 10.0), Vec3::new(50.0, 50.0, 5.0)]
        ),
        [Sight::Cut, Sight::Clear]
    );
}

#[test]
fn looking_at_a_point_off_the_screen_moves_sideways_at_the_same_zoom() {
    let mut state = above(Vec3::new(10.0, 10.0, 10.0), 30.0);
    let before = state.view.camera.clone();
    let far = Vec3::new(95.0, 95.0, 10.0);
    state.look_at_point(far, None, BOUNDS);
    arrive(&mut state);
    let camera = &state.view.camera;
    assert!((camera.front() - before.front()).length() < 1e-5);
    assert!((camera.distance() - before.distance()).abs() < 1e-3);
    let at = camera.to_screen(BOUNDS).at(far).expect("in front");
    assert!(state.free_rect(BOUNDS).contains(at), "{at:?}");

    // One already in the free part of the view moves nothing.
    let rests = state.view.camera.clone();
    state.look_at_point(far, None, BOUNDS);
    assert!(state.view.view_animation.is_none());
    assert_eq!(state.view.camera, rests);
}

#[test]
fn looking_at_a_point_behind_the_camera_keeps_the_direction_and_the_zoom() {
    let mut state = above(Vec3::new(10.0, 10.0, 10.0), 30.0);
    let before = state.view.camera.clone();
    let behind = Vec3::new(10.0, 10.0, 500.0);
    state.look_at_point(behind, None, BOUNDS);
    arrive(&mut state);
    let camera = &state.view.camera;
    assert!((camera.front() - before.front()).length() < 1e-5);
    assert!((camera.distance() - before.distance()).abs() < 1e-3);
    assert!(camera
        .to_screen(BOUNDS)
        .at(behind)
        .is_some_and(|at| BOUNDS.contains(at)));
}

#[test]
fn looking_at_a_hidden_point_turns_to_it_at_the_same_zoom() {
    let mut state = above(Vec3::new(50.0, 50.0, 10.0), 60.0);
    let distance = state.view.camera.distance();
    let below = Vec3::new(40.0, 60.0, 0.0);
    assert_eq!(sees(&state, Clip::default(), &[below]), [Sight::Behind]);
    let out = outward(&plate(), below).expect("on a face");
    assert!((out - Vec3::NEG_Z).length() < 1e-5, "{out:?}");
    state.look_at_point(below, Some(out), BOUNDS);
    arrive(&mut state);
    assert_eq!(sees(&state, Clip::default(), &[below]), [Sight::Clear]);
    assert!((state.view.camera.distance() - distance).abs() < 1e-3);
    let at = state.view.camera.to_screen(BOUNDS).at(below);
    assert!(at.is_some_and(|at| state.free_rect(BOUNDS).contains(at)));
}
