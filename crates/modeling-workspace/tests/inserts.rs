use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::insert::{Insert, InsertError, InsertTarget, Placement};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use modeling_workspace::inserts::{design_of, placement_beside, users_of, ViewInputs};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

struct Fixture {
    reg: project::ModuleRegistry,
    project: project::Project,
    documents: Vec<(project::DocumentId, project::DataId)>,
}

impl Fixture {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        Self {
            reg,
            project: project::Project::new(),
            documents: vec![],
        }
    }

    fn view(&self) -> Arc<project::ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    /// Adds an empty design document and returns its index.
    fn document(&mut self) -> usize {
        let view = self.view();
        let mut cb = project::ChangeBuilder::from(&*view);
        let path = format!("/doc{}", self.documents.len());
        let doc =
            view.create_document::<ModelingModule>(&mut cb, path.as_str().try_into().unwrap());
        let (id, data) = (doc.id, doc.primary);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.documents.push((id, data));
        self.documents.len() - 1
    }

    fn id(&self, document: usize) -> project::DocumentId {
        self.documents[document].0
    }

    fn add(&mut self, document: usize, step: u128, operation: ModelingOperation) {
        let view = self.view();
        let data = view
            .open_data_by_id::<ModelingModule>(self.documents[document].1)
            .unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(step),
                before: None,
                name: format!("Step {step}"),
                operation,
                part_number: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Adds a unit cube with its corner at (`x0`, 0, 0) as steps `step` and `step + 1`.
    fn cube(&mut self, document: usize, x0: f64, step: u128) {
        let corners = [(x0, 0.0), (x0 + 1.0, 0.0), (x0 + 1.0, 1.0), (x0, 1.0)];
        let base = step * 100;
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: corners
                .iter()
                .enumerate()
                .map(|(i, (x, y))| {
                    (
                        Uuid::from_u128(base + i as u128),
                        SketchPoint {
                            pos: Point2D::new(*x, *y),
                            fixed: false,
                        },
                    )
                })
                .collect(),
            entities: (0..4u128)
                .map(|i| {
                    (
                        Uuid::from_u128(base + 10 + i),
                        SketchEntity::Line {
                            start: Uuid::from_u128(base + i),
                            end: Uuid::from_u128(base + (i + 1) % 4),
                        },
                    )
                })
                .collect(),
            constraints: vec![],
            construction: vec![],
            dimension_labels: vec![],
            patterns: vec![],
        };
        self.add(document, step, ModelingOperation::Sketch(sketch));
        self.add(
            document,
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(step),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
            }),
        );
    }

    /// Adds a cylinder of radius 0.5 and height 1 on the origin as steps `step` and `step + 1`.
    fn cylinder(&mut self, document: usize, step: u128) {
        let base = step * 100;
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(
                Uuid::from_u128(base),
                SketchPoint {
                    pos: Point2D::new(0.0, 0.0),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(base + 10),
                SketchEntity::Circle {
                    center: Uuid::from_u128(base),
                    radius: 0.5,
                },
            )],
            constraints: vec![],
            construction: vec![],
            dimension_labels: vec![],
            patterns: vec![],
        };
        self.add(document, step, ModelingOperation::Sketch(sketch));
        self.add(
            document,
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(step),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
            }),
        );
    }

    fn insert(&mut self, document: usize, step: u128, source: usize, dx: f64) {
        let source = self.id(source);
        self.add(
            document,
            step,
            ModelingOperation::Insert(Insert {
                source,
                placement: Placement {
                    translation: [dx, 0.0, 0.0],
                    rotation_deg: [0.0; 3],
                },
                grounded: false,
                target: InsertTarget::Whole,
            }),
        );
    }
}

fn min_x(shape: &occara::shape::Shape) -> f64 {
    shape
        .mesh()
        .vertices()
        .iter()
        .fold(f64::INFINITY, |lo, v| lo.min(v.x()))
}

