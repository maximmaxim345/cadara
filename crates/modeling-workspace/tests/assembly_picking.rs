mod common;
use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use common::shown;
use model_cache::ModelCache;
use model_mesh::mesh_cache::SharedModel;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh, UpdateStateNode};
use modeling_workspace::viewport::state::{DrawnPoints, ModelingViewportState, PickMode};
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use std::sync::Arc;
use uuid::Uuid;
use viewport::{ProjectState, ViewportEvent};

const PLACED: u128 = 10;

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
    documents: usize,
}

impl Fixture {
    fn new() -> Self {
        let reg = modules::registry();
        Self {
            reg,
            project: Project::new(),
            documents: 0,
        }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn document<M: module::Module>(&mut self) -> DataId {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        self.documents += 1;
        let path = format!("/doc{}", self.documents);
        let data = view
            .create_document::<M>(&mut cb, path.as_str().try_into().unwrap())
            .primary;
        self.project.apply_changes(cb, &self.reg).unwrap();
        data
    }

    fn add(&mut self, part: DataId, step: u128, operation: ModelingOperation) {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(step),
                before: None,
                name: format!("Step {step}"),
                operation,
                part_number: None,
                joins_touching: true,
                folder: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Sketches `entities` on `points` as step `step` and extrudes it 1 mm as `step + 1`.
    fn extruded(
        &mut self,
        part: DataId,
        step: u128,
        points: &[(f64, f64)],
        entities: Vec<SketchEntity>,
    ) {
        let base = step * 100;
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: points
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
            entities: entities
                .into_iter()
                .enumerate()
                .map(|(i, entity)| (Uuid::from_u128(base + 10 + i as u128), entity))
                .collect(),
            ..Sketch::default()
        };
        self.add(part, step, ModelingOperation::Sketch(sketch));
        self.add(
            part,
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(step),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
    }

    /// A part holding a unit cube with its corner at the origin.
    fn cube(&mut self) -> DataId {
        let part = self.document::<ModelingModule>();
        let lines = (0..4u128)
            .map(|i| SketchEntity::Line {
                start: Uuid::from_u128(100 + i),
                end: Uuid::from_u128(100 + (i + 1) % 4),
            })
            .collect();
        self.extruded(
            part,
            1,
            &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
            lines,
        );
        part
    }

    /// An assembly placing `source` as instance [`PLACED`] at `dx` along X.
    fn assembly_of(&mut self, source: DataId, dx: f64) -> DataId {
        let assembly = self.document::<AssemblyModule>();
        let view = self.view();
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(
            AssemblyTransaction::AddInstance(Instance {
                id: Uuid::from_u128(PLACED),
                source,
                target: InstanceTarget::Whole,
                name: String::new(),
                number: 1,
                placement: Placement {
                    translation: [dx, 0.0, 0.0],
                    rotation_deg: [0.0; 3],
                },
                grounded: true,
                expressions: Default::default(),
                overrides: ParameterOverrides::new(),
                origin: None,
                flexible: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
        assembly
    }

    fn built(&self, data: DataId) -> Arc<BuiltModel> {
        let shown = ModelCache::new(modules::kinds())
            .shown(&self.view(), data)
            .unwrap();
        Arc::clone(shown.model())
    }

    /// Runs `events` at the center of an 800 px view on `data` from `state`.
    fn run(
        &self,
        data: DataId,
        mut state: ModelingViewportState,
        events: &[iced::mouse::Event],
    ) -> ModelingViewportState {
        let (tracked, _recorder) = project::TrackedProjectView::new(self.view());
        let project_state = ProjectState::new(tracked);
        let center = iced::Point::new(400.0, 400.0);
        let built = self.built(data);
        let mesh = Arc::new(RichMesh {
            model: Some(SharedModel(Arc::clone(&built), true)),
            ..rich_mesh(&built)
        });
        state.view.cursor_position = center;
        for event in events {
            let event = ViewportEvent::new(
                iced::Event::Mouse(*event),
                iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0)),
                iced::advanced::mouse::Cursor::Available(center),
            );
            state = UpdateStateNode { data_uuid: data }.run(
                &event,
                &state,
                &project_state,
                &shown(&mesh),
                &mesh,
                &None,
                &DrawnPoints::default(),
                &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
            );
        }
        state
    }
}

/// A cube part and an assembly placing it 2 mm along X.
fn table() -> (Fixture, DataId, DataId) {
    let mut f = Fixture::new();
    let part = f.cube();
    let assembly = f.assembly_of(part, 2.0);
    (f, part, assembly)
}

/// A camera with the lens the pixel distances of these scenes were laid out for.
fn camera(pos: glam::Vec3, (yaw, pitch): (f32, f32)) -> Camera {
    Camera {
        pos,
        yaw,
        pitch,
        aspect: 1.0,
        projection: modeling_workspace::viewport::camera::Projection::Perspective {
            fov: modeling_workspace::viewport::camera::SAVED_FOV,
        },
        ..Camera::default()
    }
}

const CLICK: [iced::mouse::Event; 2] = [
    iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
    iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
];

/// Hovers the center of the view from a camera at `pos` looking along `yaw` and `pitch`.
fn snap_hover(
    f: &Fixture,
    data: DataId,
    pos: glam::Vec3,
    angles: (f32, f32),
) -> ModelingViewportState {
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera(pos, angles),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Snaps,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let moved = iced::mouse::Event::CursorMoved {
        position: iced::Point::new(400.0, 400.0),
    };
    f.run(data, state, &[moved])
}

#[test]
fn only_selection_and_snaps_reach_placed_faces() {
    use model_mesh::snap::SnapKind;
    use modeling_module::snap::SnapGeometry;
    use modeling_workspace::viewport::state::SnapPick;

    let (f, part, assembly) = table();
    let click_in = |data: DataId, x: f32, pick_mode: PickMode, selected_parts| {
        let state = ModelingViewportState {
            view: modeling_workspace::viewport::state::ViewState {
                camera: camera(
                    glam::Vec3::new(x, 0.5, 5.0),
                    (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2),
                ),
                selected_parts,
                ..Default::default()
            }
            .into(),
            inbox: modeling_workspace::viewport::state::Inbox {
                pick_mode,
                ..Default::default()
            }
            .into(),
            ..ModelingViewportState::default()
        };
        f.run(data, state, &CLICK)
    };
    let click =
        |data: DataId, x: f32, pick_mode: PickMode| click_in(data, x, pick_mode, Vec::new());
    assert_eq!(click(part, 0.5, PickMode::Normal).view.selected.len(), 1);
    let placed = Uuid::from_u128(PLACED);
    let first = click(assembly, 2.5, PickMode::Normal);
    assert!(first.view.selected.is_empty());
    assert_eq!(first.view.selected_parts, [placed]);
    let second = click_in(assembly, 2.5, PickMode::Normal, vec![placed]);
    assert_eq!(second.view.selected.len(), 1);
    assert!(second.view.selected_parts.is_empty());
    assert!(click(assembly, 2.5, PickMode::Faces)
        .view
        .selected
        .is_empty());

    let snaps = click(assembly, 2.5, PickMode::Snaps)
        .view
        .picked_snaps
        .clone();
    let [snap] = snaps.as_slice() else {
        panic!("one snap picked, got {snaps:?}");
    };
    assert_eq!(snap.point.kind, SnapKind::FaceCenter);
    assert!(snap.point.at.distance(glam::Vec3::new(2.5, 0.5, 1.0)) < 1e-4);
    let built = f.built(assembly);
    let joint_snap = snap.snap(&built).unwrap();
    assert_eq!(joint_snap.instance, placed);
    let seeded = SnapPick::of(&joint_snap, &built).unwrap();
    assert_eq!(seeded.pick.name, snap.pick.name);
    assert!(seeded.point.at.distance(snap.point.at) < 1e-4);
    let SnapGeometry::FaceCenter(reference) = joint_snap.at else {
        panic!("a face snaps to its center");
    };
    let [x, y, z] = reference.fingerprint.centroid;
    assert!((x - 0.5).abs() + (y - 0.5).abs() + (z - 1.0).abs() < 1e-9);
}

/// Clicks the center of the view looking down on `x`, `y` in `pick_mode`.
fn click_down(
    f: &Fixture,
    data: DataId,
    (x, y): (f32, f32),
    pick_mode: PickMode,
) -> ModelingViewportState {
    let down = -std::f32::consts::FRAC_PI_2;
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera(glam::Vec3::new(x, y, 5.0), (down, down)),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    f.run(data, state, &CLICK)
}

const PART_SNAPS: [PickMode; 2] = [
    PickMode::PartSnaps { planes: false },
    PickMode::PartSnaps { planes: true },
];

#[test]
fn an_align_picks_snaps_of_its_own_part_and_leaves_placed_parts() {
    use modeling_workspace::viewport::state::SnapPick;
    let (f, part, assembly) = table();
    let built = f.built(part);
    for mode in PART_SNAPS {
        let clicked = click_down(&f, part, (0.5, 0.5), mode);
        let [snap] = clicked.view.picked_snaps.as_slice() else {
            panic!("one snap picked, got {:?}", clicked.view.picked_snaps);
        };
        let pick = snap.align_pick(&built).unwrap();
        let shown = SnapPick::of_align(&pick, &built).unwrap();
        assert_eq!(shown.pick.name, snap.pick.name);
        assert_eq!(shown.point.kind, snap.point.kind);
        assert!(shown.point.at.distance(glam::Vec3::new(0.5, 0.5, 1.0)) < 1e-4);
        assert!(clicked.outbox.iter().next().is_none());

        let placed = click_down(&f, assembly, (2.5, 0.5), mode);
        assert!(placed.view.picked_snaps.is_empty());
        assert!(
            placed.outbox.iter().next().is_none(),
            "a placed part covers the planes behind it"
        );
    }
}

#[test]
fn an_align_picks_an_origin_plane_beside_the_model_for_its_to_only() {
    use modeling_module::operation::sketch::Plane;
    use modeling_workspace::viewport::outbox::ViewRequest;
    use modeling_workspace::viewport::plane_pick::PlaneCandidate;
    let (f, part, _) = table();
    let planes = PART_SNAPS.map(|mode| {
        let clicked = click_down(&f, part, (6.0, -4.0), mode);
        assert!(clicked.view.picked_snaps.is_empty());
        clicked
            .outbox
            .iter()
            .filter_map(|r| match r {
                ViewRequest::PlanePicked(plane) => Some(plane.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(planes, [vec![], vec![PlaneCandidate::World(Plane::XY)]]);
}

/// A view tilted down onto the front of the model, so hidden edges don't project onto the top ones.
fn tilted(at: glam::Vec3) -> (glam::Vec3, (f32, f32)) {
    let front = glam::Vec3::new(0.0, -1.2f32.cos(), -1.2f32.sin());
    (at - front * 4.0, (-std::f32::consts::FRAC_PI_2, -1.2))
}

#[test]
fn a_face_near_an_edge_snaps_to_its_center() {
    use model_mesh::snap::{SnapKind, SnapPoint};
    let (f, _, assembly) = table();
    let (pos, angles) = tilted(glam::Vec3::new(2.25, 0.97, 1.0));
    let state = snap_hover(&f, assembly, pos, angles);
    let Some((SnapPoint { kind, at }, false)) = state.view.hovered_snap else {
        panic!("a hollow snap marker, got {:?}", state.view.hovered_snap);
    };
    assert_eq!(kind, SnapKind::FaceCenter);
    assert!(at.distance(glam::Vec3::new(2.5, 0.5, 1.0)) < 1e-4);
}

#[test]
fn straight_edges_snap_to_their_nearest_end() {
    use model_mesh::snap::{SnapKind, SnapPoint};
    use modeling_workspace::viewport::state::{SelectedPick, SnapPick};
    let (f, _, assembly) = table();
    let (pos, angles) = tilted(glam::Vec3::new(2.98, 0.97, 1.0));
    let state = snap_hover(&f, assembly, pos, angles);
    let Some((SnapPoint { kind, at }, true)) = state.view.hovered_snap else {
        panic!(
            "a filled snap under the cursor, got {:?}",
            state.view.hovered_snap
        );
    };
    assert!(matches!(kind, SnapKind::EdgeEnd(_)), "{kind:?}");
    assert!(at.distance(glam::Vec3::new(3.0, 1.0, 1.0)) < 1e-4);

    let built = f.built(assembly);
    let name = state.view.hovered_snap_pick.clone().unwrap().pick.name;
    let mesh = rich_mesh(&built);
    let fingerprint = mesh
        .edges
        .iter()
        .find(|e| e.name == name)
        .unwrap()
        .fingerprint;
    let top = mesh
        .faces
        .iter()
        .find(|f| {
            let [x, y, z] = f.fingerprint.centroid;
            (x - 2.5).abs() + (y - 0.5).abs() + (z - 1.0).abs() < 1e-9
        })
        .unwrap();
    assert_eq!(state.view.hovered.as_ref(), Some(&top.name));
    let pick = SnapPick {
        pick: SelectedPick {
            thread: None,
            name,
            kind: modeling_module::topo::name::SubshapeKind::Edge,
            fingerprint,
            planar: true,
            adjacency: vec![],
        },
        point: SnapPoint { kind, at },
        on: Some(SelectedPick {
            thread: None,
            name: top.name.clone(),
            kind: modeling_module::topo::name::SubshapeKind::Face,
            fingerprint: top.fingerprint,
            planar: true,
            adjacency: vec![],
        }),
    };
    let frame = pick.snap(&built).unwrap().frame(&built).unwrap();
    let origin = frame.translation.vector;
    assert!((origin - nalgebra::Vector3::new(3.0, 1.0, 1.0)).norm() < 1e-6);
}

#[test]
fn a_flat_face_offers_the_end_of_a_small_hole_at_its_center() {
    use model_mesh::snap::SnapKind;
    use modeling_module::operation::hole::{Hole, HoleKind};
    let mut f = Fixture::new();
    let part = f.cube();
    f.add(
        part,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.3, 0.3)],
            kind: HoleKind::Simple { diameter: 0.04 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let down = (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2);
    let state = snap_hover(&f, part, glam::Vec3::new(0.33, 0.3, 3.0), down);
    let Some((point, _)) = state.view.hovered_snap else {
        panic!("a snap, got {:?}", state.view.hovered_snap);
    };
    assert_eq!(point.kind, SnapKind::CylinderEnd);
}

#[test]
fn a_flat_face_offers_the_end_of_a_hole_beside_the_cursor() {
    use model_mesh::snap::SnapKind;
    use modeling_module::operation::hole::{Hole, HoleKind};
    let mut f = Fixture::new();
    let part = f.cube();
    f.add(
        part,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.3, 0.3)],
            kind: HoleKind::Simple { diameter: 0.3 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let down = (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2);
    let state = snap_hover(&f, part, glam::Vec3::new(0.465, 0.3, 3.0), down);
    let Some((point, false)) = state.view.hovered_snap else {
        panic!("a hollow snap marker, got {:?}", state.view.hovered_snap);
    };
    assert_eq!(point.kind, SnapKind::CylinderEnd);
    assert!(
        point.at.distance(glam::Vec3::new(0.3, 0.3, 1.0)) < 1e-4,
        "{point:?}"
    );
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera(glam::Vec3::new(0.465, 0.3, 3.0), down),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Snaps,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let [pick] = &f.run(part, state, &CLICK).view.picked_snaps[..] else {
        panic!("one snap picked");
    };
    assert!(pick.on.as_ref().is_some_and(|on| !on.planar), "{pick:?}");
    let frame = pick
        .frame(&f.built(part))
        .expect("the cylinder end resolves");
    assert!((frame * nalgebra::Vector3::z() - nalgebra::Vector3::z()).norm() < 1e-9);
}

#[test]
fn a_cylinder_snaps_to_its_end_at_the_nearest_rim_or_its_middle() {
    use model_mesh::snap::SnapKind;
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>();
    let circle = SketchEntity::Circle {
        center: Uuid::from_u128(100),
        radius: 0.5,
    };
    f.extruded(part, 1, &[(0.0, 0.0)], vec![circle]);
    let front = (std::f32::consts::FRAC_PI_2, 0.0);
    for (height, kind, at) in [
        (0.1, SnapKind::CylinderEnd, glam::Vec3::ZERO),
        (0.45, SnapKind::CylinderAxis, glam::Vec3::new(0.0, 0.0, 0.5)),
        (0.9, SnapKind::CylinderEnd, glam::Vec3::Z),
    ] {
        let state = snap_hover(&f, part, glam::Vec3::new(0.2, -5.0, height), front);
        let Some((point, _)) = state.view.hovered_snap else {
            panic!("a snap under the cursor, got {:?}", state.view.hovered_snap);
        };
        assert_eq!(point.kind, kind);
        assert!(point.at.distance(at) < 1e-4, "{point:?}");
        let mesh = rich_mesh(&f.built(part));
        assert!(
            mesh.faces
                .iter()
                .any(|m| !m.planar && state.view.hovered.as_ref() == Some(&m.name)),
            "the curved face is lit, got {:?}",
            state.view.hovered
        );
    }
}

#[test]
fn a_pin_end_face_offers_no_cylinder_end() {
    use model_mesh::snap::SnapKind;
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>();
    let circle = SketchEntity::Circle {
        center: Uuid::from_u128(100),
        radius: 0.5,
    };
    f.extruded(part, 1, &[(0.0, 0.0)], vec![circle]);
    let down = (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2);
    for x in [0.02, 0.48] {
        let state = snap_hover(&f, part, glam::Vec3::new(x, 0.0, 3.0), down);
        let Some((point, _)) = state.view.hovered_snap else {
            panic!("a snap under the cursor, got {:?}", state.view.hovered_snap);
        };
        assert_ne!(point.kind, SnapKind::CylinderEnd, "at {x}");
    }
}

#[test]
fn an_edge_picked_off_the_model_takes_the_face_facing_the_camera() {
    use modeling_module::snap::SnapGeometry;
    let (f, _, assembly) = table();
    let built = f.built(assembly);
    let pick_at = |at| {
        let (pos, angles) = tilted(at);
        let state = ModelingViewportState {
            view: modeling_workspace::viewport::state::ViewState {
                camera: camera(pos, angles),
                ..Default::default()
            }
            .into(),
            inbox: modeling_workspace::viewport::state::Inbox {
                pick_mode: PickMode::Snaps,
                ..Default::default()
            }
            .into(),
            ..ModelingViewportState::default()
        };
        let snaps = f.run(assembly, state, &CLICK).view.picked_snaps.clone();
        let [snap] = snaps.as_slice() else {
            panic!("one snap picked, got {snaps:?}");
        };
        snap.snap(&built).unwrap()
    };
    let over_top = pick_at(glam::Vec3::new(2.5, 0.03, 1.0));
    assert!(matches!(over_top.at, SnapGeometry::EdgeMidpoint(_)));
    let [x, y, z] = over_top.on.as_ref().unwrap().fingerprint.centroid;
    assert!((x - 0.5).abs() + (y - 0.5).abs() + (z - 1.0).abs() < 1e-9);
    assert_eq!(pick_at(glam::Vec3::new(2.5, -0.03, 1.0)), over_top);
}

#[test]
fn a_wall_below_its_top_rim_snaps_to_its_top_end() {
    use model_mesh::snap::SnapKind;
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>();
    let circle = SketchEntity::Circle {
        center: Uuid::from_u128(100),
        radius: 2.0,
    };
    f.extruded(part, 1, &[(0.0, 0.0)], vec![circle]);
    let pitch = -0.5f32;
    let look = glam::Vec3::new(0.0, pitch.cos(), pitch.sin());
    let below_top = glam::Vec3::new(0.0, -2.0, 0.85);
    let state = snap_hover(
        &f,
        part,
        below_top - look * 8.0,
        (std::f32::consts::FRAC_PI_2, pitch),
    );
    let Some((point, _)) = state.view.hovered_snap else {
        panic!("a snap under the cursor, got {:?}", state.view.hovered_snap);
    };
    assert_eq!(point.kind, SnapKind::CylinderEnd);
    assert!(point.at.distance(glam::Vec3::Z) < 1e-4, "{point:?}");
}

#[test]
fn a_corner_snap_named_by_its_twin_shows_again() {
    use modeling_module::snap::SnapGeometry;
    use modeling_workspace::viewport::state::SnapPick;
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>();
    let point = |i: u128| Uuid::from_u128(100 + i);
    let line = SketchEntity::Line {
        start: point(0),
        end: point(1),
    };
    let arc = SketchEntity::Arc {
        center: point(2),
        start: point(0),
        end: point(1),
    };
    f.extruded(
        part,
        1,
        &[(0.0, -4.0), (0.0, 4.0), (-2.0, 0.0)],
        vec![line, arc],
    );
    let assembly = f.assembly_of(part, 0.0);
    let (pos, angles) = tilted(glam::Vec3::new(0.05, 3.95, 1.0));
    let pick = snap_hover(&f, assembly, pos, angles)
        .view
        .hovered_snap_pick
        .clone()
        .expect("a snap at a corner of the D");
    let built = f.built(assembly);
    let snap = pick.snap(&built).unwrap();
    let SnapGeometry::Vertex { vertex, .. } = &snap.at else {
        panic!("a corner snap, got {:?}", snap.at);
    };
    assert_ne!(
        vertex.name.untwined(),
        vertex.name,
        "the tip is named as a twin"
    );
    let shown = SnapPick::of(&snap, &built).expect("the stored corner snap shows");
    assert!(shown.point.at.distance(pick.point.at) < 1e-4);
}
/// A lens of two arcs meeting at (0, 1) and (0, -1), extruded from z 0 to 1.
fn lens(f: &mut Fixture) -> DataId {
    let part = f.document::<ModelingModule>();
    let point = |i: u128| Uuid::from_u128(100 + i);
    let arc = |center, start, end| SketchEntity::Arc {
        center: point(center),
        start: point(start),
        end: point(end),
    };
    f.extruded(
        part,
        1,
        &[(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)],
        vec![arc(2, 0, 1), arc(3, 1, 0)],
    );
    part
}

#[test]
fn a_corner_between_two_arcs_offers_a_snap() {
    use model_mesh::snap::SnapKind;
    let mut f = Fixture::new();
    let part = lens(&mut f);
    let (pos, angles) = tilted(glam::Vec3::new(0.0, 0.93, 1.0));
    let state = snap_hover(&f, part, pos, angles);
    let Some((point, _)) = state.view.hovered_snap else {
        panic!("a snap under the cursor, got {:?}", state.view.hovered_snap);
    };
    assert!(matches!(point.kind, SnapKind::EdgeEnd(_)), "{point:?}");
    assert!(
        point.at.distance(glam::Vec3::new(0.0, 1.0, 1.0)) < 1e-4,
        "{point:?}"
    );
}

#[test]
fn measure_takes_no_point_at_the_end_of_an_arc() {
    let mut f = Fixture::new();
    let part = lens(&mut f);
    let (pos, angles) = tilted(glam::Vec3::new(0.0, 0.93, 1.0));
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera(pos, angles),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Measure,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let moved = iced::mouse::Event::CursorMoved {
        position: iced::Point::new(400.0, 400.0),
    };
    let state = f.run(part, state, &[moved, CLICK[0], CLICK[1]]);
    assert!(
        state.view.picked_snaps.is_empty(),
        "{:?}",
        state.view.picked_snaps
    );
    assert_eq!(state.view.selected.len(), 1, "{:?}", state.view.selected);
}

#[test]
fn the_part_of_the_other_snap_takes_no_snap_pick() {
    let (f, _, assembly) = table();
    let (pos, angles) = tilted(glam::Vec3::new(2.5, 0.5, 1.0));
    let hover = |snaps_skip| {
        let state = ModelingViewportState {
            view: modeling_workspace::viewport::state::ViewState {
                camera: camera(pos, angles),
                ..Default::default()
            }
            .into(),
            inbox: modeling_workspace::viewport::state::Inbox {
                pick_mode: PickMode::Snaps,
                snaps_skip,
                ..Default::default()
            }
            .into(),
            ..ModelingViewportState::default()
        };
        let moved = iced::mouse::Event::CursorMoved {
            position: iced::Point::new(400.0, 400.0),
        };
        f.run(assembly, state, &[moved])
    };
    assert!(hover(None).view.hovered_snap.is_some());
    let skipped = hover(Some(Uuid::from_u128(PLACED)));
    assert!(skipped.view.hovered_snap.is_none() && skipped.view.hovered.is_none());
}

#[test]
fn a_hole_near_its_face_center_wins_over_it() {
    use model_mesh::snap::SnapKind;
    let corners = [(0.0, 0.0), (3.0, 0.0), (3.0, 2.0), (0.0, 2.0)];
    // The first face center lies in its hole, the others on material between or beside holes,
    // the last seen from so far that both holes sit within the snap zone of the face center.
    for (holes, cursor_x, height, kind) in [
        (&[1.47_f32][..], 2.17, 5.0, SnapKind::CircleCenter),
        (&[0.6][..], 1.5, 5.0, SnapKind::FaceCenter),
        (&[0.85, 2.15][..], 1.5, 80.0, SnapKind::FaceCenter),
    ] {
        let mut f = Fixture::new();
        let part = f.document::<ModelingModule>();
        let lines = (0..4u128)
            .map(|i| SketchEntity::Line {
                start: Uuid::from_u128(100 + i),
                end: Uuid::from_u128(100 + (i + 1) % 4),
            })
            .collect();
        f.extruded(part, 1, &corners, lines);
        let hole = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: (0u128..)
                .zip(holes)
                .map(|(i, &x)| {
                    (
                        Uuid::from_u128(300 + i),
                        SketchPoint {
                            pos: Point2D::new(f64::from(x), 1.0),
                            fixed: false,
                        },
                    )
                })
                .collect(),
            entities: (0u128..)
                .zip(holes)
                .map(|(i, _)| {
                    (
                        Uuid::from_u128(310 + i),
                        SketchEntity::Circle {
                            center: Uuid::from_u128(300 + i),
                            radius: 0.5,
                        },
                    )
                })
                .collect(),
            ..Sketch::default()
        };
        f.add(part, 3, ModelingOperation::Sketch(hole));
        f.add(
            part,
            4,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(3),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Subtract),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
        let state = snap_hover(
            &f,
            part,
            glam::Vec3::new(cursor_x, 1.0, height),
            (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2),
        );
        let Some((point, _)) = state.view.hovered_snap else {
            panic!("a snap under the cursor, got {:?}", state.view.hovered_snap);
        };
        assert_eq!(point.kind, kind, "holes at x {holes:?}");
    }
}

/// Turns a half disk of `radius` about (0, 0, `z`) around the Z axis of `part`, the sketch step
/// `step` and the revolve `step + 1`.
fn ball(f: &mut Fixture, part: DataId, step: u128, z: f64, radius: f64, mode: ExtrudeMode) {
    let id = |i: u128| Uuid::from_u128(step * 100 + i);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: [(0.0, z), (0.0, z - radius), (0.0, z + radius)]
            .into_iter()
            .zip(0..)
            .map(|((x, y), i)| {
                let pos = Point2D::new(x, y);
                (id(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Arc {
                    center: id(0),
                    start: id(1),
                    end: id(2),
                },
            ),
            (
                id(11),
                SketchEntity::Line {
                    start: id(1),
                    end: id(2),
                },
            ),
        ],
        ..Sketch::default()
    };
    f.add(part, step, ModelingOperation::Sketch(sketch));
    f.add(
        part,
        step + 1,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(step),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: std::f64::consts::TAU,
            mode,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
    );
}

/// A block 1 high, 4 wide and deep, with a ball of radius 0.8 about its top's center on it or a
/// socket in it.
fn block_with_ball(f: &mut Fixture, mode: ExtrudeMode) -> DataId {
    let part = f.document::<ModelingModule>();
    let lines = (0..4u128)
        .map(|i| SketchEntity::Line {
            start: Uuid::from_u128(100 + i),
            end: Uuid::from_u128(100 + (i + 1) % 4),
        })
        .collect();
    let corners = [(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)];
    f.extruded(part, 1, &corners, lines);
    ball(f, part, 3, 1.0, 0.8, mode);
    part
}

const DOWN: (f32, f32) = (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2);

#[test]
fn a_ball_and_a_socket_offer_only_their_center_also_next_to_their_rim() {
    use model_mesh::snap::SnapKind;
    use modeling_module::snap::SnapGeometry;
    use modeling_workspace::viewport::state::SnapPick;
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        let mut f = Fixture::new();
        let part = block_with_ball(&mut f, mode);
        let assembly = f.assembly_of(part, 2.0);
        let center = glam::Vec3::new(2.0, 0.0, 1.0);
        for x in [0.1, 0.4, 0.78] {
            let state = snap_hover(&f, assembly, glam::Vec3::new(2.0 + x, 0.0, 5.0), DOWN);
            let Some((point, _)) = state.view.hovered_snap else {
                panic!("no snap at {x} of {mode:?}");
            };
            assert_eq!(point.kind, SnapKind::SphereCenter, "at {x} of {mode:?}");
            assert!(point.at.distance(center) < 1e-4, "{point:?}");
            let [candidate] = state.view.snap_candidates[..] else {
                panic!("one candidate, got {:?}", state.view.snap_candidates);
            };
            assert!(candidate.distance(center) < 1e-4, "{candidate:?}");

            let built = f.built(assembly);
            let pick = state.view.hovered_snap_pick.clone().unwrap();
            let snap = pick.snap(&built).unwrap();
            assert!(matches!(snap.at, SnapGeometry::SphereCenter(_)));
            let shown = SnapPick::of(&snap, &built).unwrap();
            assert_eq!(shown.point.kind, SnapKind::SphereCenter);
            assert_eq!(shown.pick.name, pick.pick.name);
            assert!(shown.point.at.distance(center) < 1e-4, "{shown:?}");
        }
    }
}

/// No flat face or cylinder lies beside the edge of two balls grown into each other.
#[test]
fn the_rim_between_two_balls_offers_its_center() {
    use model_mesh::snap::SnapKind;
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>();
    ball(&mut f, part, 1, 0.0, 0.8, ExtrudeMode::Add);
    ball(&mut f, part, 3, 0.3, 0.6, ExtrudeMode::Add);
    let assembly = f.assembly_of(part, 2.0);
    // The spheres meet at this height, 0.51 from the axis.
    let rim = (0.8_f32.powi(2) - 0.6_f32.powi(2) + 0.3_f32.powi(2)) / 0.6;
    for (x, kind, z) in [
        (0.2, SnapKind::SphereCenter, 0.3),
        (0.51, SnapKind::CircleCenter, rim),
        (0.7, SnapKind::SphereCenter, 0.0),
    ] {
        let state = snap_hover(&f, assembly, glam::Vec3::new(2.0 + x, 0.0, 5.0), DOWN);
        let Some((point, _)) = state.view.hovered_snap else {
            panic!("no snap at {x}");
        };
        assert_eq!(point.kind, kind, "at {x}");
        let center = glam::Vec3::new(2.0, 0.0, z);
        assert!(point.at.distance(center) < 1e-4, "at {x}: {point:?}");
    }
}

/// Before balls offered their center, a click next to the rim of a socket took the rim's.
#[test]
fn a_joint_saved_on_the_rim_of_a_socket_still_shows_it() {
    use assembly_module::joint::Snap;
    use model_mesh::snap::SnapKind;
    use modeling_module::snap::SnapGeometry;
    use modeling_workspace::viewport::state::SnapPick;
    let mut f = Fixture::new();
    let part = block_with_ball(&mut f, ExtrudeMode::Subtract);
    let assembly = f.assembly_of(part, 2.0);
    let built = f.built(assembly);
    let instance = &built.occurrences[0];
    let mut edges = instance.source.shape.edges();
    let rim = edges
        .find(|e| {
            // The seam of the sphere is an arc of the same size that stands upright.
            let flat = |axis: occara::geom::Axis| axis.direction().get_components().2.abs() > 0.9;
            e.circle_axis().is_some_and(flat)
        })
        .expect("the socket has a round rim");
    let rim = occara::shape::Shape::from_edge(&rim);
    let source = &instance.source;
    let rim = source.names.reference(&rim, &source.shape).unwrap();
    let name = rim.name.clone();
    let snap = Snap::new(instance.id, SnapGeometry::CircleCenter(rim), None);
    let shown = SnapPick::of(&snap, &built).expect("the rim is still there");
    assert_eq!(shown.point.kind, SnapKind::CircleCenter);
    let center = glam::Vec3::new(2.0, 0.0, 1.0);
    assert!(shown.point.at.distance(center) < 1e-4, "{shown:?}");
    let again = shown.snap(&built).expect("the shown pick gives a snap");
    assert!(matches!(again.at, SnapGeometry::CircleCenter(rim) if rim.name == name));
}

/// A cube placed in an assembly, twice more by an assembly around that one, as the instances down
/// to the first of them.
fn stacked() -> (Fixture, DataId, [Uuid; 2]) {
    let mut f = Fixture::new();
    let cube = f.cube();
    let inner = f.assembly_of(cube, 2.0);
    let outer = f.assembly_of(inner, 3.0);
    (f, outer, [Uuid::from_u128(PLACED); 2])
}

/// Looks down on the placed cube of [`stacked`], near its edge at `x` 6.
fn above_stacked(f: &Fixture, outer: DataId, pick_mode: PickMode) -> ModelingViewportState {
    ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera(
                glam::Vec3::new(5.98, 0.5, 5.0),
                (-std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2),
            ),
            model: Some(SharedModel(f.built(outer), true)),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode,
            pick_list_offered: true,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    }
}

/// Opens the pick list at the center of the view and picks its entry `index`.
fn choose_listed(
    f: &Fixture,
    data: DataId,
    mut state: ModelingViewportState,
    index: usize,
) -> ModelingViewportState {
    use modeling_workspace::viewport::pick_list;
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0));
    let mesh = rich_mesh(&f.built(data));
    let at = iced::Point::new(400.0, 400.0);
    assert!(pick_list::open(&mut state, &[], &mesh, at, bounds));
    pick_list::hover(&mut state, Some(index));
    pick_list::choose(&mut state, index);
    state
}

#[test]
fn the_pick_list_names_a_part_and_each_assembly_around_it_after_its_face() {
    use modeling_module::topo::name::SubshapeKind;
    use modeling_workspace::viewport::pick_list::{candidates, PickCandidate};
    let (f, outer, path) = stacked();
    let mesh = rich_mesh(&f.built(outer));
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0));
    let at = iced::Point::new(400.0, 400.0);
    for mode in [PickMode::Normal, PickMode::Measure] {
        let state = above_stacked(&f, outer, mode);
        let listed = candidates(&state, &[], &mesh, at, bounds);
        let kinds: Vec<Option<SubshapeKind>> = listed
            .iter()
            .map(|c| match c {
                PickCandidate::Pick(hit) => Some(hit.kind),
                _ => None,
            })
            .collect();
        assert_eq!(
            kinds,
            [
                Some(SubshapeKind::Edge),
                Some(SubshapeKind::Face),
                None,
                None
            ],
            "{mode:?}"
        );
        assert_eq!(listed[2], PickCandidate::Placed(path.to_vec()));
        assert_eq!(listed[3], PickCandidate::Placed(path[..1].to_vec()));
    }
    let faces = candidates(
        &above_stacked(&f, outer, PickMode::Faces),
        &[],
        &mesh,
        at,
        bounds,
    );
    assert!(faces.is_empty(), "a feature takes no placed face");
}

#[test]
fn a_listed_part_inside_a_placed_assembly_is_selected_and_the_next_click_takes_its_face() {
    let (f, outer, path) = stacked();
    let normal = || above_stacked(&f, outer, PickMode::Normal);
    let inner = choose_listed(&f, outer, normal(), 2);
    assert_eq!(inner.view.selected_inside, [path.to_vec()]);
    assert!(inner.view.selected_parts.is_empty() && inner.view.selected.is_empty());

    let face = f.run(outer, inner, &CLICK);
    assert_eq!(face.view.selected.len(), 1);
    assert!(face.view.selected_inside.is_empty());

    let whole = choose_listed(&f, outer, normal(), 3);
    assert_eq!(whole.view.selected_parts, path[..1]);
    assert!(whole.view.selected_inside.is_empty());

    let listed = choose_listed(&f, outer, normal(), 1);
    assert_eq!(
        listed.view.selected.len(),
        1,
        "the list names the part too, so its face is picked at once"
    );
}

#[test]
fn a_listed_face_replaces_those_of_another_part_and_joins_those_of_its_own() {
    let (f, outer, _) = stacked();
    let normal = || above_stacked(&f, outer, PickMode::Normal);
    let face = (choose_listed(&f, outer, normal(), 1).view.selected.iter())
        .next()
        .cloned()
        .expect("the face is picked");
    // Another face of the part `step` is selected when the list picks `face`.
    let picked_beside = |step: Uuid| {
        let mut other = face.clone();
        other.name.parents[0].step = Uuid::from_u128(77);
        other.name.step = step;
        let mut state = normal();
        state.view.selected.insert(other);
        choose_listed(&f, outer, state, 1).view.selected.len()
    };
    assert_eq!(
        picked_beside(Uuid::from_u128(PLACED + 1)),
        1,
        "another part"
    );
    assert_eq!(picked_beside(face.name.step), 2, "the same part");
}

#[test]
fn measure_takes_a_part_inside_a_placed_assembly_from_the_list() {
    let (f, outer, path) = stacked();
    let measuring = above_stacked(&f, outer, PickMode::Measure);
    let inner = choose_listed(&f, outer, measuring, 2);
    assert_eq!(inner.view.selected_inside, [path.to_vec()]);
    let both = choose_listed(&f, outer, inner, 3);
    assert_eq!(both.view.selected_inside, [path.to_vec()]);
    assert_eq!(both.view.selected_parts, path[..1]);
    let one = choose_listed(&f, outer, both, 2);
    assert_eq!(
        (
            one.view.selected_inside.len(),
            one.view.selected_parts.len()
        ),
        (0, 1),
        "a picked part is dropped beside another pick"
    );
}
