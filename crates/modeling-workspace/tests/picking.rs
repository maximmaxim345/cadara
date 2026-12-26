mod common;
use common::shown;
use model_mesh::snap::SnapKind;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    OwnedShape, Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::session_data::SessionChange;
use modeling_module::topo::name::{CapSide, NameTag};
use modeling_workspace::viewport::gesture::DOUBLE_TAP;
use modeling_workspace::viewport::scene_nodes::rich_mesh;
use module::DataSection;
use uuid::Uuid;

const SKETCH_STEP: u128 = 100;

/// The demo box: unit square sketch extruded by 0.3.
fn demo_box_data() -> PersistentData {
    box_data(1.0, 1.0, 0.3)
}

/// A `width` by `length` rectangle on XY from the origin, extruded by `depth`.
fn box_data(width: f64, length: f64, depth: f64) -> PersistentData {
    let corners = [(0.0, 0.0), (width, 0.0), (width, length), (0.0, length)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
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
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(SKETCH_STEP),
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_STEP),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    pd
}

/// A cylinder of radius 0.5 and height 1 on the XY plane.
fn cylinder() -> BuiltModel {
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            Uuid::from_u128(1),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius: 0.5,
            },
        )],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        real_size: false,
        from_circles: vec![],
        automatic: vec![],
        settles: false,
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (SKETCH_STEP, ModelingOperation::Sketch(sketch)),
        (
            200,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(SKETCH_STEP),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

/// The demo box with a hole of radius 0.2 through its middle.
fn drilled_box() -> BuiltModel {
    let mut pd = demo_box_data();
    let hole = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            Uuid::from_u128(301),
            SketchPoint {
                pos: Point2D::new(0.5, 0.5),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(311),
            SketchEntity::Circle {
                center: Uuid::from_u128(301),
                radius: 0.2,
            },
        )],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        real_size: false,
        from_circles: vec![],
        automatic: vec![],
        settles: false,
    };
    for (id, operation) in [
        (300, ModelingOperation::Sketch(hole)),
        (
            400,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(300),
                extent: ExtrudeExtent::ThroughAll,
                picked_mode: Some(ExtrudeMode::Subtract),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

fn demo_box() -> BuiltModel {
    let built = demo_box_data().build();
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

#[test]
fn rich_mesh_picks_carry_the_names_of_the_faces_around_them() {
    let mesh = rich_mesh(&demo_box());
    let top = mesh
        .faces
        .iter()
        .find(|f| {
            matches!(
                f.name.tag,
                NameTag::ExtrudeCap {
                    side: CapSide::End,
                    ..
                }
            )
        })
        .expect("the box has a top");
    assert_eq!(top.adjacency.len(), 4, "the four sides touch the top");
    assert!(top
        .adjacency
        .iter()
        .all(|n| matches!(n.tag, NameTag::ExtrudeSide { .. })));
}

use glam::Vec3;
use modeling_module::section_view::{SectionPlane, SectionView};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::camera::{Camera, Projection, SAVED_FOV};
use modeling_workspace::viewport::picking::{
    pick, ray_triangle, screen_ray, Ray, EDGE_PICK_RADIUS,
};
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::section::cut_outline;
use scene::clip::{section_clip, Clip};
use std::f32::consts::FRAC_PI_2;

/// Camera at (0.5, 0.5, 5) looking down -Z at the demo box.
fn test_camera() -> Camera {
    Camera {
        pos: Vec3::new(0.5, 0.5, 5.0),
        yaw: -FRAC_PI_2,
        pitch: -FRAC_PI_2,
        aspect: 1.0,
        ..sixty_degree_camera()
    }
}

/// The default camera with the lens the pixel distances of these scenes were laid out for.
fn sixty_degree_camera() -> Camera {
    Camera {
        projection: Projection::Perspective { fov: SAVED_FOV },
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

/// Rectangles in space with the origin of a ray in front of each, and where in the rectangle
/// to aim, from 0 to 1 along both sides.
fn rectangles() -> impl Iterator<Item = ([Vec3; 4], Vec3, [f32; 2])> {
    // Evenly spread numbers from 0 to 1, the same in every run.
    let spread = |i: u16, seed: f32| (f32::from(i) * seed).fract();
    (1..=20_000).map(move |i| {
        let turn = glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            spread(i, 0.618_034) * 6.0,
            spread(i, 0.414_214) * 6.0,
            spread(i, 0.732_051) * 6.0,
        );
        let width = turn * Vec3::X * 50.0f32.mul_add(spread(i, 0.236_068), 10.0);
        let height = turn * Vec3::Y * 50.0f32.mul_add(spread(i, 0.645_751), 10.0);
        let corner = Vec3::new(spread(i, 0.316_625), spread(i, 0.605_551), 0.3) * 100.0;
        let eye = corner
            + width * spread(i, 0.123_106)
            + height * spread(i, 0.358_899)
            + turn * Vec3::Z * 200.0f32.mul_add(spread(i, 0.795_832), 50.0);
        let aim = [spread(i, 0.385_165), spread(i, 0.567_764)].map(|at| 0.98f32.mul_add(at, 0.01));
        let corners = [
            corner,
            corner + width,
            corner + width + height,
            corner + height,
        ];
        (corners, eye, aim)
    })
}

fn ray_to(eye: Vec3, point: Vec3) -> Ray {
    Ray {
        origin: eye,
        dir: (point - eye).normalize(),
    }
}

#[test]
fn a_ray_on_the_seam_of_two_triangles_hits_one_of_them() {
    let mut missed = 0;
    for ([a, b, c, d], eye, [along, _]) in rectangles() {
        let point = a.lerp(c, along);
        let ray = ray_to(eye, point);
        match ray_triangle(&ray, a, b, c).or_else(|| ray_triangle(&ray, a, c, d)) {
            Some(t) => assert!((t - point.distance(eye)).abs() < 1e-2, "{t}"),
            None => missed += 1,
        }
    }
    assert_eq!(missed, 0, "rays through the diagonal of a rectangle");
}

#[test]
fn a_ray_on_the_corner_of_four_triangles_hits_one_of_them() {
    let missed = rectangles()
        .filter(|(corners, eye, [x, y])| {
            let [a, b, _, d] = *corners;
            let middle = a + (b - a) * *x + (d - a) * *y;
            let ray = ray_to(*eye, middle);
            (0..4).all(|i| ray_triangle(&ray, middle, corners[i], corners[(i + 1) % 4]).is_none())
        })
        .count();
    assert_eq!(missed, 0, "rays through the corner inside a rectangle");
}

#[test]
fn a_ray_just_outside_a_rectangle_misses_it() {
    for ([a, b, c, d], eye, [along, _]) in rectangles() {
        let outward = (a - d).normalize() * 0.005;
        let ray = ray_to(eye, a.lerp(b, along) + outward);
        assert_eq!(ray_triangle(&ray, a, b, c), None);
        assert_eq!(ray_triangle(&ray, a, c, d), None);
    }
}

#[test]
fn a_triangle_seen_edge_on_is_hit_nowhere_beside_it() {
    let (low, high) = (Vec3::new(-15.0, -3.0, -7.0), Vec3::new(15.0, 3.0, 7.0));
    let mut hits = 0;
    for step in 0..20_000_u16 {
        let along = f32::from(step) / 20_000.0;
        let origin = Vec3::new(300.0, 1400.0, 90.0);
        let ray = Ray {
            origin,
            dir: (low.lerp(high, along) - origin).normalize(),
        };
        // The ray runs a thousandth of a millimeter off the triangle's plane.
        let b = low.lerp(origin, 0.02) + Vec3::X * 0.001;
        if let Some(t) = ray_triangle(&ray, low, high, b) {
            let at = ray.origin + ray.dir * t;
            let (min, max) = (low.min(b), high.max(b));
            assert!(
                at.cmpge(min - 0.3).all() && at.cmple(max + 0.3).all(),
                "{at} lies beside the triangle"
            );
            hits += 1;
        }
    }
    assert!(hits > 9_000, "only {hits} rays hit");
}

#[test]
fn pick_center_hits_end_cap() {
    let mesh = rich_mesh(&demo_box());
    let hit = pick(
        &mesh,
        &test_camera(),
        iced::Point::new(400.0, 400.0),
        test_bounds(),
        Clip::default(),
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
    let hit = pick(&mesh, &camera, px, bounds, Clip::default()).expect("edge under cursor");
    assert_eq!(hit.kind, SubshapeKind::Edge);
    assert!(
        matches!(hit.name.tag, NameTag::ExtrudeSpineEdge { .. }),
        "expected a spine edge, got {:?}",
        hit.name
    );
}

#[test]
fn pick_beside_a_top_edge_skips_the_hidden_edge_below_it() {
    // From above, the bottom edge under the top one projects nearer to a
    // cursor just inside the top face.
    let camera = test_camera();
    let bounds = test_bounds();
    let mesh = rich_mesh(&demo_box());
    let near_edge = Vec3::new(0.98, 0.5, 0.3);
    let ndc = camera.view_projection_matrix().project_point3(near_edge);
    let px = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    );
    let hit = pick(&mesh, &camera, px, bounds, Clip::default()).expect("edge under cursor");
    assert_eq!(hit.kind, SubshapeKind::Edge);
    assert!((hit.fingerprint.centroid[2] - 0.3).abs() < 1e-9, "{hit:?}");
}

#[test]
fn a_face_reaching_behind_the_camera_still_hides_the_edge_behind_it() {
    // Close to one end of a long bar, its side face reaches behind the camera
    // and hides the far vertical edge at (0, 1).
    let built = box_data(100.0, 1.0, 1.0).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mesh = rich_mesh(&built);
    let pos = Vec3::new(99.0, -1.35, 0.25);
    let corner = Vec3::new(0.0, 1.0, 1.0);
    let look = (corner - pos).normalize();
    let camera = Camera {
        pos,
        yaw: look.y.atan2(look.x),
        pitch: look.z.asin(),
        aspect: 1.0,
        ..sixty_degree_camera()
    };
    let bounds = test_bounds();
    let ndc = camera.view_projection_matrix().project_point3(corner);
    let px = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    );
    let hit = pick(&mesh, &camera, px, bounds, Clip::default()).expect("edge near cursor");
    assert_eq!(hit.kind, SubshapeKind::Edge);
    let [x, y, _] = hit.fingerprint.centroid;
    assert!(x.abs() < 1e-6 && y.abs() < 1e-6, "{hit:?}");
}

#[test]
fn edges_drawn_over_each_other_pick_the_one_in_front() {
    // Straight from above, the bottom rim of the hole lies under the top one.
    let camera = Camera {
        projection: modeling_workspace::viewport::camera::Projection::Orthographic { height: 2.0 },
        ..test_camera()
    };
    let bounds = test_bounds();
    let mesh = rich_mesh(&drilled_box());
    let ndc = camera
        .view_projection_matrix()
        .project_point3(Vec3::new(0.7, 0.5, 0.3));
    let px = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width + 3.0,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    );
    let hit = pick(&mesh, &camera, px, bounds, Clip::default()).expect("rim beside cursor");
    assert_eq!(hit.kind, SubshapeKind::Edge);
    assert!((hit.fingerprint.centroid[2] - 0.3).abs() < 1e-6, "{hit:?}");
}

#[test]
fn a_narrow_face_picks_in_its_middle_and_its_edges_beside_it() {
    // Looking along +Y from just above the box, its top shows as a strip
    // about 10 px high between the front and back top edges.
    let camera = Camera {
        pos: Vec3::new(0.5, -3.0, 0.48),
        yaw: FRAC_PI_2,
        pitch: -0.06,
        aspect: 1.0,
        ..Camera::default()
    };
    let bounds = test_bounds();
    let to_px = |p: Vec3| {
        let ndc = camera.view_projection_matrix().project_point3(p);
        iced::Point::new(
            (ndc.x + 1.0) / 2.0 * bounds.width,
            (1.0 - ndc.y) / 2.0 * bounds.height,
        )
    };
    let (front, back) = (
        to_px(Vec3::new(0.5, 0.0, 0.3)),
        to_px(Vec3::new(0.5, 1.0, 0.3)),
    );
    let height = front.y - back.y;
    assert!((4.0..20.0).contains(&height), "strip of {height} px");
    let mesh = rich_mesh(&demo_box());
    let at = |share: f32| {
        let cursor = iced::Point::new(front.x, front.y - height * share);
        pick(&mesh, &camera, cursor, bounds, Clip::default()).expect("the box is under the cursor")
    };
    assert!(
        matches!(
            at(0.5).name.tag,
            NameTag::ExtrudeCap {
                side: CapSide::End,
                ..
            }
        ),
        "the middle of the strip picks the top face"
    );
    assert_eq!(
        at(0.1).kind,
        SubshapeKind::Edge,
        "beside an edge it still wins"
    );
}

/// Orthographic camera looking down -Z at the origin, `px` pixels per unit.
fn top_camera(px: f32) -> Camera {
    Camera {
        pos: Vec3::new(0.0, 0.0, 5.0),
        yaw: -FRAC_PI_2,
        pitch: -FRAC_PI_2,
        aspect: 1.0,
        projection: modeling_workspace::viewport::camera::Projection::Orthographic {
            height: test_bounds().height / px,
        },
        ..Camera::default()
    }
}

/// How far inside the rim of the cylinder's top, a disk `px` pixels across
/// from above, the rim edge still wins, or `None` when it wins up to the center.
fn rim_zone(px: f32) -> Option<f32> {
    let mesh = rich_mesh(&cylinder());
    let camera = top_camera(px);
    let rim = 400.0 + px / 2.0;
    (0u16..)
        .map(|step| f32::from(step) * 0.25)
        .take_while(|inside| *inside < px / 2.0)
        .find(|inside| {
            let cursor = iced::Point::new(rim - inside, 400.0);
            pick(&mesh, &camera, cursor, test_bounds(), Clip::default())
                .is_some_and(|hit| hit.kind == SubshapeKind::Face)
        })
}

#[test]
fn the_edge_zone_of_a_round_face_is_a_quarter_of_its_width_up_to_the_pick_radius() {
    for px in [20.0, 30.0, 46.0, 50.0, 200.0] {
        let zone = rim_zone(px);
        let expected = (px / 4.0).min(EDGE_PICK_RADIUS);
        assert!(
            zone.is_some_and(|zone| (zone - expected).abs() < 0.75),
            "a disk {px} px across: the edge wins {zone:?} px inside its rim, expected {expected}"
        );
    }
}

#[test]
fn a_hidden_part_of_the_far_boundary_leaves_the_face_its_middle() {
    // The cylinder seen from 10 degrees above its side, 18 px per unit: the
    // side band runs from y 392.7 to 410.4, and the line down from the top rim
    // meets the hidden back of the bottom rim at y 407.3 first.
    let pitch = -10f32.to_radians();
    let camera = Camera {
        pos: Vec3::new(0.0, -5.0 * pitch.cos(), 0.5 - 5.0 * pitch.sin()),
        yaw: FRAC_PI_2,
        pitch,
        aspect: 1.0,
        projection: modeling_workspace::viewport::camera::Projection::Orthographic {
            height: test_bounds().height / 18.0,
        },
        ..Camera::default()
    };
    let hit = pick(
        &rich_mesh(&cylinder()),
        &camera,
        iced::Point::new(400.0, 399.0),
        test_bounds(),
        Clip::default(),
    )
    .expect("the cylinder is under the cursor");
    assert_eq!(hit.kind, SubshapeKind::Face, "{:?}", hit.name);
}

#[test]
fn an_edge_keeps_its_full_zone_on_the_side_of_a_wide_face() {
    // A boss 20 px across stands on the box's top, which reaches 90 px past it.
    let mut pd = demo_box_data();
    let boss = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            Uuid::from_u128(301),
            SketchPoint {
                pos: Point2D::new(0.5, 0.5),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(311),
            SketchEntity::Circle {
                center: Uuid::from_u128(301),
                radius: 0.05,
            },
        )],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        real_size: false,
        from_circles: vec![],
        automatic: vec![],
        settles: false,
    };
    for (id, operation) in [
        (300, ModelingOperation::Sketch(boss)),
        (
            400,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(300),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let camera = Camera {
        pos: Vec3::new(0.5, 0.5, 5.0),
        ..top_camera(200.0)
    };
    let hit = pick(
        &rich_mesh(&built),
        &camera,
        iced::Point::new(420.0, 400.0),
        test_bounds(),
        Clip::default(),
    )
    .expect("the part is under the cursor");
    assert_eq!(
        hit.kind,
        SubshapeKind::Edge,
        "10 px outside the boss its rim still wins"
    );
}

#[test]
fn a_face_picks_between_two_edges_of_an_acute_corner() {
    // From above at 100 px per unit, a triangle's 55 degree corner at the
    // origin: the cursor is 5.5 px from its bottom side and 11.5 px from the
    // slanted one, which the line straight up from the bottom meets 20 px on.
    let corners = [(0.0, 0.0), (2.0, 0.0), (1.147, 1.638)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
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
        entities: (0..3u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 3),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (SKETCH_STEP, ModelingOperation::Sketch(sketch)),
        (
            200,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(SKETCH_STEP),
                extent: ExtrudeExtent::Blind { depth: 0.3 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: "step".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let hit = pick(
        &rich_mesh(&built),
        &top_camera(100.0),
        iced::Point::new(382.1, 405.5),
        test_bounds(),
        Clip::default(),
    )
    .expect("the triangle is under the cursor");
    assert_eq!(hit.kind, SubshapeKind::Face, "{:?}", hit.name);
}

#[test]
fn a_strip_with_one_edge_outside_the_pick_radius_picks_in_its_middle() {
    // From the front the box's side is a strip 22 px high, so 2 px below its
    // middle only its bottom edge lies within the pick radius.
    let camera = Camera {
        pos: Vec3::new(0.5, -5.0, 0.15),
        yaw: FRAC_PI_2,
        pitch: 0.0,
        aspect: 1.0,
        projection: modeling_workspace::viewport::camera::Projection::Orthographic {
            height: test_bounds().height / (22.0 / 0.3),
        },
        ..Camera::default()
    };
    let hit = pick(
        &rich_mesh(&demo_box()),
        &camera,
        iced::Point::new(400.0, 402.0),
        test_bounds(),
        Clip::default(),
    )
    .expect("the box is under the cursor");
    assert_eq!(hit.kind, SubshapeKind::Face, "{:?}", hit.name);
}

#[test]
fn pick_in_empty_space_returns_none() {
    let mesh = rich_mesh(&demo_box());
    assert!(pick(
        &mesh,
        &test_camera(),
        iced::Point::new(5.0, 5.0),
        test_bounds(),
        Clip::default(),
    )
    .is_none());
}

#[test]
fn click_toggles_selection() {
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    // A real project holding the demo data, as the update node reads it.
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mesh = std::sync::Arc::new(rich_mesh(&demo_box()));
    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let center = iced::Point::new(400.0, 400.0);
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            cursor_position: center,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };

    let click = |state: &ModelingViewportState, kind: iced::Event| {
        node.run(
            &ViewportEvent::new(
                kind,
                bounds,
                iced::advanced::mouse::Cursor::Available(center),
            ),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
        iced::mouse::Button::Left,
    ));

    state = click(&state, press.clone());
    state = click(&state, release.clone());
    assert_eq!(state.view.selected.len(), 1);
    let selected = state.view.selected.first().unwrap();
    assert!(matches!(
        selected.name.tag,
        NameTag::ExtrudeCap {
            side: CapSide::End,
            ..
        }
    ));

    std::thread::sleep(DOUBLE_TAP);
    state = click(&state, press);
    state = click(&state, release);
    assert!(state.view.selected.is_empty(), "second click deselects");
}

/// Clicks the view center of `built` seen from above while an edge field picks, twice.
fn face_clicks_in_an_edge_field(
    built: &BuiltModel,
) -> [modeling_workspace::viewport::state::ModelingViewportState; 2] {
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    use viewport::{ProjectState, ViewportEvent};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mesh = common::drawn(built.clone());
    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let center = iced::Point::new(400.0, 400.0);
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            cursor_position: center,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Edges,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let click = |state: &ModelingViewportState, button: iced::mouse::Event| {
        node.run(
            &ViewportEvent::new(
                iced::Event::Mouse(button),
                bounds,
                iced::advanced::mouse::Cursor::Available(center),
            ),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    let press = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    let release = iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left);

    state = click(&state, press);
    state = click(&state, release);
    let first = state.clone();
    std::thread::sleep(DOUBLE_TAP);
    state = click(&state, press);
    state = click(&state, release);
    [first, state]
}

#[test]
fn face_click_in_an_edge_field_toggles_its_edges() {
    use modeling_module::topo::name::SubshapeKind;
    use modeling_workspace::viewport::outbox::ViewRequest;
    use modeling_workspace::viewport::state::ModelingViewportState;

    let [first, second] = face_clicks_in_an_edge_field(&demo_box());
    assert_eq!(first.view.selected.len(), 4, "the top cap's four edges");
    assert!(first
        .view
        .selected
        .iter()
        .all(|p| p.kind == SubshapeKind::Edge));
    assert!(second.view.selected.is_empty(), "a second click drops them");
    let clicked = |state: &ModelingViewportState| {
        state.clone().outbox.take(|request| match request {
            ViewRequest::FaceEdgesPicked(face, edges) => Some((face.kind, edges.len())),
            _ => None,
        })
    };
    assert_eq!(clicked(&first), [(SubshapeKind::Face, 4)]);
    assert_eq!(
        clicked(&second),
        clicked(&first),
        "a click that drops them tells nothing"
    );
}

#[test]
fn face_click_in_an_edge_field_leaves_out_its_smooth_edges() {
    use modeling_module::operation::fillet::{Fillet, FilletTarget};
    use modeling_module::topo::name::{RefSelector, TopoRef};
    use modeling_module::topo::registry::NameRegistry;
    use occara::shape::Shape;

    let mut pd = demo_box_data();
    let built = pd.build();
    let back_top = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (c[0] - 0.5).abs() < 1e-6 && (c[1] - 1.0).abs() < 1e-6 && (c[2] - 0.3).abs() < 1e-6
        })
        .expect("the box has a top edge at its back");
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(500),
        before: None,
        name: "fillet".into(),
        operation: ModelingOperation::Fillet(Fillet::new(
            0.1,
            FilletTarget::Edges(vec![TopoRef {
                name: built.names.name_of(&back_top).expect("named").clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&back_top),
                adjacency: vec![],
            }]),
        )),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    let [first, _] = face_clicks_in_an_edge_field(&built);
    assert_eq!(first.view.selected.len(), 3, "the top cap's sharp edges");
}

#[test]
fn an_edge_field_clicks_on_the_model_before_the_draft() {
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    use viewport::{ProjectState, ViewportEvent};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    // The shown model lacks the edge, as a preview that rounded it away does.
    let shown_mesh = std::sync::Arc::new(rich_mesh(&PersistentData::default().build()));
    let before_draft = Some(std::sync::Arc::new(rich_mesh(&demo_box())));
    let camera = test_camera();
    let bounds = test_bounds();
    let ndc = camera
        .view_projection_matrix()
        .project_point3(Vec3::new(1.0, 0.5, 0.3));
    let at = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    );
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            cursor_position: at,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Edges,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    for button in [
        iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
        iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
    ] {
        state = UpdateStateNode { data_uuid }.run(
            &ViewportEvent::new(
                iced::Event::Mouse(button),
                bounds,
                iced::advanced::mouse::Cursor::Available(at),
            ),
            &state,
            &project_state,
            &shown(&shown_mesh),
            &shown_mesh,
            &before_draft,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        );
    }
    assert_eq!(state.view.selected.len(), 1);
    assert_eq!(
        state.view.selected.first().unwrap().kind,
        SubshapeKind::Edge
    );
}

/// Clicks each of `points` on the demo box seen from above with the Measure tool.
fn measure_clicks(points: &[Vec3]) -> modeling_workspace::viewport::state::ModelingViewportState {
    let at: Vec<iced::Point> = points.iter().map(|&p| screen_point(p)).collect();
    measure_clicks_at(&demo_box(), &at)
}

/// Where `point` lies in the window through [`test_camera`].
fn screen_point(point: Vec3) -> iced::Point {
    let bounds = test_bounds();
    let ndc = test_camera().view_projection_matrix().project_point3(point);
    iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    )
}

