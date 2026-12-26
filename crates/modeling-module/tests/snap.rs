use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use nalgebra::{Isometry3, Point3, UnitQuaternion, Vector3};
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, ball, cube, rect_sketch};

fn reference(model: &BuiltModel, sub: &Shape) -> TopoRef {
    TopoRef {
        name: model.names.name_of(sub).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(sub),
        adjacency: vec![],
    }
}

fn near(p: &occara::geom::Point, at: [f64; 3]) -> bool {
    (Point3::new(p.x(), p.y(), p.z()) - Point3::from(at)).norm() < 1e-9
}

fn face_at(model: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let face = model
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| near(&f.as_face().unwrap().centroid().unwrap(), center))
        .expect("the model has a face there");
    reference(model, &face)
}

fn edge_at(model: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let edge = model
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| near(&e.as_edge().unwrap().centroid().unwrap(), center))
        .expect("the model has an edge there");
    reference(model, &edge)
}

fn vertex_at(model: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let vertex = model
        .shape
        .vertices()
        .map(|v| Shape::from_vertex(&v))
        .find(|v| near(&v.as_vertex().unwrap().point(), at))
        .expect("the model has a vertex there");
    reference(model, &vertex)
}

/// The unit cube's top face with two holes at `centers`.
fn drilled_top(centers: Vec<Point2D>) -> (BuiltModel, TopoRef) {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let top = face_at(&pd.build(), [0.5, 0.5, 1.0]);
    add(
        &mut pd,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers,
            kind: HoleKind::Simple { diameter: 0.2 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    (pd.build(), top)
}

#[test]
fn a_face_center_stays_when_its_holes_move() {
    let holes = |x| vec![Point2D::new(0.2, 0.2), Point2D::new(x, 0.3)];
    for x in [0.7, 0.8] {
        let (model, top) = drilled_top(holes(x));
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        let area = model
            .names
            .resolve_single(&top)
            .unwrap()
            .as_face()
            .unwrap()
            .area();
        assert!(area.unwrap() < 0.95, "the holes go through the top face");
        let frame = frame_at(
            &model.names,
            &model.shape,
            &SnapGeometry::FaceCenter(top),
            None,
            FaceNormal::Outward,
        )
        .unwrap();
        let origin = frame.translation.vector;
        assert!(
            (origin - Vector3::new(0.5, 0.5, 1.0)).norm() < 1e-9,
            "{origin:?}"
        );
    }
}

#[test]
fn a_face_center_leaves_the_model_it_reads_unchanged() {
    let (model, _) = drilled_top(vec![Point2D::new(0.2, 0.2)]);
    let saved = model.shape.write_binary().unwrap();
    for face in model.shape.faces() {
        let _ = modeling_module::snap::face_center(&face);
    }
    assert!(
        model.shape.write_binary().unwrap() == saved,
        "the shown and cached model shares its edges with every reader"
    );
}

/// A block 1 high on a rectangle sketched from `min` to `max`, its first line from `min` along X.
fn block_from(min: (f64, f64), max: (f64, f64)) -> BuiltModel {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, min, max);
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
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
    pd.build()
}

#[test]
fn a_vertex_snap_follows_its_vertex_when_the_edge_turns_around() {
    let forward = block_from((0.0, 0.0), (1.0, 1.0));
    let mirrored = block_from((1.0, 0.0), (0.0, 1.0));
    let edge = edge_at(&forward, [0.5, 0.0, 0.0]);
    let snap = SnapGeometry::Vertex {
        vertex: Box::new(vertex_at(&forward, [0.0, 0.0, 0.0])),
        edge: edge.clone(),
    };
    let on = face_at(&forward, [0.5, 0.0, 0.5]);
    for (model, at) in [(forward, [0.0, 0.0, 0.0]), (mirrored, [1.0, 0.0, 0.0])] {
        let (first, _) = model
            .names
            .resolve_single(&edge)
            .unwrap()
            .as_edge()
            .unwrap()
            .endpoints()
            .unwrap();
        assert!(
            near(&first.point(), [0.0, 0.0, 0.0]),
            "the edge runs along +X"
        );
        let frame = frame_at(
            &model.names,
            &model.shape,
            &snap,
            Some(&on),
            FaceNormal::Outward,
        )
        .unwrap();
        let origin = frame.translation.vector;
        assert!((origin - Vector3::from(at)).norm() < 1e-9, "{origin:?}");
    }
}

#[test]
fn an_edge_snap_on_a_face_away_from_its_edge_fails() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let model = pd.build();
    let snap = SnapGeometry::EdgeMidpoint(edge_at(&model, [0.5, 0.0, 1.0]));
    let back = face_at(&model, [0.5, 1.0, 0.5]);
    assert_eq!(
        frame_at(
            &model.names,
            &model.shape,
            &snap,
            Some(&back),
            FaceNormal::Outward
        ),
        Err(SnapError::NotTouching)
    );
}

