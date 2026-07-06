use modeling_module::operation::extrude::{
    Extrude, ExtrudeDirection, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{CapSide, NameTag};
use modeling_workspace::viewport::scene_nodes::rich_mesh;
use module::DataSection;
use uuid::Uuid;

const SKETCH_STEP: u128 = 100;

/// The demo box: unit square sketch extruded by 0.3.
fn demo_box() -> BuiltModel {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: Plane::XY,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(1 + i as u128),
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
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
    };
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(SKETCH_STEP),
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
    }));
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_STEP),
            depth: 0.3,
            direction: ExtrudeDirection::Normal,
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
        }),
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

#[test]
fn rich_mesh_names_faces() {
    let built = demo_box();
    let mesh = rich_mesh(&built);

    assert_eq!(mesh.faces.len(), 6);
    assert_eq!(mesh.edges.len(), 12);
    assert_eq!(mesh.unnamed, 0, "everything pickable must be named");
    for name in mesh
        .faces
        .iter()
        .map(|f| &f.name)
        .chain(mesh.edges.iter().map(|e| &e.name))
    {
        assert!(
            !matches!(name.tag, NameTag::UnnamedDiagnostic { .. }),
            "diagnostic name reached the pickable list: {name:?}"
        );
    }

    for side in [CapSide::Start, CapSide::End] {
        assert_eq!(
            mesh.faces
                .iter()
                .filter(
                    |f| matches!(&f.name.tag, NameTag::ExtrudeCap { side: s, .. } if *s == side)
                )
                .count(),
            1,
            "exactly one {side:?} cap"
        );
    }
    let spines = mesh
        .edges
        .iter()
        .filter(|e| matches!(e.name.tag, NameTag::ExtrudeSpineEdge { .. }))
        .count();
    let cap_edges = mesh
        .edges
        .iter()
        .filter(|e| matches!(e.name.tag, NameTag::ExtrudeCapEdge { .. }))
        .count();
    assert_eq!((spines, cap_edges), (4, 8));
}

use glam::Vec3;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::picking::{pick, ray_triangle, screen_ray, Ray};
use std::f32::consts::FRAC_PI_2;

/// Camera at (0.5, 0.5, 5) looking down -Z at the demo box.
fn test_camera() -> Camera {
    Camera {
        pos: Vec3::new(0.5, 0.5, 5.0),
        yaw: -FRAC_PI_2,
        pitch: 0.0,
        aspect: 1.0,
        ..Camera::default()
    }
}

fn test_bounds() -> iced::Rectangle {
    iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 800.0,
        height: 800.0,
    }
}

#[test]
fn screen_ray_through_center_points_along_front() {
    let camera = test_camera();
    let ray = screen_ray(&camera, iced::Point::new(400.0, 400.0), test_bounds());
    let front = camera.front();
    assert!((ray.dir - front).length() < 1e-4, "dir: {:?}", ray.dir);
}

#[test]
fn ray_triangle_hits_and_misses() {
    let ray = Ray {
        origin: Vec3::new(0.25, 0.25, 1.0),
        dir: Vec3::new(0.0, 0.0, -1.0),
    };
    let (a, b, c) = (Vec3::ZERO, Vec3::X, Vec3::Y);
    let t = ray_triangle(&ray, a, b, c).expect("hit");
    assert!((t - 1.0).abs() < 1e-6);

    let miss = Ray {
        origin: Vec3::new(2.0, 2.0, 1.0),
        dir: Vec3::new(0.0, 0.0, -1.0),
    };
    assert!(ray_triangle(&miss, a, b, c).is_none());

    let parallel = Ray {
        origin: Vec3::new(0.25, 0.25, 1.0),
        dir: Vec3::new(1.0, 0.0, 0.0),
    };
    assert!(ray_triangle(&parallel, a, b, c).is_none());
}

#[test]
fn pick_center_hits_end_cap() {
    let mesh = rich_mesh(&demo_box());
    let hit = pick(
        &mesh,
        &test_camera(),
        iced::Point::new(400.0, 400.0),
        test_bounds(),
    )
    .expect("the box is under the cursor");
    assert_eq!(hit.kind, SubshapeKind::Face);
    assert!(
        matches!(
            hit.name.tag,
            NameTag::ExtrudeCap {
                side: CapSide::End,
                ..
            }
        ),
        "expected the near cap, got {:?}",
        hit.name
    );
}

#[test]
fn pick_on_silhouette_edge_hits_spine() {
    // Side view along -X: the vertical edge at (1, 1, z) lies on the
    // silhouette of the x = 1 face (looking front-on, every spine edge is
    // occluded behind the near cap).
    let camera = Camera {
        pos: Vec3::new(5.0, 0.5, 0.15),
        yaw: std::f32::consts::PI,
        pitch: 0.0,
        aspect: 1.0,
        ..Camera::default()
    };
    let bounds = test_bounds();
    let mesh = rich_mesh(&demo_box());
    // Project the box's vertical edge (x=1, y=1, z in 0..0.3) midpoint into
    // pixels and pick there.
    let mid = Vec3::new(1.0, 1.0, 0.15);
    let ndc = camera.view_projection_matrix().project_point3(mid);
    let px = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    );
    let hit = pick(&mesh, &camera, px, bounds).expect("edge under cursor");
    assert_eq!(hit.kind, SubshapeKind::Edge);
    assert!(
        matches!(hit.name.tag, NameTag::ExtrudeSpineEdge { .. }),
        "expected a spine edge, got {:?}",
        hit.name
    );
}

#[test]
fn pick_in_empty_space_returns_none() {
    let mesh = rich_mesh(&demo_box());
    assert!(pick(
        &mesh,
        &test_camera(),
        iced::Point::new(5.0, 5.0),
        test_bounds()
    )
    .is_none());
}