/// Clicks each of the window points `points` on `built` seen from above with the Measure tool.
fn measure_clicks_at(
    built: &BuiltModel,
    points: &[iced::Point],
) -> modeling_workspace::viewport::state::ModelingViewportState {
    let measure = modeling_workspace::viewport::state::PickMode::Measure;
    clicks_at(built, points, measure)
}

/// Clicks each of the window points `points` on `built` seen from above.
fn clicks_at(
    built: &BuiltModel,
    points: &[iced::Point],
    pick_mode: modeling_workspace::viewport::state::PickMode,
) -> modeling_workspace::viewport::state::ModelingViewportState {
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mesh = std::sync::Arc::new(rich_mesh(built));
    let bounds = test_bounds();
    let camera = test_camera();
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: camera.clone(),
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
    for &at in points {
        for event in [
            iced::mouse::Event::CursorMoved { position: at },
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
        ] {
            state = UpdateStateNode { data_uuid }.run(
                &ViewportEvent::new(
                    iced::Event::Mouse(event),
                    bounds,
                    iced::advanced::mouse::Cursor::Available(at),
                ),
                &state,
                &project_state,
                &shown(&mesh),
                &mesh,
                &None,
                &modeling_workspace::viewport::state::DrawnPoints::default(),
                &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
            );
        }
    }
    state
}