#[test]
fn an_edge_snap_points_into_a_narrow_face() {
    let model = block_from((0.0, 0.0), (100.0, 0.05));
    let snap = SnapGeometry::EdgeMidpoint(edge_at(&model, [50.0, 0.0, 1.0]));
    let top = face_at(&model, [50.0, 0.025, 1.0]);
    let frame = frame_at(
        &model.names,
        &model.shape,
        &snap,
        Some(&top),
        FaceNormal::Outward,
    )
    .unwrap();
    assert!(
        (frame * Vector3::x() - Vector3::y()).norm() < 1e-9,
        "{frame:?}"
    );
    assert!(
        (frame * Vector3::z() - Vector3::z()).norm() < 1e-9,
        "{frame:?}"
    );
}

#[test]
fn a_vertex_snap_on_an_arc_points_across_the_arc_into_its_face() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    add(
        &mut pd,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(1.0, 0.5)],
            kind: HoleKind::Simple { diameter: 0.4 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let model = pd.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let arc = model
        .shape
        .edges()
        .find(|e| {
            e.circle_axis()
                .is_some_and(|axis| (axis.location().z() - 1.0).abs() < 1e-9)
        })
        .expect("the hole cuts an arc into the top face");
    let snap = SnapGeometry::Vertex {
        vertex: Box::new(vertex_at(&model, [1.0, 0.3, 1.0])),
        edge: reference(&model, &Shape::from_edge(&arc)),
    };
    let top = model
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let face = f.as_face().unwrap();
            face.surface().as_plane().is_some() && (face.centroid().unwrap().z() - 1.0).abs() < 1e-9
        })
        .expect("the model has a top face");
    let on = reference(&model, &top);
    let frame = frame_at(
        &model.names,
        &model.shape,
        &snap,
        Some(&on),
        FaceNormal::Outward,
    )
    .unwrap();
    let origin = frame.translation.vector;
    assert!(
        (origin - Vector3::new(1.0, 0.3, 1.0)).norm() < 1e-9,
        "{origin:?}"
    );
    assert!(
        (frame * Vector3::z() - Vector3::z()).norm() < 1e-9,
        "{frame:?}"
    );
    assert!(
        (frame * Vector3::x() + Vector3::y()).norm() < 1e-9,
        "{frame:?}"
    );
}

/// The end of `model`'s cylinder of `radius` at its rim at height `z`.
fn cylinder_end(model: &BuiltModel, radius: f64, z: f64) -> SnapGeometry {
    let face = model
        .shape
        .faces()
        .find(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - radius).abs() < 1e-9)
        })
        .expect("the model has a cylinder of that radius");
    let rim = face
        .edges()
        .find(|e| {
            e.circle_axis()
                .is_some_and(|axis| (axis.location().z() - z).abs() < 1e-9)
        })
        .expect("the cylinder has a rim at that height");
    SnapGeometry::CylinderEnd {
        face: Box::new(reference(model, &Shape::from_face(&face))),
        rim: reference(model, &Shape::from_edge(&rim)),
    }
}