/// A cube, a document inserting it, and one inserting that, plus an unrelated cube.
fn chain() -> (Fixture, [usize; 4]) {
    let mut f = Fixture::new();
    let [part, sub, top, other] = [f.document(), f.document(), f.document(), f.document()];
    f.cube(part, 0.0, 1);
    f.insert(sub, 10, part, 2.0);
    f.insert(top, 20, sub, 3.0);
    f.cube(other, 0.0, 1);
    (f, [part, sub, top, other])
}

#[test]
fn users_include_documents_inserting_through_others() {
    let (f, [part, sub, top, _]) = chain();
    let view = f.view();
    assert_eq!(
        users_of(&view, f.id(part)),
        BTreeSet::from([f.id(sub), f.id(top)])
    );
    assert!(users_of(&view, f.id(top)).is_empty());
}

#[test]
fn nested_inserts_add_up_their_placements() {
    let (f, [_, _, top, _]) = chain();
    let view = f.view();
    let inserts = ViewInputs::of_view(&view, f.id(top));
    let built = design_of(&view, f.id(top)).unwrap().build_with(&inserts);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((min_x(&built.shape) - 5.0).abs() < 1e-6);
}

#[test]
fn new_inserts_sit_beside_earlier_parts() {
    let (mut f, [part, sub, _, other]) = chain();
    let empty = f.document();
    let view = f.view();
    let built = |document: usize| {
        let inserts = ViewInputs::of_view(&view, f.id(document));
        design_of(&view, f.id(document))
            .unwrap()
            .build_with(&inserts)
    };
    assert_eq!(
        placement_beside(&built(empty), &built(part)),
        Placement::default()
    );
    let beside = placement_beside(&built(sub), &built(other));
    assert_eq!(beside.translation, [13.0, 0.0, 0.0]);
}

#[test]
fn editing_an_inserted_document_invalidates_its_users() {
    let (mut f, [part, _, top, other]) = chain();
    let before = f.view();
    let (tracked, recorder) = project::TrackedProjectView::new(Arc::clone(&before));
    let inserts = ViewInputs::of_tracked(&tracked, f.id(top));
    let _ = design_of(&before, f.id(top)).unwrap().build_with(&inserts);
    let validator = recorder.freeze();

    f.cube(other, 4.0, 3);
    assert!(validator.is_cache_valid(&before, &f.view()));
    let unrelated = f.view();
    f.cube(part, 4.0, 3);
    assert!(!validator.is_cache_valid(&unrelated, &f.view()));
}

#[test]
fn inserting_a_user_fails_as_a_cycle() {
    let (mut f, [part, _, top, _]) = chain();
    f.insert(part, 30, top, 0.0);
    let view = f.view();
    let inserts = ViewInputs::of_view(&view, f.id(part));
    let built = design_of(&view, f.id(part)).unwrap().build_with(&inserts);
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(30));
    assert_eq!(built.errors[0].error, WalkError::Insert(InsertError::Cycle));
}