/// The window point `px` pixels from `from` toward `toward`, both world points.
fn screen_step(from: Vec3, toward: Vec3, px: f32) -> iced::Point {
    let (a, b) = (screen_point(from), screen_point(toward));
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx.hypot(dy);
    iced::Point::new(a.x + dx / length * px, a.y + dy / length * px)
}

/// The one snap Measure picked.
fn measured_point(
    state: &modeling_workspace::viewport::state::ModelingViewportState,
) -> modeling_workspace::viewport::state::SnapPick {
    let [snap] = &state.view.picked_snaps[..] else {
        panic!(
            "one snap, got {:?} and the picks {:?}",
            state.view.picked_snaps, state.view.selected
        );
    };
    snap.clone()
}

#[test]
fn measure_takes_a_corner_within_16_px_on_a_narrow_face() {
    let corner = Vec3::new(1.0, 0.1, 0.3);
    let built = box_data(1.0, 0.1, 0.3).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let at = screen_step(corner, Vec3::new(0.95, 0.05, 0.3), 8.0);
    let snap = measured_point(&measure_clicks_at(&built, &[at]));
    assert!(matches!(snap.point.kind, SnapKind::EdgeEnd(_)), "{snap:?}");
    assert!(snap.point.at.distance(corner) < 1e-4, "{snap:?}");
}

#[test]
fn a_corner_pick_takes_the_visible_corner_and_finds_it_again() {
    use modeling_workspace::viewport::state::{PickMode, SnapPick};
    let corner = Vec3::new(1.0, 1.0, 0.3);
    let built = demo_box();
    let at = screen_step(corner, Vec3::new(0.5, 0.5, 0.3), 8.0);
    let state = clicks_at(&built, &[at], PickMode::Corners);
    let snap = measured_point(&state);
    assert!(snap.point.at.distance(corner) < 1e-4, "{snap:?}");
    let vertex = snap.vertex(&built).expect("a corner is a vertex");
    let again = SnapPick::of_vertex(&vertex, &built).expect("the vertex is a corner");
    assert!(again.point.at.distance(corner) < 1e-4, "{again:?}");
    assert_eq!(again.vertex(&built), Some(vertex));
}

#[test]
fn a_corner_pick_down_an_edge_takes_its_near_corner() {
    use modeling_workspace::viewport::state::PickMode;
    // The camera looks down just beside the edge at (0.499, 0.499), so its far corner shows nearer the middle.
    let built = box_data(0.499, 0.499, 0.3).build();
    let middle = screen_point(Vec3::new(0.5, 0.5, 0.0));
    let snap = measured_point(&clicks_at(&built, &[middle], PickMode::Corners));
    let near = Vec3::new(0.499, 0.499, 0.3);
    assert!(snap.point.at.distance(near) < 1e-4, "{snap:?}");
}

#[test]
fn a_corner_pick_leaves_out_hidden_corners_faces_and_circle_centers() {
    use modeling_workspace::viewport::state::PickMode;
    let hidden = screen_point(Vec3::new(0.0, 0.0, 0.0));
    let middle = screen_point(Vec3::new(0.5, 0.5, 0.3));
    let center = screen_point(Vec3::new(0.0, 0.0, 1.0));
    for (built, at) in [
        (box_data(1.0, 1.0, 3.0).build(), hidden),
        (demo_box(), middle),
        (cylinder(), center),
    ] {
        let state = clicks_at(&built, &[at], PickMode::Corners);
        assert!(state.view.picked_snaps.is_empty(), "{at:?}");
        assert!(state.view.selected.is_empty(), "{at:?}");
    }
}

#[test]
fn measure_takes_a_circle_center_within_16_px_on_its_face() {
    let center = Vec3::new(0.0, 0.0, 1.0);
    let at = screen_step(center, Vec3::new(0.3, 0.2, 1.0), 10.0);
    let snap = measured_point(&measure_clicks_at(&cylinder(), &[at]));
    assert_eq!(snap.point.kind, SnapKind::CircleCenter, "{snap:?}");
    assert!(snap.point.at.distance(center) < 1e-4, "{snap:?}");
}

#[test]
fn measure_takes_an_edge_clicked_in_its_middle() {
    let state = measure_clicks(&[Vec3::new(0.5, 0.0, 0.3)]);
    assert!(
        state.view.picked_snaps.is_empty(),
        "{:?}",
        state.view.picked_snaps
    );
    let [edge] = state.view.selected.iter().collect::<Vec<_>>()[..] else {
        panic!("one pick, got {:?}", state.view.selected);
    };
    assert_eq!(edge.kind, SubshapeKind::Edge);
}

#[test]
fn a_measure_pick_after_a_pair_starts_over() {
    let third = Vec3::new(0.5, 1.0, 0.3);
    let state = measure_clicks(&[Vec3::new(0.5, 0.0, 0.3), Vec3::new(1.0, 0.5, 0.3), third]);
    let [edge] = state.view.selected.iter().collect::<Vec<_>>()[..] else {
        panic!("one pick, got {:?}", state.view.selected);
    };
    let [x, y, z] = edge.fingerprint.centroid;
    assert!(
        Vec3::new(x as f32, y as f32, z as f32).distance(third) < 1e-4,
        "{edge:?}"
    );
}

#[test]
fn hover_follows_the_camera_under_a_resting_pointer() {
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mesh = std::sync::Arc::new(rich_mesh(&demo_box()));
    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let center = iced::Point::new(400.0, 400.0);
    let feed = |state: &ModelingViewportState, event: iced::Event| {
        node.run(
            &ViewportEvent::new(
                event,
                bounds,
                iced::advanced::mouse::Cursor::Available(center),
            ),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };

    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    state = feed(
        &state,
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: center }),
    );
    assert!(state.view.hovered.is_some(), "the pointer rests on the box");

    state.view.camera.pos = Vec3::new(50.0, 50.0, 5.0);
    state = feed(
        &state,
        iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )),
    );
    assert_eq!(
        state.view.hovered, None,
        "the box moved away from the pointer"
    );
}

#[test]
fn measure_takes_a_flat_face_clicked_at_its_center() {
    let state = measure_clicks(&[Vec3::new(0.5, 0.5, 0.3)]);
    assert!(
        state.view.picked_snaps.is_empty(),
        "{:?}",
        state.view.picked_snaps
    );
    let [face] = state.view.selected.iter().collect::<Vec<_>>()[..] else {
        panic!("one pick, got {:?}", state.view.selected);
    };
    assert_eq!(face.kind, SubshapeKind::Face);
}

#[test]
fn rich_mesh_leaves_out_the_seam_of_a_cylinder() {
    let mesh = rich_mesh(&cylinder());
    let tags: Vec<_> = mesh.edges.iter().map(|e| &e.name.tag).collect();
    assert_eq!(tags.len(), 2, "only the two rims: {tags:?}");
    assert!(mesh.unnamed_edges.is_empty());
}