#[test]
fn a_cylinder_end_points_out_of_the_material_or_along_the_axis() {
    let mut blind = PersistentData::default();
    cube(&mut blind, 0.0, 1);
    add(
        &mut blind,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Simple { diameter: 0.4 },
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let blind = blind.build();
    let mut pin = PersistentData::default();
    add(
        &mut pin,
        1,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(
                Uuid::from_u128(100),
                SketchPoint {
                    pos: Point2D::new(0.5, 0.5),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(101),
                SketchEntity::Circle {
                    center: Uuid::from_u128(100),
                    radius: 0.5,
                },
            )],
            ..Sketch::default()
        }),
    );
    add(
        &mut pin,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 3.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let bottom = edge_at(&pin.build(), [0.5, 0.5, 0.0]);
    add(
        &mut pin,
        3,
        ModelingOperation::Chamfer(Chamfer::new(0.1, ChamferTarget::Edges(vec![bottom]))),
    );
    let pin = pin.build();
    for (model, radius, z, origin, out) in [
        (&blind, 0.2, 0.0, [0.5, 0.5, 0.0], -Vector3::z()),
        (&blind, 0.2, 0.5, [0.5, 0.5, 0.5], -Vector3::z()),
        (&pin, 0.5, 0.1, [0.5, 0.5, 0.1], -Vector3::z()),
        (&pin, 0.5, 3.0, [0.5, 0.5, 3.0], Vector3::z()),
    ] {
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        let end = cylinder_end(model, radius, z);
        let frame = frame_at(&model.names, &model.shape, &end, None, FaceNormal::Outward).unwrap();
        let at = frame.translation.vector;
        assert!((at - Vector3::from(origin)).norm() < 1e-9, "{at:?}");
        assert!((frame * Vector3::z() - out).norm() < 1e-9, "{frame:?}");
    }
}

/// The center of `model`'s only spherical face.
fn sphere_center(model: &BuiltModel) -> SnapGeometry {
    let mut faces = model.shape.faces().filter(|f| f.sphere_axes().is_some());
    let face = faces.next().expect("the model has a spherical face");
    assert!(faces.next().is_none(), "the model has one spherical face");
    SnapGeometry::SphereCenter(reference(model, &Shape::from_face(&face)))
}

fn sphere_frame(model: &BuiltModel) -> Isometry3<f64> {
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let at = sphere_center(model);
    frame_at(&model.names, &model.shape, &at, None, FaceNormal::Outward).unwrap()
}

#[test]
fn a_sphere_center_turns_with_its_body_and_never_flips() {
    let lying = || {
        let mut pd = PersistentData::default();
        ball(&mut pd, 1, Plane::XY, (3.0, 1.0), 2.0, ExtrudeMode::Add);
        pd
    };
    let still = sphere_frame(&lying().build());
    assert!((still.translation.vector - Vector3::new(3.0, 1.0, 0.0)).norm() < 1e-9);
    assert!((still * Vector3::z() - Vector3::y()).norm() < 1e-9);
    // Across the horizontal and upside down, where an axis turned to one side of the part flips.
    for rotation_deg in [
        [0.1, 0.0, 0.0],
        [-0.1, 0.0, 0.0],
        [180.0, 0.0, 0.0],
        [30.0, 40.0, 50.0],
    ] {
        let mut pd = lying();
        let body = pd.build().bodies[0].id.clone();
        add(
            &mut pd,
            3,
            ModelingOperation::Move(MoveBody {
                body: Some(body),
                pivot: [0.0; 3],
                placement: Placement {
                    translation: [0.0; 3],
                    rotation_deg,
                },
                align: None,
            }),
        );
        let [x, y, z] = rotation_deg.map(f64::to_radians);
        let turn = UnitQuaternion::from_euler_angles(x, y, z);
        let expected = turn * still;
        let moved = sphere_frame(&pd.build());
        assert!(
            (moved.to_homogeneous() - expected.to_homogeneous()).norm() < 1e-9,
            "{rotation_deg:?}: {moved:?} != {expected:?}"
        );
    }
}

#[test]
fn a_socket_and_a_ball_of_any_size_point_opposite_ways() {
    let frame = |mode, radius| {
        let mut pd = PersistentData::default();
        cube(&mut pd, 0.0, 1);
        ball(&mut pd, 3, Plane::XZ, (0.5, 0.9), radius, mode);
        sphere_frame(&pd.build())
    };
    for radius in [0.3, 0.31] {
        for (mode, z) in [
            (ExtrudeMode::Add, Vector3::z()),
            (ExtrudeMode::Subtract, -Vector3::z()),
        ] {
            let frame = frame(mode, radius);
            let at = frame.translation.vector;
            assert!((at - Vector3::new(0.5, 0.0, 0.9)).norm() < 1e-9, "{at:?}");
            assert!((frame * Vector3::z() - z).norm() < 1e-9, "{frame:?}");
            assert!(
                (frame * Vector3::x() - Vector3::x()).norm() < 1e-9,
                "{frame:?}"
            );
        }
    }
}