#[test]
fn only_selection_and_snaps_reach_inserted_faces() {
    use modeling_module::operation::joint::{PartRef, SnapGeometry};
    use modeling_workspace::viewport::camera::Camera;
    use modeling_workspace::viewport::scene_nodes::{rich_mesh, UpdateStateNode};
    use modeling_workspace::viewport::state::{
        ModelingViewportState, PickMode, SnapKind, SnapPick,
    };
    use viewport::{ProjectState, ViewportEvent};

    let (f, [part, sub, _, _]) = chain();
    let view = f.view();
    let (tracked, _recorder) = project::TrackedProjectView::new(Arc::clone(&view));
    let project_state = ProjectState::Valid(tracked, 1);
    let center = iced::Point::new(400.0, 400.0);
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0));
    let built = |document: usize| {
        let inserts = ViewInputs::of_view(&view, f.id(document));
        design_of(&view, f.id(document))
            .unwrap()
            .build_with(&inserts)
    };
    let click_in = |document: usize, x: f32, pick_mode: PickMode, selected_part| {
        let mesh = rich_mesh(&built(document));
        let node = UpdateStateNode {
            data_uuid: f.documents[document].1,
        };
        let mut state = ModelingViewportState {
            camera: Camera {
                pos: glam::Vec3::new(x, 0.5, 5.0),
                yaw: -std::f32::consts::FRAC_PI_2,
                pitch: -std::f32::consts::FRAC_PI_2,
                aspect: 1.0,
                ..Camera::default()
            },
            cursor_position: center,
            pick_mode,
            selected_part,
            ..ModelingViewportState::default()
        };
        for button in [
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
        ] {
            let event = ViewportEvent {
                event: iced::Event::Mouse(button),
                bounds,
                cursor: iced::advanced::mouse::Cursor::Available(center),
            };
            state = node.run(&event, &state, &project_state, &mesh, &None);
        }
        state
    };
    let click =
        |document: usize, x: f32, pick_mode: PickMode| click_in(document, x, pick_mode, None);
    assert_eq!(click(part, 0.5, PickMode::Normal).selected.len(), 1);
    let insert = Uuid::from_u128(10);
    let first = click(sub, 2.5, PickMode::Normal);
    assert!(first.selected.is_empty());
    assert_eq!(first.selected_part, Some(insert));
    let second = click_in(sub, 2.5, PickMode::Normal, Some(insert));
    assert_eq!(second.selected.len(), 1);
    assert_eq!(second.selected_part, None);
    assert!(click(sub, 2.5, PickMode::Faces).selected.is_empty());

    let snaps = click(sub, 2.5, PickMode::Snaps).picked_snaps;
    let [snap] = snaps.as_slice() else {
        panic!("one snap picked, got {snaps:?}");
    };
    assert_eq!(snap.point.kind, SnapKind::FaceCenter);
    assert!(snap.point.at.distance(glam::Vec3::new(2.5, 0.5, 1.0)) < 1e-4);
    let joint_snap = snap.snap(&built(sub)).unwrap();
    assert_eq!(joint_snap.part, PartRef::Insert(Uuid::from_u128(10)));
    let seeded = SnapPick::of(&joint_snap, &built(sub)).unwrap();
    assert_eq!(seeded.pick.name, snap.pick.name);
    assert!(seeded.point.at.distance(snap.point.at) < 1e-4);
    let SnapGeometry::FaceCenter(reference) = joint_snap.at else {
        panic!("a face snaps to its center");
    };
    let [x, y, z] = reference.fingerprint.centroid;
    assert!((x - 0.5).abs() + (y - 0.5).abs() + (z - 1.0).abs() < 1e-9);
}

/// Hovers the center of an 800 px view from a camera at `pos` looking along `yaw` and `pitch`.
fn snap_hover(
    f: &Fixture,
    document: usize,
    pos: glam::Vec3,
    (yaw, pitch): (f32, f32),
) -> modeling_workspace::viewport::state::ModelingViewportState {
    use modeling_workspace::viewport::camera::Camera;
    use modeling_workspace::viewport::scene_nodes::{rich_mesh, UpdateStateNode};
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    use viewport::{ProjectState, ViewportEvent};
    let view = f.view();
    let (tracked, _recorder) = project::TrackedProjectView::new(Arc::clone(&view));
    let project_state = ProjectState::Valid(tracked, 1);
    let center = iced::Point::new(400.0, 400.0);
    let inserts = ViewInputs::of_view(&view, f.id(document));
    let built = design_of(&view, f.id(document))
        .unwrap()
        .build_with(&inserts);
    let state = ModelingViewportState {
        camera: Camera {
            pos,
            yaw,
            pitch,
            aspect: 1.0,
            ..Camera::default()
        },
        pick_mode: PickMode::Snaps,
        ..ModelingViewportState::default()
    };
    let event = ViewportEvent {
        event: iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: center }),
        bounds: iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0)),
        cursor: iced::advanced::mouse::Cursor::Available(center),
    };
    UpdateStateNode {
        data_uuid: f.documents[document].1,
    }
    .run(&event, &state, &project_state, &rich_mesh(&built), &None)
}