/// Holds a press on an edge of the demo box for the long press in `pick_mode`, then releases it.
fn hold_on_box_edge(
    pick_mode: modeling_workspace::viewport::state::PickMode,
) -> modeling_workspace::viewport::state::ModelingViewportState {
    use modeling_workspace::viewport::gesture::LONG_PRESS;
    use modeling_workspace::viewport::state::ModelingViewportState;
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = viewport::ProjectState::new(tracked);
    let mesh = std::sync::Arc::new(rich_mesh(&demo_box()));
    let node = modeling_workspace::viewport::scene_nodes::UpdateStateNode { data_uuid };
    let camera = test_camera();
    let ndc = camera
        .view_projection_matrix()
        .project_point3(Vec3::new(0.98, 0.5, 0.3));
    let at = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * test_bounds().width,
        (1.0 - ndc.y) / 2.0 * test_bounds().height,
    );
    let start = iced::time::Instant::now();
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_list_offered: true,
            pick_mode,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    for event in [
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at }),
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        iced::Event::Window(iced::window::Event::RedrawRequested(start)),
        iced::Event::Window(iced::window::Event::RedrawRequested(start + LONG_PRESS)),
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        )),
    ] {
        state = node.run(
            &viewport::ViewportEvent::new(
                event,
                test_bounds(),
                iced::advanced::mouse::Cursor::Available(at),
            ),
            &state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        );
    }
    state
}

#[test]
fn a_held_press_on_an_edge_lists_it_with_its_face_and_picks_nothing() {
    use modeling_workspace::viewport::pick_list::PickCandidate;
    let state = hold_on_box_edge(modeling_workspace::viewport::state::PickMode::Normal);
    let list = state
        .tools
        .pick_list
        .clone()
        .expect("the held press opens the pick list");
    let kinds: Vec<SubshapeKind> = list
        .candidates
        .iter()
        .filter_map(|c| match c {
            PickCandidate::Pick(hit) => Some(hit.kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, [SubshapeKind::Edge, SubshapeKind::Face]);
    assert!(
        state.view.selected.is_empty(),
        "the release of the hold clicked"
    );
}

#[test]
fn a_held_press_in_measure_opens_the_pick_list_and_measures_nothing() {
    let state = hold_on_box_edge(modeling_workspace::viewport::state::PickMode::Measure);
    assert!(
        state.tools.pick_list.is_some(),
        "Measure offers the pick list"
    );
    assert!(
        state.view.selected.is_empty(),
        "the hold measured {:?}",
        state.view.selected
    );
}

#[test]
fn hovering_the_body_entry_of_the_pick_list_lights_the_edges_of_every_face() {
    use model_mesh::mesh_cache::SharedModel;
    use modeling_workspace::viewport::pick_list::{self, PickCandidate};
    use modeling_workspace::viewport::state::ModelingViewportState;
    let built = std::sync::Arc::new(demo_box());
    let mesh = rich_mesh(&built);
    let camera = test_camera();
    let ndc = camera
        .view_projection_matrix()
        .project_point3(Vec3::new(0.5, 0.5, 0.3));
    let at = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * test_bounds().width,
        (1.0 - ndc.y) / 2.0 * test_bounds().height,
    );
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            model: Some(SharedModel(built, true)),
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    assert!(pick_list::open(&mut state, &[], &mesh, at, test_bounds()));
    let body = state
        .tools
        .pick_list
        .as_ref()
        .and_then(|list| {
            list.candidates
                .iter()
                .position(|c| matches!(c, PickCandidate::Body(_)))
        })
        .expect("the list offers the body of the face");
    pick_list::hover(&mut state, Some(body));
    let faces: std::collections::BTreeSet<_> =
        mesh.faces.iter().map(|face| face.name.clone()).collect();
    assert_eq!(faces.len(), 6);
    assert_eq!(state.view.hovered_body_faces, faces);
    assert_eq!(
        state.view.hovered, None,
        "the face under the cursor lights alone"
    );
}

#[test]
fn rich_mesh_carries_walk_errors() {
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(12345),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let mesh = common::drawn(pd.build());
    assert_eq!(mesh.errors.len(), 1);
    assert_eq!(mesh.errors[0].step, Uuid::from_u128(200));
}

/// The sketch changes the view asks the application to commit, oldest first.
fn sketch_changes(
    state: &modeling_workspace::viewport::state::ModelingViewportState,
) -> Vec<(Uuid, modeling_module::operation::sketch::SketchChange)> {
    use modeling_workspace::viewport::outbox::ViewRequest;
    state
        .outbox
        .iter()
        .filter_map(|request| match request {
            ViewRequest::SketchChange(sketch, change) => Some((*sketch, change.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn first_line_lands_in_a_fresh_empty_sketch() {
    use modeling_module::operation::sketch::Sketch;
    use modeling_module::session_data::{SessionChange, SketchTool};
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    let sketch_id = Uuid::from_u128(77);
    let create = ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(Sketch::default()),
        part_number: None,
        joins_touching: true,
        folder: None,
    });

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<modeling_module::ModelingModule>();
    let data_uuid = *data;
    data.apply_persistent(create.clone());
    data.apply_session(SessionChange::EnterSketch(sketch_id));
    data.apply_session(SessionChange::SetTool(SketchTool::Line));
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    // The mesh of the same model: empty body, but the frame must be there.
    let mut pd = PersistentData::default();
    pd.apply(create);
    let mesh = common::drawn(pd.build());
    assert!(
        shown(&mesh)
            .0
            .sketch_frames
            .iter()
            .any(|(id, _)| *id == sketch_id),
        "an empty sketch still resolves its frame"
    );

    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let mut state = ModelingViewportState::default();
    let send = |state: &ModelingViewportState, kind: iced::Event| {
        node.run(
            &ViewportEvent::new(
                kind,
                bounds,
                iced::advanced::mouse::Cursor::Available(state.view.cursor_position),
            ),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
        iced::mouse::Button::Left,
    ));
    let moved =
        |p: iced::Point| iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: p });

    // Two clicks at different screen positions draw the first line.
    state = send(&state, moved(iced::Point::new(300.0, 400.0)));
    state = send(&state, press.clone());
    state = send(&state, release.clone());
    state = send(&state, moved(iced::Point::new(500.0, 400.0)));
    state = send(&state, press);
    state = send(&state, release);

    assert!(
        sketch_changes(&state).iter().any(|(id, change)| {
            *id == sketch_id
                && matches!(
                    change,
                    modeling_module::operation::sketch::SketchChange::AddEntity { .. }
                )
        }),
        "clicking twice creates the first line: {:?}",
        sketch_changes(&state)
    );
}

#[test]
fn camera_realigns_when_active_sketch_plane_changes() {
    use modeling_module::operation::sketch::{Plane, Sketch, SketchChange, SketchPlane};
    use modeling_module::session_data::SessionChange;
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    let sketch_id = Uuid::from_u128(88);
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<modeling_module::ModelingModule>();
    let data_uuid = *data;
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(Sketch::default()),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_session(SessionChange::EnterSketch(sketch_id));
    proj.apply_changes(cb, &reg).unwrap();

    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let tick = |proj: &project::Project, state: &ModelingViewportState| {
        let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
        let (tracked, _rec) = project::TrackedProjectView::new(view.clone());
        let pd = view
            .open_data_by_id::<modeling_module::ModelingModule>(data_uuid)
            .unwrap()
            .persistent
            .clone();
        let mesh = common::drawn(pd.build());
        node.run(
            &ViewportEvent::new(
                iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                    position: iced::Point::new(1.0, 1.0),
                }),
                bounds,
                iced::advanced::mouse::Cursor::Available(iced::Point::new(1.0, 1.0)),
            ),
            state,
            &ProjectState::new(tracked),
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    // The application reports the free part of the view.
    let state = ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            free_frame: Some(iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(1.0, 1.0),
            )),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = tick(&proj, &state);
    // Aligned onto the default XY plane: looking along -Z.
    assert!(
        state.view.camera.front().z < -0.99,
        "{:?}",
        state.view.camera.front()
    );

    // Switching the plane mid-edit realigns onto the new plane.
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(data_uuid)
        .unwrap();
    data.apply_persistent(
        ModelingTransaction::Edit {
            step_id: sketch_id,
            change: ModelingChange::Sketch(SketchChange::SetPlane(SketchPlane::World(Plane::YZ))),
        },
        &mut cb,
    );
    proj.apply_changes(cb, &reg).unwrap();
    let state = tick(&proj, &state);
    assert!(
        state.view.camera.front().x < -0.99,
        "camera still looks along {:?} after the plane switch",
        state.view.camera.front()
    );
}

#[test]
fn jittery_touchpad_click_still_draws() {
    use modeling_module::operation::sketch::Sketch;
    use modeling_module::session_data::{SessionChange, SketchTool};
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::ModelingViewportState;
    use viewport::{ProjectState, ViewportEvent};

    let sketch_id = Uuid::from_u128(99);
    let create = ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(Sketch::default()),
        part_number: None,
        joins_touching: true,
        folder: None,
    });
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<modeling_module::ModelingModule>();
    let data_uuid = *data;
    data.apply_persistent(create.clone());
    data.apply_session(SessionChange::EnterSketch(sketch_id));
    data.apply_session(SessionChange::SetTool(SketchTool::Line));
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mut pd = PersistentData::default();
    pd.apply(create);
    let mesh = common::drawn(pd.build());
    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let mut state = ModelingViewportState::default();
    let send = |state: &ModelingViewportState, kind: iced::Event| {
        node.run(
            &ViewportEvent::new(
                kind,
                bounds,
                iced::advanced::mouse::Cursor::Available(state.view.cursor_position),
            ),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
        iced::mouse::Button::Left,
    ));
    let moved =
        |p: iced::Point| iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: p });

    // A touchpad click wiggles a couple of pixels between press and release.
    state = send(&state, moved(iced::Point::new(300.0, 400.0)));
    state = send(&state, press.clone());
    state = send(&state, moved(iced::Point::new(302.0, 401.0)));
    state = send(&state, release.clone());
    state = send(&state, moved(iced::Point::new(500.0, 400.0)));
    state = send(&state, press);
    state = send(&state, moved(iced::Point::new(498.0, 399.0)));
    state = send(&state, release);

    assert!(
        sketch_changes(&state).iter().any(|(id, change)| {
            *id == sketch_id
                && matches!(
                    change,
                    modeling_module::operation::sketch::SketchChange::AddEntity { .. }
                )
        }),
        "jittery clicks still draw the line: {:?}",
        sketch_changes(&state)
    );
}