/// The frames of the sphere centers of `model`, one for each spherical face.
fn sphere_frames(model: &BuiltModel) -> Vec<Isometry3<f64>> {
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let faces = model.shape.faces().filter(|f| f.sphere_axes().is_some());
    faces
        .map(|face| {
            let at = SnapGeometry::SphereCenter(reference(model, &Shape::from_face(&face)));
            frame_at(&model.names, &model.shape, &at, None, FaceNormal::Outward).unwrap()
        })
        .collect()
}

#[test]
fn a_sphere_drawn_left_of_its_line_points_down() {
    for (mode, z) in [
        (ExtrudeMode::Add, -Vector3::z()),
        (ExtrudeMode::Subtract, Vector3::z()),
    ] {
        let mut pd = PersistentData::default();
        cube(&mut pd, 0.0, 1);
        ball(&mut pd, 3, Plane::XZ, (0.5, 0.9), -0.3, mode);
        let frame = sphere_frame(&pd.build());
        assert!((frame * Vector3::z() - z).norm() < 1e-9, "{frame:?}");
    }
}

/// A mirror image is left handed, so its frame must not read the ball as a socket.
#[test]
fn a_mirrored_ball_and_socket_point_as_the_mirror_shows_them() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        let mut pd = PersistentData::default();
        cube(&mut pd, 0.0, 1);
        ball(&mut pd, 3, Plane::XZ, (0.5, 0.7), 0.2, mode);
        let own = sphere_frame(&pd.build());
        let body = pd.build().bodies[0].id.clone();
        add(
            &mut pd,
            5,
            ModelingOperation::Pattern(Pattern::Mirror {
                source: PatternSource::Bodies {
                    bodies: vec![body],
                    new_body: true,
                },
                plane: SketchPlane::World(Plane::XY),
            }),
        );
        let frames = sphere_frames(&pd.build());
        assert_eq!(frames.len(), 2);
        let mirrored = |v: Vector3<f64>| Vector3::new(v.x, v.y, -v.z);
        let copy = frames
            .iter()
            .find(|f| (f.translation.vector - mirrored(own.translation.vector)).norm() < 1e-9)
            .expect("the copy has its center below");
        for axis in [Vector3::z(), Vector3::x()] {
            let expected = mirrored(own * axis);
            assert!((copy * axis - expected).norm() < 1e-9, "{mode:?}: {copy:?}");
        }
    }
}

#[test]
fn a_cut_into_a_ball_leaves_its_frame() {
    let mut pd = PersistentData::default();
    ball(&mut pd, 1, Plane::XZ, (0.0, 0.0), 2.0, ExtrudeMode::Add);
    let whole = sphere_frame(&pd.build());
    // A slab through the middle, so the ball falls into two caps, one of them two faces along the
    // seam of the sphere.
    let slab = rect_sketch(SketchPlane::World(Plane::XY), 900, (-0.5, -3.0), (0.5, 3.0));
    add(&mut pd, 3, ModelingOperation::Sketch(slab));
    add(
        &mut pd,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::Symmetric { depth: 6.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    let caps = sphere_frames(&pd.build());
    assert_eq!(caps.len(), 3, "{caps:?}");
    for cap in caps {
        assert!(
            (cap.to_homogeneous() - whole.to_homogeneous()).norm() < 1e-9,
            "{cap:?} != {whole:?}"
        );
    }
}

#[test]
fn a_sphere_center_needs_a_spherical_face() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let model = pd.build();
    let at = SnapGeometry::SphereCenter(face_at(&model, [0.5, 0.5, 1.0]));
    assert_eq!(
        frame_at(&model.names, &model.shape, &at, None, FaceNormal::Outward),
        Err(SnapError::NotSpherical)
    );
}