#[test]
fn a_face_near_an_edge_snaps_to_its_center() {
    use modeling_workspace::viewport::state::{SnapKind, SnapPoint};
    let (f, [_, sub, _, _]) = chain();
    let tilt = (-std::f32::consts::FRAC_PI_2, -1.2);
    let front = glam::Vec3::new(0.0, -1.2f32.cos(), -1.2f32.sin());
    let state = snap_hover(
        &f,
        sub,
        glam::Vec3::new(2.25, 0.97, 1.0) - front * 4.0,
        tilt,
    );
    let Some((SnapPoint { kind, at }, false)) = state.hovered_snap else {
        panic!("a hollow snap marker, got {:?}", state.hovered_snap);
    };
    assert_eq!(kind, SnapKind::FaceCenter);
    assert!(at.distance(glam::Vec3::new(2.5, 0.5, 1.0)) < 1e-4);
}

#[test]
fn straight_edges_snap_to_their_nearest_end() {
    use modeling_workspace::viewport::state::{SnapKind, SnapPick, SnapPoint};
    let (f, [_, sub, _, _]) = chain();
    // Tilted, so the hidden bottom edge does not project next to the top one.
    let tilt = (-std::f32::consts::FRAC_PI_2, -1.2);
    let front = glam::Vec3::new(0.0, -1.2f32.cos(), -1.2f32.sin());
    let state = snap_hover(
        &f,
        sub,
        glam::Vec3::new(2.98, 0.97, 1.0) - front * 4.0,
        tilt,
    );
    let Some((SnapPoint { kind, at }, true)) = state.hovered_snap else {
        panic!(
            "a filled snap under the cursor, got {:?}",
            state.hovered_snap
        );
    };
    assert!(matches!(kind, SnapKind::EdgeEnd(_)), "{kind:?}");
    assert!(at.distance(glam::Vec3::new(3.0, 1.0, 1.0)) < 1e-4);

    let view = f.view();
    let built = design_of(&view, f.id(sub))
        .unwrap()
        .build_with(&ViewInputs::of_view(&view, f.id(sub)));
    let pick = SnapPick {
        pick: modeling_workspace::viewport::state::SelectedPick {
            name: state.hovered.clone().unwrap(),
            kind: modeling_module::topo::name::SubshapeKind::Edge,
            fingerprint: rich_fingerprint(&built, state.hovered.as_ref().unwrap()),
            planar: true,
            adjacency: vec![],
        },
        point: SnapPoint { kind, at },
        on: None,
    };
    let frame = built.snap_frame(&pick.snap(&built).unwrap()).unwrap();
    let origin = frame.translation.vector;
    assert!((origin - nalgebra::Vector3::new(3.0, 1.0, 1.0)).norm() < 1e-6);
}

fn rich_fingerprint(
    built: &modeling_module::persistent_data::BuiltModel,
    name: &modeling_module::topo::name::TopoName,
) -> modeling_module::topo::name::Fingerprint {
    modeling_workspace::viewport::scene_nodes::rich_mesh(built)
        .edges
        .into_iter()
        .find(|e| &e.name == name)
        .unwrap()
        .fingerprint
}

#[test]
fn curved_faces_snap_to_the_nearest_circle_center() {
    use modeling_workspace::viewport::state::{SnapKind, SnapPoint};
    let mut f = Fixture::new();
    let part = f.document();
    f.cylinder(part, 1);
    let front = (std::f32::consts::FRAC_PI_2, 0.0);
    let state = snap_hover(&f, part, glam::Vec3::new(0.2, -5.0, 0.3), front);
    let Some((SnapPoint { kind, at }, _)) = state.hovered_snap else {
        panic!("a snap under the cursor, got {:?}", state.hovered_snap);
    };
    assert_eq!(kind, SnapKind::CircleCenter);
    assert!(at.distance(glam::Vec3::ZERO) < 1e-4, "{at}");
}