/// Two touching unit squares extruded as one slab: the merged profile
/// must still name every face and edge, or nothing is pickable.
#[test]
fn rich_mesh_names_merged_touching_rectangles() {
    let mut points: Vec<(Uuid, SketchPoint)> = Vec::new();
    let mut entities: Vec<(Uuid, SketchEntity)> = Vec::new();
    for (base, x0) in [(0u128, 0.0f64), (40u128, 1.0)] {
        let corners = [(x0, 0.0), (x0 + 1.0, 0.0), (x0 + 1.0, 1.0), (x0, 1.0)];
        for (i, (x, y)) in corners.iter().enumerate() {
            points.push((
                Uuid::from_u128(1 + base + i as u128),
                SketchPoint {
                    pos: Point2D::new(*x, *y),
                    fixed: false,
                },
            ));
        }
        for i in 0..4u128 {
            entities.push((
                Uuid::from_u128(11 + base + i),
                SketchEntity::Line {
                    start: Uuid::from_u128(1 + base + i),
                    end: Uuid::from_u128(1 + base + (i + 1) % 4),
                },
            ));
        }
    }
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points,
        entities,
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(SKETCH_STEP),
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_STEP),
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mesh = rich_mesh(&built);
    assert_eq!(mesh.faces.len(), 6);
    assert_eq!(mesh.edges.len(), 12);
    assert_eq!(mesh.unnamed, 0, "everything pickable must be named");
}

#[test]
fn pick_mid_edge_wins_over_the_adjacent_face() {
    // Orbit view onto the box's top cap and front wall. The cursor sits a
    // few pixels below the shared cap edge, on the wall, whose hit point
    // is closer to the camera than the edge. The visible edge must still
    // win the pick along its whole length, not only near its corners.
    let camera = Camera {
        pos: Vec3::new(0.5, -2.0, 1.8),
        yaw: FRAC_PI_2,
        pitch: -0.583,
        aspect: 1.0,
        ..Camera::default()
    };
    let bounds = test_bounds();
    let mesh = rich_mesh(&demo_box());
    let on_wall = Vec3::new(0.5, 0.0, 0.28);
    let ndc = camera.view_projection_matrix().project_point3(on_wall);
    let px = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * bounds.width,
        (1.0 - ndc.y) / 2.0 * bounds.height,
    );
    let hit = pick(&mesh, &camera, px, bounds, Clip::default()).expect("box under cursor");
    assert_eq!(
        hit.kind,
        SubshapeKind::Edge,
        "expected the cap edge, got {:?}",
        hit.name
    );
}

/// A project editing one empty sketch with the rectangle tool, driven
/// through the viewport's update node.
struct RectangleSketch {
    sketch_id: Uuid,
    node: modeling_workspace::viewport::scene_nodes::UpdateStateNode,
    project: viewport::ProjectState,
    mesh: std::sync::Arc<modeling_workspace::viewport::scene_nodes::RichMesh>,
    bounds: iced::Rectangle,
}

impl RectangleSketch {
    fn new(sketch_id: Uuid, bounds: iced::Rectangle) -> Self {
        use modeling_module::operation::sketch::Sketch;
        use modeling_module::session_data::{SessionChange, SketchTool};

        let create = ModelingTransaction::Create(Create {
            id: sketch_id,
            before: None,
            name: "sketch".into(),
            operation: ModelingOperation::Sketch(Sketch::default()),
            part_number: None,
            joins_touching: true,
            folder: None,
        });
        let mut reg = project::ModuleRegistry::new();
        reg.register::<modeling_module::ModelingModule>();
        let mut proj = project::Project::new();
        let view = proj.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let mut doc = view.create_document::<modeling_module::ModelingModule>(
            &mut cb,
            "/doc".try_into().unwrap(),
        );
        let mut data = doc.primary_data::<modeling_module::ModelingModule>();
        let data_uuid = *data;
        data.apply_persistent(create.clone());
        data.apply_session(SessionChange::EnterSketch(sketch_id));
        data.apply_session(SessionChange::SetTool(SketchTool::Rectangle));
        proj.apply_changes(cb, &reg).unwrap();
        let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
        let (tracked, _recorder) = project::TrackedProjectView::new(view);

        let mut pd = PersistentData::default();
        pd.apply(create);
        Self {
            sketch_id,
            node: modeling_workspace::viewport::scene_nodes::UpdateStateNode { data_uuid },
            project: viewport::ProjectState::new(tracked),
            mesh: common::drawn(pd.build()),
            bounds,
        }
    }

    fn send(
        &self,
        state: &modeling_workspace::viewport::state::ModelingViewportState,
        event: iced::mouse::Event,
    ) -> modeling_workspace::viewport::state::ModelingViewportState {
        self.send_event(state, iced::Event::Mouse(event))
    }

    fn send_event(
        &self,
        state: &modeling_workspace::viewport::state::ModelingViewportState,
        event: iced::Event,
    ) -> modeling_workspace::viewport::state::ModelingViewportState {
        self.node.run(
            &viewport::ViewportEvent::new(
                event,
                self.bounds,
                iced::advanced::mouse::Cursor::Unavailable,
            ),
            state,
            &self.project,
            &shown(&self.mesh),
            &self.mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    }

    /// Presses at the first point, moves through the rest, releases at the last.
    fn drag(
        &self,
        state: &modeling_workspace::viewport::state::ModelingViewportState,
        path: &[iced::Point],
    ) -> modeling_workspace::viewport::state::ModelingViewportState {
        use iced::mouse::{Button, Event};
        let mut state = self.send(state, Event::CursorMoved { position: path[0] });
        state = self.send(&state, Event::ButtonPressed(Button::Left));
        for &position in &path[1..] {
            state = self.send(&state, Event::CursorMoved { position });
        }
        self.send(&state, Event::ButtonReleased(Button::Left))
    }
}

#[test]
fn dragging_with_the_rectangle_tool_draws_instead_of_panning() {
    use modeling_module::operation::sketch::SketchChange;
    use modeling_workspace::viewport::state::ModelingViewportState;

    let sketch = RectangleSketch::new(Uuid::from_u128(78), test_bounds());
    let start = iced::Point::new(300.0, 300.0);
    let state = sketch.send(
        &ModelingViewportState::default(),
        iced::mouse::Event::CursorMoved { position: start },
    );
    let camera_before = state.view.camera.clone();
    let state = sketch.drag(
        &state,
        &[
            start,
            iced::Point::new(380.0, 360.0),
            iced::Point::new(460.0, 420.0),
        ],
    );

    let lines = sketch_changes(&state)
        .iter()
        .filter(|(id, change)| {
            *id == sketch.sketch_id && matches!(change, SketchChange::AddEntity { .. })
        })
        .count();
    assert_eq!(lines, 4, "one drag draws the four rectangle sides");
    assert!(
        state.outbox.iter().any(|request| matches!(
            request,
            modeling_workspace::viewport::outbox::ViewRequest::ToolDone
        )),
        "a finished rectangle hands back to selection"
    );
    assert_eq!(
        state.view.camera.pos, camera_before.pos,
        "a drawing drag must not pan the camera"
    );
}

/// The dialog of a sketch opened again leaves the view picking nothing of the model.
#[test]
fn a_finger_draws_from_its_press_to_above_itself_while_the_model_takes_no_picks() {
    use iced::touch::{Event as Touch, Finger};
    use modeling_module::operation::sketch::SketchChange;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

    let sketch = RectangleSketch::new(Uuid::from_u128(79), test_bounds());
    let corners = |mode| {
        let mut state = ModelingViewportState::default();
        state.inbox.pick_mode = mode;
        let id = Finger(1);
        let at = |x, y| iced::Point::new(x, y);
        let camera = state.view.camera.clone();
        for event in [
            Touch::FingerPressed {
                id,
                position: at(300.0, 300.0),
            },
            Touch::FingerMoved {
                id,
                position: at(380.0, 360.0),
            },
            Touch::FingerMoved {
                id,
                position: at(460.0, 420.0),
            },
            Touch::FingerLifted {
                id,
                position: at(460.0, 420.0),
            },
        ] {
            state = sketch.send_event(&state, iced::Event::Touch(event));
        }
        assert_eq!(
            state.view.camera.pos, camera.pos,
            "{mode:?}: the view moved"
        );
        sketch_changes(&state)
            .into_iter()
            .filter_map(|(_, change)| match change {
                SketchChange::AddPoint { point, .. } => Some((point.pos.x, point.pos.y)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let drawn = corners(PickMode::Off);
    assert_eq!(drawn.len(), 4, "the four corners of the rectangle");
    assert_eq!(drawn, corners(PickMode::Normal));
}

#[test]
fn drawn_rectangle_corners_project_back_under_the_cursor() {
    use modeling_module::operation::sketch::SketchChange;
    use modeling_workspace::viewport::state::ModelingViewportState;

    // A non-square viewport, so the pick aspect must match the viewport.
    let bounds = iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 1024.0,
        height: 768.0,
    };
    let sketch = RectangleSketch::new(Uuid::from_u128(79), bounds);
    let frame = shown(&sketch.mesh)
        .0
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == sketch.sketch_id)
        .map(|(_, f)| f.clone())
        .expect("the sketch was created above");
    let (from, to) = (
        iced::Point::new(400.0, 300.0),
        iced::Point::new(550.0, 420.0),
    );
    let state = sketch.drag(
        &ModelingViewportState::default(),
        &[from, iced::Point::new(450.0, 340.0), to],
    );

    let corners: Vec<iced::Point> = sketch_changes(&state)
        .iter()
        .filter_map(|(_, change)| match change {
            SketchChange::AddPoint { point, .. } => {
                let world = frame.lift(point.pos);
                state
                    .view
                    .camera
                    .world_to_screen([world.x(), world.y(), world.z()], bounds)
            }
            _ => None,
        })
        .collect();
    for cursor in [from, to] {
        assert!(
            corners.iter().any(|c| c.distance(cursor) < 0.5),
            "a corner projects under {cursor:?}: {corners:?}"
        );
    }
}

/// The demo box transactions: the sketch, then optionally its extrude.
fn demo_steps(with_extrude: bool) -> Vec<ModelingTransaction> {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(1 + i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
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
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let mut txs = vec![ModelingTransaction::Create(Create {
        id: Uuid::from_u128(SKETCH_STEP),
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        joins_touching: true,
        folder: None,
    })];
    if with_extrude {
        txs.push(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(200),
            before: None,
            name: "extrude".into(),
            operation: ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(SKETCH_STEP),
                extent: ExtrudeExtent::Blind { depth: 0.3 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    txs
}

/// Clicks the view center of a project holding `txs`, starting from `state`.
fn click_center(
    txs: &[ModelingTransaction],
    state: &modeling_workspace::viewport::state::ModelingViewportState,
) -> modeling_workspace::viewport::state::ModelingViewportState {
    click_center_in(txs, &[], state)
}

/// Clicks the view center like [`click_center`], with `session` applied to the document.
fn click_center_in(
    txs: &[ModelingTransaction],
    session: &[SessionChange],
    state: &modeling_workspace::viewport::state::ModelingViewportState,
) -> modeling_workspace::viewport::state::ModelingViewportState {
    use iced::mouse::{Button, Event};
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<modeling_module::ModelingModule>();
    let data_uuid = *data;
    let mut pd = PersistentData::default();
    for tx in txs {
        data.apply_persistent(tx.clone());
        pd.apply(tx.clone());
    }
    for change in session {
        data.apply_session(change.clone());
    }
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = viewport::ProjectState::new(tracked);
    let mesh = common::drawn(pd.build());
    let node = modeling_workspace::viewport::scene_nodes::UpdateStateNode { data_uuid };
    let center = iced::Point::new(400.0, 400.0);
    let mut state = state.clone();
    for event in [
        Event::CursorMoved { position: center },
        Event::ButtonPressed(Button::Left),
        Event::ButtonReleased(Button::Left),
    ] {
        state = node.run(
            &viewport::ViewportEvent::new(
                iced::Event::Mouse(event),
                test_bounds(),
                iced::advanced::mouse::Cursor::Available(center),
            ),
            &state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        );
    }
    state
}

#[test]
fn model_click_toggles_a_sketch_region() {
    let txs = demo_steps(false);
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    assert_eq!(state.view.picked_regions.len(), 1);
    assert_eq!(state.view.picked_regions[0].0, Uuid::from_u128(SKETCH_STEP));
    std::thread::sleep(DOUBLE_TAP);
    let state = click_center(&txs, &state);
    assert!(
        state.view.picked_regions.is_empty(),
        "second click deselects"
    );
}

#[test]
fn a_double_click_on_a_region_keeps_it_picked_and_opens_its_sketch() {
    let txs = demo_steps(false);
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &click_center(&txs, &state));
    assert_eq!(state.view.picked_regions.len(), 1);
    assert_eq!(
        state.outbox.iter().find_map(|request| match request {
            modeling_workspace::viewport::outbox::ViewRequest::OpenStep(step) => Some(*step),
            _ => None,
        }),
        Some(Uuid::from_u128(SKETCH_STEP))
    );
}

#[test]
fn model_click_on_a_sketch_line_picks_the_line_over_its_region() {
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: Camera {
                pos: Vec3::new(0.0, 0.5, 5.0),
                ..test_camera()
            },
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&demo_steps(false), &state);
    assert!(state.view.picked_regions.is_empty());
    assert_eq!(
        state.view.picked_curves,
        vec![(Uuid::from_u128(SKETCH_STEP), Uuid::from_u128(14))],
        "the left line under the cursor"
    );
}

/// Shows the demo sketch, which its extrude hides.
fn show_sketch() -> [SessionChange; 1] {
    [SessionChange::SetStepVisibility(
        Uuid::from_u128(SKETCH_STEP),
        Some(true),
    )]
}

#[test]
fn a_face_in_front_of_a_region_wins_the_click() {
    let txs = demo_steps(true);
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center_in(&txs, &show_sketch(), &state);
    assert!(state.view.picked_regions.is_empty());
    assert_eq!(
        state.view.selected.len(),
        1,
        "the top cap sits above the sketch"
    );
}

#[test]
fn a_selected_sketch_behind_a_face_wins_the_click() {
    let txs = demo_steps(true);
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            selected_sketch: Some(Uuid::from_u128(SKETCH_STEP)),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center_in(&txs, &show_sketch(), &state);
    assert!(state.view.selected.is_empty());
    assert_eq!(
        state.view.picked_regions.len(),
        1,
        "the region under the top cap"
    );
    assert_eq!(
        state.view.selected_sketch,
        Some(Uuid::from_u128(SKETCH_STEP))
    );
}

#[test]
fn a_picked_region_behind_a_face_leaves_the_face_clickable() {
    let txs = demo_steps(true);
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            selected_sketch: Some(Uuid::from_u128(SKETCH_STEP)),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let mut state = click_center_in(&txs, &show_sketch(), &state);
    state.view.selected_sketch = None;
    std::thread::sleep(DOUBLE_TAP);
    let state = click_center_in(&txs, &show_sketch(), &state);
    assert_eq!(
        state.view.picked_regions.len(),
        1,
        "the region stays picked"
    );
    assert_eq!(
        state.view.selected.len(),
        1,
        "the top cap in front takes the click"
    );
}

#[test]
fn clicking_a_picked_face_point_again_unpicks_it() {
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let txs = demo_steps(true);
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Points,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    assert_eq!(state.view.picked_points.len(), 1);
    let state = click_center(&txs, &state);
    assert!(state.view.picked_points.is_empty());
}

#[test]
fn profiles_click_near_an_edge_picks_the_flat_face() {
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            // Orbit view whose center ray meets the top cap just inside its front edge.
            camera: Camera {
                pos: Vec3::new(0.5, 0.03, 0.3) - Vec3::new(0.0, 0.835, -0.551) * 3.0,
                yaw: FRAC_PI_2,
                pitch: -0.583,
                aspect: 1.0,
                ..Camera::default()
            },
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Profiles,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&demo_steps(true), &state);
    assert!(state.view.picked_regions.is_empty());
    assert_eq!(state.view.selected.len(), 1);
    assert_eq!(
        state.view.selected.first().unwrap().kind,
        SubshapeKind::Face
    );
}

#[test]
fn faces_click_near_an_edge_picks_the_face() {
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            // Orbit view whose center ray meets the top cap just inside its front edge.
            camera: Camera {
                pos: Vec3::new(0.5, 0.03, 0.3) - Vec3::new(0.0, 0.835, -0.551) * 3.0,
                yaw: FRAC_PI_2,
                pitch: -0.583,
                aspect: 1.0,
                ..Camera::default()
            },
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Faces,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&demo_steps(true), &state);
    assert_eq!(state.view.selected.len(), 1);
    assert_eq!(
        state.view.selected.first().unwrap().kind,
        SubshapeKind::Face
    );
}

/// A section of `plane`, seen from the test camera.
fn section(plane: SectionPlane, offset: f64) -> SectionView {
    SectionView {
        id: Uuid::from_u128(1),
        name: "Section 1".into(),
        plane,
        offset,
        eye: test_camera().pos.into(),
        flip: false,
        shown: true,
    }
}

#[test]
fn pick_on_a_section_cap_selects_nothing() {
    let mesh = rich_mesh(&demo_box());
    let clip = Clip::of(section_clip(
        &section(SectionPlane::World(Plane::XY), 0.15),
        &mesh,
    ));
    let hit = pick(
        &mesh,
        &test_camera(),
        iced::Point::new(400.0, 400.0),
        test_bounds(),
        clip,
    );
    assert!(
        hit.is_none(),
        "the inner side of the bottom picked: {hit:?}"
    );
}

#[test]
fn pick_skips_edges_behind_a_section_cap() {
    let mesh = rich_mesh(&demo_box());
    let camera = test_camera();
    let bottom_edge = Vec3::new(0.98, 0.5, 0.0);
    let ndc = camera.view_projection_matrix().project_point3(bottom_edge);
    let px = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * test_bounds().width,
        (1.0 - ndc.y) / 2.0 * test_bounds().height,
    );
    let clip = Clip::of(section_clip(
        &section(SectionPlane::World(Plane::XY), 0.15),
        &mesh,
    ));
    let hit = pick(&mesh, &camera, px, test_bounds(), clip);
    assert!(hit.is_none(), "an edge under the cap picked: {hit:?}");
}

/// Seen from above its middle, the walls of the box and its bottom all look away.
#[test]
fn a_slice_through_the_bottom_picks_all_four_edges_of_it() {
    let mesh = rich_mesh(&demo_box());
    let camera = test_camera();
    let clip = Clip::slice(&ResolvedFrame::world(Plane::XY));
    for at in [(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)] {
        let edge = Vec3::new(at.0, at.1, 0.0);
        let ndc = camera.view_projection_matrix().project_point3(edge);
        let px = iced::Point::new(
            (ndc.x + 1.0) / 2.0 * test_bounds().width,
            (1.0 - ndc.y) / 2.0 * test_bounds().height,
        );
        let hit = pick(&mesh, &camera, px, test_bounds(), clip);
        assert_eq!(hit.map(|h| h.kind), Some(SubshapeKind::Edge), "{at:?}");
    }
}

#[test]
fn two_sections_cut_together() {
    let mesh = rich_mesh(&demo_box());
    let clip = Clip::of(
        [
            section(SectionPlane::World(Plane::XY), 0.15),
            section(SectionPlane::World(Plane::YZ), 0.5),
        ]
        .iter()
        .filter_map(|s| section_clip(s, &mesh)),
    );
    assert_eq!(clip.planes().len(), 2);
    let kept = |p: Vec3| clip.keeps(p);
    let [z, x] = [clip.planes()[0], clip.planes()[1]];
    let inside = Vec3::new(0.5, 0.5, 0.15);
    let beyond_z = inside + z.normal * 0.05;
    let beyond_x = inside + x.normal * 0.05;
    assert!(kept(inside - z.normal * 0.05 - x.normal * 0.05));
    assert!(
        !kept(beyond_z - x.normal * 0.05),
        "the first plane cuts alone"
    );
    assert!(
        !kept(beyond_x - z.normal * 0.05),
        "the second plane cuts alone"
    );
    let outline = cut_outline(&mesh, &clip);
    assert!(!outline.is_empty());
    assert!(
        outline.iter().flatten().all(|p| clip
            .planes()
            .iter()
            .all(|plane| plane.normal.dot(*p) <= plane.distance + 1e-4)),
        "each cut's outline stops where the other cut starts"
    );
    let on_both = |p: &Vec3| {
        clip.planes()
            .iter()
            .all(|plane| (plane.normal.dot(*p) - plane.distance).abs() < 1e-4)
    };
    let meeting: f32 = outline
        .iter()
        .filter(|[a, b]| on_both(a) && on_both(b))
        .map(|[a, b]| a.distance(*b))
        .sum();
    assert!(
        (meeting - 1.0).abs() < 1e-3,
        "the caps meet along the box's depth, not {meeting}"
    );
}

#[test]
fn section_on_a_face_offsets_into_the_body() {
    let mesh = rich_mesh(&demo_box());
    let end = mesh
        .faces
        .iter()
        .find(|f| {
            matches!(
                f.name.tag,
                NameTag::ExtrudeCap {
                    side: CapSide::End,
                    ..
                }
            )
        })
        .expect("the box has an end cap");
    let clip = section_clip(&section(SectionPlane::Face(end.name.clone()), 0.1), &mesh)
        .expect("the face is in the mesh");
    assert!(clip.normal.abs_diff_eq(Vec3::Z, 1e-5), "{:?}", clip.normal);
    assert!((clip.distance - 0.2).abs() < 1e-5, "{}", clip.distance);
}

#[test]
fn section_hides_the_side_of_the_camera() {
    let mesh = rich_mesh(&demo_box());
    for eye in [Vec3::new(0.5, -5.0, 0.2), Vec3::new(0.5, 5.0, 0.2)] {
        let clip = section_clip(
            &SectionView {
                eye: eye.into(),
                ..section(SectionPlane::World(Plane::XZ), 0.0)
            },
            &mesh,
        )
        .expect("origin planes always resolve");
        assert!(!clip.keeps(eye), "{eye} is kept by {clip:?}");
    }
}

#[test]
fn faces_click_on_a_small_hole_picks_its_wall() {
    use modeling_module::operation::hole::{Hole, HoleKind};
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let mut txs = demo_steps(true);
    txs.push(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "hole".into(),
        operation: ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Simple { diameter: 0.1 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Faces,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    let picked: Vec<_> = state.view.selected.iter().map(|p| &p.name.tag).collect();
    assert!(
        matches!(picked.as_slice(), [NameTag::HoleWall { .. }]),
        "{picked:?}"
    );
}

#[test]
fn faces_click_beside_a_large_bore_picks_the_flat_face() {
    use modeling_module::operation::hole::{Hole, HoleKind};
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let mut txs = demo_steps(true);
    txs.push(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "hole".into(),
        operation: ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            // The rim passes just beside the view center.
            centers: vec![Point2D::new(0.75, 0.5)],
            kind: HoleKind::Simple { diameter: 0.46 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Faces,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    let picked: Vec<_> = state
        .view
        .selected
        .iter()
        .map(|p| (p.kind, p.planar))
        .collect();
    assert_eq!(picked, [(SubshapeKind::Face, true)]);
}

/// The axis a click asks the application to take.
fn picked_axis(
    state: &modeling_workspace::viewport::state::ModelingViewportState,
) -> Option<modeling_workspace::viewport::axis_pick::AxisCandidate> {
    state.outbox.iter().find_map(|request| match request {
        modeling_workspace::viewport::outbox::ViewRequest::AxisPicked(axis) => Some(axis.clone()),
        _ => None,
    })
}

/// The plane a click asks the application to take.
fn picked_plane(
    state: &modeling_workspace::viewport::state::ModelingViewportState,
) -> Option<PlaneCandidate> {
    state.outbox.iter().find_map(|request| match request {
        modeling_workspace::viewport::outbox::ViewRequest::PlanePicked(plane) => {
            Some(plane.clone())
        }
        _ => None,
    })
}

#[test]
fn axis_click_beside_a_bore_takes_its_rim() {
    use modeling_module::operation::hole::{Hole, HoleKind};
    use modeling_workspace::viewport::axis_pick::AxisCandidate;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let mut txs = demo_steps(true);
    txs.push(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "hole".into(),
        operation: ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.75, 0.5)],
            kind: HoleKind::Simple { diameter: 0.46 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Axis,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    assert!(
        matches!(&picked_axis(&state), Some(AxisCandidate::Edge(edge)) if edge.name.step == Uuid::from_u128(300)),
        "{:?}",
        picked_axis(&state)
    );
}

#[test]
fn axis_click_on_an_origin_axis_takes_it() {
    use modeling_module::operation::pattern::WorldAxis;
    use modeling_workspace::viewport::axis_pick::AxisCandidate;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: Camera {
                pos: Vec3::new(-5.0, 0.0, 5.0),
                ..test_camera()
            },
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Axis,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&demo_steps(false), &state);
    assert_eq!(
        picked_axis(&state),
        Some(AxisCandidate::World(WorldAxis::X))
    );
}

#[test]
fn hidden_datums_never_pick() {
    use modeling_module::operation::datum::DatumPlane;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    const DATUM: u128 = 300;
    let mut txs = demo_steps(false);
    txs.push(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(DATUM),
        before: None,
        name: "datum".into(),
        operation: ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..Default::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Plane,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let shown = click_center(&txs, &state);
    assert_eq!(
        picked_plane(&shown),
        Some(PlaneCandidate::Datum(Uuid::from_u128(DATUM)))
    );
    let hide = [SessionChange::SetStepVisibility(
        Uuid::from_u128(DATUM),
        Some(false),
    )];
    let hidden = click_center_in(&txs, &hide, &state);
    assert_eq!(
        picked_plane(&hidden),
        Some(PlaneCandidate::World(Plane::XY))
    );
}

#[test]
fn origin_planes_reach_past_a_box_around_the_origin() {
    use modeling_workspace::viewport::plane_pick::origin_quads;
    let bounds = Some((Vec3::new(-30.0, -30.0, 0.0), Vec3::new(30.0, 30.0, 60.0)));
    for (plane, quad) in origin_quads(bounds) {
        let reach = quad
            .iter()
            .map(|p| p.abs().max_element())
            .fold(0.0, f32::max);
        let model = if plane == Plane::XY { 30.0 } else { 60.0 };
        assert!(reach > model, "{plane:?} reaches {reach}");
    }
}

#[test]
fn a_face_behind_an_origin_plane_takes_the_plane_pick() {
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let mut txs = demo_steps(true);
    if let ModelingTransaction::Create(Create {
        operation: ModelingOperation::Sketch(sketch),
        ..
    }) = &mut txs[0]
    {
        for (_, point) in &mut sketch.points {
            point.pos = Point2D::new(point.pos.x - 0.5, point.pos.y - 0.5);
        }
    }
    // Looking at the far quarter of the top cap through the XZ and YZ planes.
    let camera = Camera {
        yaw: 1.25 * std::f32::consts::PI,
        pitch: -0.6,
        aspect: 1.0,
        ..Camera::default()
    };
    let camera = Camera {
        pos: Vec3::new(-0.25, -0.25, 0.3) - camera.front() * 5.0,
        ..camera
    };
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Plane,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    assert!(
        matches!(
            &picked_plane(&state),
            Some(PlaneCandidate::Face(face))
                if matches!(face.name.tag, NameTag::ExtrudeCap { side: CapSide::End, .. })
        ),
        "{:?}",
        picked_plane(&state)
    );
}

#[test]
fn a_curved_face_picks_beside_the_planes_only_where_the_field_takes_it() {
    use modeling_workspace::viewport::plane_pick::plane_at;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let mesh = rich_mesh(&cylinder());
    let camera = Camera {
        yaw: 0.0,
        pitch: 0.0,
        aspect: 1.0,
        ..Camera::default()
    };
    let camera = Camera {
        pos: Vec3::new(0.0, 0.0, 0.5) - camera.front() * 5.0,
        ..camera
    };
    let picked = |pick_mode| {
        let state = ModelingViewportState {
            view: modeling_workspace::viewport::state::ViewState {
                camera: camera.clone(),
                ..Default::default()
            }
            .into(),
            inbox: modeling_workspace::viewport::state::Inbox {
                pick_mode,
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        plane_at(&state, &mesh, iced::Point::new(400.0, 400.0), test_bounds())
    };
    assert_eq!(picked(PickMode::Plane), None);
    let wall = picked(PickMode::PlanesOrFaces);
    assert!(
        matches!(&wall, Some(PlaneCandidate::Face(face)) if !face.planar),
        "{wall:?}"
    );
}

#[test]
fn a_datum_behind_an_origin_plane_takes_the_plane_pick() {
    use modeling_module::operation::datum::DatumPlane;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    const DATUM: u128 = 300;
    let mut txs = demo_steps(false);
    txs.push(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(DATUM),
        before: None,
        name: "datum".into(),
        operation: ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..Default::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    // Looking down at the far quarter of the datum through the XZ and YZ planes.
    let camera = Camera {
        yaw: 1.25 * std::f32::consts::PI,
        pitch: -0.6,
        aspect: 1.0,
        ..Camera::default()
    };
    let camera = Camera {
        pos: Vec3::new(-0.25, -0.25, 1.0) - camera.front() * 5.0,
        ..camera
    };
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Plane,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&txs, &state);
    assert_eq!(
        picked_plane(&state),
        Some(PlaneCandidate::Datum(Uuid::from_u128(DATUM)))
    );
}

#[test]
fn a_datum_parallel_to_an_origin_plane_competes_with_it_by_depth() {
    use modeling_module::operation::datum::DatumPlane;
    use modeling_workspace::viewport::pick_list::{candidates, PickCandidate};
    use modeling_workspace::viewport::plane_pick::plane_at;
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    let datum = PlaneCandidate::Datum(Uuid::from_u128(300));
    let mut pd = PersistentData::default();
    for tx in demo_steps(false) {
        pd.apply(tx);
    }
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "datum".into(),
        operation: ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..Default::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let mesh = rich_mesh(&pd.build());
    let center = iced::Point::new(400.0, 400.0);
    for (pitch, nearer) in [
        (-FRAC_PI_2 + 0.01, datum.clone()),
        (FRAC_PI_2 - 0.01, PlaneCandidate::World(Plane::XY)),
    ] {
        let camera = Camera {
            pitch,
            aspect: 1.0,
            ..Camera::default()
        };
        let camera = Camera {
            pos: Vec3::new(0.25, 0.25, 0.5) - camera.front() * 5.0,
            ..camera
        };
        let state = ModelingViewportState {
            view: modeling_workspace::viewport::state::ViewState {
                camera,
                ..Default::default()
            }
            .into(),
            inbox: modeling_workspace::viewport::state::Inbox {
                pick_mode: PickMode::Plane,
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        assert_eq!(plane_at(&state, &mesh, center, test_bounds()), Some(nearer));
        let listed = candidates(&state, &[], &mesh, center, test_bounds());
        for plane in [datum.clone(), PlaneCandidate::World(Plane::XY)] {
            assert!(
                listed.contains(&PickCandidate::Plane(plane.clone())),
                "{plane:?} in {listed:?}"
            );
        }
    }
}

#[test]
fn an_orbit_turns_around_the_grabbed_point_unless_it_lies_deeper_than_the_middle() {
    use modeling_workspace::viewport::navigation::{pivot_at, PivotKind};
    use modeling_workspace::viewport::state::ModelingViewportState;
    let mesh = rich_mesh(&demo_box());
    let bounds = test_bounds();
    let mut camera = Camera {
        target: Vec3::new(0.5, 0.5, 0.15),
        yaw: FRAC_PI_2,
        pitch: -0.5,
        aspect: 1.0,
        ..Camera::default()
    };
    camera.set_distance(5.0);
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let screen = |p: Vec3| {
        state
            .view
            .camera
            .world_to_screen(p.to_array().map(f64::from), bounds)
            .expect("in front of the camera")
    };
    let middle = Vec3::new(0.5, 0.5, 0.15);
    let near = pivot_at(&state, screen(Vec3::new(0.5, 0.3, 0.3)), &mesh, bounds);
    assert_eq!(near.1, PivotKind::Grabbed);
    assert!(near.0.distance(Vec3::new(0.5, 0.3, 0.3)) < 0.01, "{near:?}");
    for at in [
        screen(Vec3::new(0.5, 0.7, 0.3)),
        iced::Point::new(10.0, 10.0),
    ] {
        let (point, kind) = pivot_at(&state, at, &mesh, bounds);
        assert_eq!(kind, PivotKind::Middle);
        assert!(point.distance(middle) < 0.01, "{point:?}");
    }
}

#[test]
fn a_drag_orbit_after_a_face_click_returns_to_the_chosen_projection() {
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::{DrawnPoints, ModelingViewportState};
    use viewport::{ProjectState, ViewportEvent};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data_uuid = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mesh = std::sync::Arc::new(rich_mesh(&demo_box()));
    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let mut state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    state.view.camera.set_orthographic(true);
    let feed = |state: &ModelingViewportState, event: iced::Event, at: iced::Point| {
        node.run(
            &ViewportEvent::new(event, bounds, iced::advanced::mouse::Cursor::Available(at)),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    let (from, to) = (
        iced::Point::new(400.0, 400.0),
        iced::Point::new(460.0, 420.0),
    );

    state = feed(
        &state,
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Right,
        )),
        from,
    );
    state = feed(
        &state,
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: to }),
        to,
    );

    assert!(!state.view.camera.is_orthographic());
}

#[test]
fn the_pick_list_of_an_edge_field_offers_the_face_for_its_edges() {
    use modeling_module::topo::name::SubshapeKind;
    use modeling_workspace::viewport::pick_list::{candidates, PickCandidate};
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

    let mesh = rich_mesh(&demo_box());
    let camera = test_camera();
    let ndc = camera
        .view_projection_matrix()
        .project_point3(Vec3::new(0.98, 0.5, 0.3));
    let at = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * test_bounds().width,
        (1.0 - ndc.y) / 2.0 * test_bounds().height,
    );
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Edges,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let under = candidates(&state, &[], &mesh, at, test_bounds());
    assert!(
        matches!(under.first(), Some(PickCandidate::Pick(hit)) if hit.kind == SubshapeKind::Edge),
        "{under:?}"
    );
    assert!(
        under
            .iter()
            .any(|c| matches!(c, PickCandidate::FaceEdges(face, edges)
            if face.kind == SubshapeKind::Face && edges.len() == 4)),
        "the top cap stands for its four edges: {under:?}"
    );
}

#[test]
fn the_pick_list_of_a_path_field_offers_edges_without_their_face() {
    use modeling_module::topo::name::SubshapeKind;
    use modeling_workspace::viewport::pick_list::{candidates, PickCandidate};
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

    let mesh = rich_mesh(&demo_box());
    let camera = test_camera();
    let ndc = camera
        .view_projection_matrix()
        .project_point3(Vec3::new(0.98, 0.5, 0.3));
    let at = iced::Point::new(
        (ndc.x + 1.0) / 2.0 * test_bounds().width,
        (1.0 - ndc.y) / 2.0 * test_bounds().height,
    );
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::CurvesAndEdges,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    let under = candidates(&state, &[], &mesh, at, test_bounds());
    assert!(!under.is_empty());
    assert!(
        (under.iter())
            .all(|c| matches!(c, PickCandidate::Pick(hit) if hit.kind == SubshapeKind::Edge)),
        "{under:?}"
    );
}

#[test]
fn a_dialog_frames_only_once_the_drawn_mesh_is_the_settled_model() {
    use model_mesh::mesh_cache::SharedModel;
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::state::{DrawnPoints, FitIfCovered, ModelingViewportState};
    use viewport::{ProjectState, ViewportEvent};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let data_uuid = *doc.primary_data::<modeling_module::ModelingModule>();
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);

    let mesh = common::drawn(demo_box());
    let points = DrawnPoints {
        points: mesh.mesh.vertices.clone(),
        bounds: None,
        changed: 0..0,
    };
    let state = ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            free_frame: Some(iced::Rectangle::new(
                iced::Point::new(0.5, 0.0),
                iced::Size::new(0.5, 1.0),
            )),
            fit_if_covered: Some(FitIfCovered {
                draft: None,
                covers: vec![iced::Rectangle::new(
                    iced::Point::ORIGIN,
                    iced::Size::new(0.5, 1.0),
                )],
                zoom_out: false,
                pan_first: false,
                zoom_in: false,
                changed: false,
                focus: Vec::new(),
                restore: false,
            }),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let tick = |model: &SharedModel| {
        UpdateStateNode { data_uuid }.run(
            &ViewportEvent::new(
                iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                    position: iced::Point::new(1.0, 1.0),
                }),
                test_bounds(),
                iced::advanced::mouse::Cursor::Available(iced::Point::new(1.0, 1.0)),
            ),
            &state,
            &project_state,
            model,
            &mesh,
            &None,
            &points,
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };

    let newer = SharedModel(std::sync::Arc::new(demo_box()), true);
    assert!(tick(&newer).inbox.fit_if_covered.is_some());
    assert!(tick(&shown(&mesh)).inbox.fit_if_covered.is_none());
}

#[test]
fn a_double_click_on_a_polygon_opens_it_in_a_reopened_sketch() {
    use modeling_module::operation::Operation;
    use modeling_module::session_data::SketchTool;
    use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
    use modeling_workspace::viewport::sketch_mode::{tool_click, Cursor, ToolState};
    use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
    use viewport::{ProjectState, ViewportEvent};

    let mut sketch = Sketch::default();
    let mut tool = ToolState::default();
    for (x, y) in [(0.0, 0.0), (20.0, 0.0)] {
        let cursor = Cursor {
            pos: Point2D::new(x, y),
            px_per_world: 4.0,
        };
        for change in tool_click(SketchTool::Polygon, &mut tool, cursor, &sketch).changes {
            sketch.apply_change(change);
        }
    }
    let (polygon, _) = *sketch.polygons.first().expect("the tool drew a polygon");
    let sketch_id = Uuid::from_u128(78);
    let create = ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        joins_touching: true,
        folder: None,
    });

    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<modeling_module::ModelingModule>();
    let data_uuid = *data;
    data.apply_persistent(create.clone());
    data.apply_session(SessionChange::EnterSketch(sketch_id));
    proj.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(proj.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = ProjectState::new(tracked);
    let mut pd = PersistentData::default();
    pd.apply(create);
    let mesh = common::drawn(pd.build());

    let node = UpdateStateNode { data_uuid };
    let bounds = test_bounds();
    let send = |state: &ModelingViewportState, kind: iced::Event| {
        node.run(
            &ViewportEvent::new(
                kind,
                bounds,
                iced::advanced::mouse::Cursor::Available(state.view.cursor_position),
            ),
            state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &modeling_workspace::viewport::state::DrawnPoints::default(),
            &modeling_workspace::viewport::sketch_overlay::SketchDrawData::default(),
        )
    };
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
        iced::mouse::Button::Left,
    ));
    let moved =
        |p: iced::Point| iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: p });

    // A sketch opened with Edit, or recovered after a relaunch, has no pick field.
    let mut state = ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Off,
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    };
    state = send(&state, moved(iced::Point::new(1.0, 1.0)));
    let side_middle = state
        .view
        .camera
        .world_to_screen([15.0, 8.66, 0.0], bounds)
        .expect("the side is in front of the camera");
    state = send(&state, moved(side_middle));
    for _ in 0..2 {
        state = send(&state, press.clone());
        state = send(&state, release.clone());
    }
    assert_eq!(
        state.outbox.iter().find_map(|request| match request {
            modeling_workspace::viewport::outbox::ViewRequest::OpenShape(shape) => Some(shape),
            _ => None,
        }),
        Some(&OwnedShape::Polygon(polygon))
    );
}

const LIFTED_DATUM: u128 = 300;

/// The demo box with a datum 1 above the XY plane, whose quad reaches past the box.
fn box_under_a_datum() -> Vec<ModelingTransaction> {
    let mut txs = demo_steps(true);
    txs.push(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(LIFTED_DATUM),
        before: None,
        name: "datum".into(),
        operation: ModelingOperation::Datum(modeling_module::operation::datum::DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..Default::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    txs
}

/// Looking down at the datum where it reaches past the box.
fn beside_the_box() -> modeling_workspace::viewport::state::ModelingViewportState {
    modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: Camera {
                pos: Vec3::new(-0.3, -0.3, 5.0),
                ..test_camera()
            },
            ..Default::default()
        }
        .into(),
        ..Default::default()
    }
}

#[test]
fn a_click_on_a_datum_beside_the_body_selects_it() {
    let state = click_center(&box_under_a_datum(), &beside_the_box());
    assert_eq!(
        state.view.selected_datums,
        vec![Uuid::from_u128(LIFTED_DATUM)]
    );
}

#[test]
fn a_second_click_on_a_selected_datum_drops_it() {
    let txs = box_under_a_datum();
    let state = click_center(&txs, &beside_the_box());
    std::thread::sleep(DOUBLE_TAP);
    let state = click_center(&txs, &state);
    assert!(state.view.selected_datums.is_empty());
}

#[test]
fn a_double_click_on_a_datum_opens_its_step() {
    let txs = box_under_a_datum();
    let state = click_center(&txs, &click_center(&txs, &beside_the_box()));
    assert!(state.outbox.iter().any(|request| matches!(
        request,
        modeling_workspace::viewport::outbox::ViewRequest::OpenStep(step)
            if *step == Uuid::from_u128(LIFTED_DATUM)
    )));
}

#[test]
fn a_face_under_a_datum_takes_the_click() {
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&box_under_a_datum(), &state);
    assert!(state.view.selected_datums.is_empty());
    assert_eq!(state.view.selected.len(), 1, "the top cap under the datum");
}

#[test]
fn a_hidden_datum_takes_no_plain_click() {
    let hide = [SessionChange::SetStepVisibility(
        Uuid::from_u128(LIFTED_DATUM),
        Some(false),
    )];
    let state = click_center_in(&box_under_a_datum(), &hide, &beside_the_box());
    assert!(state.view.selected_datums.is_empty());
}

#[test]
fn measure_takes_a_datum_as_a_pick() {
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: modeling_workspace::viewport::state::PickMode::Measure,
            ..(*beside_the_box().inbox).clone()
        }
        .into(),
        ..beside_the_box()
    };
    let state = click_center(&box_under_a_datum(), &state);
    assert_eq!(
        state.view.selected_datums,
        vec![Uuid::from_u128(LIFTED_DATUM)]
    );
}

#[test]
fn the_pick_list_offers_the_datum_over_a_face() {
    use modeling_workspace::viewport::pick_list::{candidates, PickCandidate};
    use modeling_workspace::viewport::state::ModelingViewportState;
    let mut pd = PersistentData::default();
    for tx in box_under_a_datum() {
        pd.apply(tx);
    }
    let mesh = rich_mesh(&pd.build());
    let state = ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let listed = candidates(
        &state,
        &[],
        &mesh,
        iced::Point::new(400.0, 400.0),
        test_bounds(),
    );
    assert!(
        listed.contains(&PickCandidate::Plane(PlaneCandidate::Datum(
            Uuid::from_u128(LIFTED_DATUM)
        ))),
        "{listed:?}"
    );
}

#[test]
fn the_pointer_on_a_datum_beside_the_body_lights_the_datum() {
    let state = click_center(&box_under_a_datum(), &beside_the_box());
    assert_eq!(
        state.view.plane_hover,
        Some(PlaneCandidate::Datum(Uuid::from_u128(LIFTED_DATUM)))
    );
}

#[test]
fn the_pointer_on_a_face_under_a_datum_leaves_the_datum_unlit() {
    let state = modeling_workspace::viewport::state::ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            camera: test_camera(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let state = click_center(&box_under_a_datum(), &state);
    assert_eq!(state.view.plane_hover, None);
}
