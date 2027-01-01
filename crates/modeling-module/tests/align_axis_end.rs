//! The end the axis of a round face points to in an Align, however its wall was made
//! (`docs/specs/align.md`).
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip};
use modeling_module::operation::move_body::{Align, AlignPick, AlignTo, MoveBody};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::{FaceNormal, SnapGeometry};
use modeling_module::step_error::{MoveError, WalkError};
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use nalgebra::{Point3, Vector3};
use occara::shape::{Face, Shape};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const PLATE: u128 = 2;
const HOLE: u128 = 4;
const BLOCK: u128 = 8;
const ALIGN: u128 = 90;
/// The radius of every hole and pin.
const RADIUS: f64 = 2.0;

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

const fn deep(depth: f64) -> ExtrudeExtent {
    ExtrudeExtent::Blind { depth }
}

fn circle(radius: f64, plane: SketchPlane, id: u128) -> ModelingOperation {
    let center = Uuid::from_u128(id);
    ModelingOperation::Sketch(Sketch {
        plane,
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(id + 1),
            SketchEntity::Circle { center, radius },
        )],
        ..Sketch::default()
    })
}

fn rect(data: &mut PersistentData, id: u128, plane: Plane, from: (f64, f64), to: (f64, f64)) {
    let sketch = rect_sketch(SketchPlane::World(plane), id * 100, from, to);
    add(data, id, ModelingOperation::Sketch(sketch));
}

/// A plate 20 x 20 and 8 high with its middle on the Z axis.
fn plate() -> PersistentData {
    let mut data = PersistentData::default();
    rect(&mut data, 1, Plane::XY, (-10.0, -10.0), (10.0, 10.0));
    add(&mut data, PLATE, extrude(1, deep(8.0), ExtrudeMode::Add));
    data
}

fn reference(model: &BuiltModel, face: &Face) -> TopoRef {
    model
        .names
        .reference(&Shape::from_face(face), &model.shape)
        .expect("the face has a name")
}

/// The largest flat face of `model` that looks along `looks`.
fn flat(model: &BuiltModel, looks: Vector3<f64>) -> TopoRef {
    let face = model
        .shape
        .faces()
        .filter(|f| {
            FaceNormal::Outward
                .of(f)
                .is_some_and(|n| (n - looks).norm() < 1e-6)
        })
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .expect("the model has a face looking there");
    reference(model, &face)
}

fn walls(model: &BuiltModel) -> Vec<Face> {
    model
        .shape
        .faces()
        .filter(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - RADIUS).abs() < 1e-9)
        })
        .collect()
}

fn axis_pick(model: &BuiltModel, wall: &Face) -> AlignPick {
    let at = SnapGeometry::CylinderAxis(reference(model, wall));
    AlignPick::new(at, None, &model.names, &model.shape)
}

/// The axis of the only wall of [`RADIUS`], picked on `model`.
fn axis(model: &BuiltModel) -> AlignPick {
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let walls = walls(model);
    assert_eq!(walls.len(), 1);
    axis_pick(model, &walls[0])
}

fn looks(model: &BuiltModel, pick: &AlignPick) -> Vector3<f64> {
    pick.frame(&model.names, &model.shape).unwrap() * Vector3::z()
}

fn on(face: &TopoRef) -> SketchPlane {
    SketchPlane::Face {
        reference: Box::new(face.clone()),
        frame_hint: PlaneFrame {
            oriented: true,
            ..PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0])
        },
    }
}

/// The hole through the middle of the plate cut in nine ways, one of them blind.
fn cuts() -> Vec<(&'static str, PersistentData)> {
    let base = plate();
    let model = base.build();
    let (top, bottom) = (flat(&model, Vector3::z()), flat(&model, -Vector3::z()));
    let to_bottom = ExtrudeExtent::UpToFace(Box::new(bottom.clone()));
    [
        ("Distance -8", &top, deep(-8.0)),
        ("All", &top, ExtrudeExtent::ThroughAll),
        ("Distance -9", &top, deep(-9.0)),
        ("To next", &top, ExtrudeExtent::UpToNext),
        ("To face", &top, to_bottom),
        ("Symmetric", &top, ExtrudeExtent::Symmetric { depth: 16.0 }),
        ("Distance -4", &top, deep(-4.0)),
        ("from below -8", &bottom, deep(-8.0)),
        ("from below All", &bottom, ExtrudeExtent::ThroughAll),
    ]
    .into_iter()
    .map(|(name, plane, extent)| {
        let mut data = base.clone();
        add(&mut data, 3, circle(RADIUS, on(plane), 300));
        add(&mut data, HOLE, extrude(3, extent, ExtrudeMode::Subtract));
        (name, data)
    })
    .collect()
}

/// The same hole drilled in six ways. The one without a drill is as older files hold it.
fn drillings() -> Vec<(&'static str, PersistentData)> {
    let base = plate();
    let model = base.build();
    let (top, bottom) = (flat(&model, Vector3::z()), flat(&model, -Vector3::z()));
    let drill = Some(Drill {
        tip: HoleTip::Flat,
        flipped: false,
        oriented: true,
        both_ways: false,
    });
    let all = ExtrudeExtent::ThroughAll;
    let simple = HoleKind::Simple {
        diameter: 2.0 * RADIUS,
    };
    let counterbore = HoleKind::Counterbore {
        diameter: 2.0 * RADIUS,
        bore_diameter: 7.0,
        bore_depth: 2.0,
    };
    [
        ("All", &top, all.clone(), drill, simple),
        ("from below", &bottom, all.clone(), drill, simple),
        ("older file", &top, all.clone(), None, simple),
        ("Distance 4", &top, deep(4.0), drill, simple),
        ("Distance 8", &top, deep(8.0), drill, simple),
        ("counterbore", &top, all, drill, counterbore),
    ]
    .into_iter()
    .map(|(name, plane, extent, drill, kind)| {
        let mut data = base.clone();
        let hole = Hole {
            plane: on(plane),
            centers: vec![Point2D::new(0.0, 0.0)],
            kind,
            extent,
            points: None,
            references: Vec::new(),
            drill,
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        };
        add(&mut data, HOLE, ModelingOperation::Hole(hole));
        (name, data)
    })
    .collect()
}

#[test]
fn an_axis_keeps_its_end_however_the_hole_is_made() {
    for ways in [cuts(), drillings()] {
        let built: Vec<_> = ways.iter().map(|(name, d)| (*name, d.build())).collect();
        for (made, model) in &built {
            let picked = axis(model);
            let end = picked.toward.clone().expect("the wall has an end");
            assert_eq!(end.name.step, Uuid::from_u128(PLATE), "{made}");
            for (face, up) in [
                (*end.clone(), looks(model, &picked).z),
                (flat(model, Vector3::z()), 1.0),
                (flat(model, -Vector3::z()), -1.0),
            ] {
                let stored = AlignPick {
                    toward: Some(Box::new(face.clone())),
                    ..picked.clone()
                };
                for (now, model) in &built {
                    let names = &model.names;
                    let z = looks(model, &stored).z;
                    assert!((z - up).abs() < 1e-9, "{made}, then {now}: {z} not {up}");
                    assert!(!stored.lost_end(names, &model.shape), "{made}, then {now}");
                    assert!(!names.repaired_by_neighbors(&face), "{made}, then {now}");
                    assert!(!names.found_by_fingerprint(&face), "{made}, then {now}");
                }
            }
        }
    }
}

/// `data` with a block beside the plate and an Align after both.
fn with_align(data: &PersistentData, align: impl FnOnce(&BuiltModel) -> MoveBody) -> BuiltModel {
    let mut data = beside_block(data);
    let model = data.build();
    add(&mut data, ALIGN, ModelingOperation::Move(align(&model)));
    data.build()
}

fn beside_block(data: &PersistentData) -> PersistentData {
    let mut data = data.clone();
    rect(&mut data, 7, Plane::XY, (30.0, 0.0), (33.0, 5.0));
    add(&mut data, BLOCK, extrude(7, deep(9.0), ExtrudeMode::Add));
    data
}

/// The faces of `step` on `model` that look along Z, as references to its first or last cap.
fn cap(model: &BuiltModel, step: u128, up: f64) -> TopoRef {
    let face = model
        .shape
        .faces()
        .find(|f| {
            FaceNormal::Outward.of(f).is_some_and(|n| n.z * up > 0.9999)
                && reference(model, f).name.step == Uuid::from_u128(step)
        })
        .expect("the step made a face looking there");
    reference(model, &face)
}

fn normal(model: &BuiltModel, face: &TopoRef) -> Vector3<f64> {
    let named = model.names.resolve_single(face).unwrap();
    let face = model
        .shape
        .faces()
        .find(|f| Shape::from_face(f).is_same(named))
        .unwrap();
    FaceNormal::Outward.of(&face).unwrap()
}

#[test]
fn a_body_stays_on_its_side_when_the_hole_is_made_another_way() {
    for ways in [cuts(), drillings()] {
        let first = beside_block(&ways[0].1).build();
        let hole = axis_of(&first);
        let (block_top, plate_top) = (cap(&first, BLOCK, 1.0), cap(&first, PLATE, 1.0));
        let of = |face: &TopoRef| {
            let pick = AlignPick::new(
                SnapGeometry::FaceCenter(face.clone()),
                None,
                &first.names,
                &first.shape,
            );
            let body = first.body_of_align_pick(&pick).unwrap().id.clone();
            (pick, body)
        };
        let ((from_block, block), (_, plate)) = (of(&block_top), of(&plate_top));
        for flip in [false, true] {
            let mut sides = Vec::new();
            for (name, data) in &ways {
                let onto_hole = with_align(data, |_| {
                    aligned(
                        &block,
                        &from_block,
                        AlignTo::Snap(Box::new(hole.clone())),
                        flip,
                    )
                });
                let from_hole = with_align(data, |_| {
                    let to = AlignTo::Plane(SketchPlane::World(Plane::XZ));
                    aligned(&plate, &hole, to, flip)
                });
                for model in [&onto_hole, &from_hole] {
                    assert!(model.errors.is_empty(), "{name}: {:?}", model.errors);
                    assert!(model.warnings.is_empty(), "{name}: {:?}", model.warnings);
                }
                let side = (
                    normal(&onto_hole, &block_top).z,
                    normal(&from_hole, &plate_top).y,
                );
                assert!(
                    side.0.abs() > 1.0 - 1e-9 && side.1.abs() > 1.0 - 1e-9,
                    "{name}"
                );
                sides.push((side.0.signum(), side.1.signum()));
            }
            assert!(
                sides.iter().all(|s| *s == sides[0]),
                "flip {flip}: {sides:?}"
            );
        }
    }
}

fn axis_of(model: &BuiltModel) -> AlignPick {
    let wall = &walls(model)[0];
    axis_pick(model, wall)
}

fn aligned(
    body: &modeling_module::body::BodyId,
    from: &AlignPick,
    to: AlignTo,
    flip: bool,
) -> MoveBody {
    MoveBody {
        body: Some(body.clone()),
        align: Some(Box::new(Align {
            from: Some(from.clone()),
            to: Some(to),
            flip,
            offset: 0.0,
        })),
        ..MoveBody::default()
    }
}

#[test]
fn the_pieces_of_a_split_wall_keep_the_end() {
    let (_, mut data) = cuts().swap_remove(1);
    let hole = axis(&data.build());
    let up = looks(&data.build(), &hole).z;
    rect(&mut data, 5, Plane::XZ, (-5.0, 3.0), (5.0, 5.0));
    let groove = extrude(
        5,
        ExtrudeExtent::Symmetric { depth: 24.0 },
        ExtrudeMode::Subtract,
    );
    add(&mut data, 6, groove);
    let model = data.build();
    let pieces = walls(&model);
    assert_eq!(pieces.len(), 2);
    for piece in &pieces {
        let stored = AlignPick {
            at: SnapGeometry::CylinderAxis(reference(&model, piece)),
            ..hole.clone()
        };
        assert!((looks(&model, &stored).z - up).abs() < 1e-9);
        assert!(!stored.lost_end(&model.names, &model.shape));
        let picked = axis_pick(&model, piece);
        assert_eq!(picked.toward.unwrap().name.step, Uuid::from_u128(PLATE));
    }
}

#[test]
fn a_hole_across_a_round_bar_points_to_a_rim_since_one_face_lies_across_both() {
    let bar = |extent: ExtrudeExtent, turned: f64| {
        let mut data = PersistentData::default();
        add(
            &mut data,
            1,
            circle(6.0, SketchPlane::World(Plane::XZ), 100),
        );
        let long = ExtrudeExtent::Symmetric { depth: 40.0 };
        add(&mut data, PLATE, extrude(1, long, ExtrudeMode::Add));
        add(
            &mut data,
            3,
            circle(RADIUS, SketchPlane::World(Plane::XY), 300),
        );
        add(&mut data, HOLE, extrude(3, extent, ExtrudeMode::Subtract));
        let mut model = data.build();
        if turned != 0.0 {
            let body = model.bodies[0].id.clone();
            let mut turn = MoveBody {
                body: Some(body),
                ..MoveBody::default()
            };
            turn.placement.rotation_deg = [0.0, turned, 0.0];
            add(&mut data, 5, ModelingOperation::Move(turn));
            model = data.build();
        }
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        model
    };
    let first = bar(deep(20.0), 0.0);
    // From the middle the hole leaves the bar on one side only.
    assert_eq!(axis(&first).toward.unwrap().name.kind, SubshapeKind::Face);
    let through = bar(ExtrudeExtent::ThroughAll, 0.0);
    let picked = axis(&through);
    assert_eq!(
        picked.toward.as_ref().unwrap().name.kind,
        SubshapeKind::Edge
    );
    let up = looks(&through, &picked).z;
    let symmetric = bar(ExtrudeExtent::Symmetric { depth: 30.0 }, 0.0);
    assert!((looks(&symmetric, &picked).z - up).abs() < 1e-9);
    for (degrees, half) in [
        (89.9_f64, false),
        (90.1, false),
        (179.0, false),
        (180.0, true),
        (250.0, false),
    ] {
        let model = bar(ExtrudeExtent::ThroughAll, degrees);
        let end = picked.toward.as_ref().unwrap();
        let swapped = model.names.found_by_fingerprint(end);
        // Half a turn puts each rim where the other was, which is a repair with its warning.
        assert_eq!(swapped, half, "{degrees}");
        if !swapped {
            let turned = degrees.to_radians();
            let expected = Vector3::new(turned.sin(), 0.0, turned.cos()) * up;
            let z = looks(&model, &picked);
            assert!((z - expected).norm() < 1e-9, "{degrees}: {z:?}");
        }
    }
}

/// A pin drawn on the plate's top.
fn boss(depth: f64) -> PersistentData {
    let mut data = plate();
    let top = flat(&data.build(), Vector3::z());
    add(&mut data, 3, circle(RADIUS, on(&top), 300));
    add(&mut data, HOLE, extrude(3, deep(depth), ExtrudeMode::Add));
    data
}

#[test]
fn a_pin_keeps_its_foot_and_a_free_one_the_cap_it_was_picked_toward() {
    let picked = axis(&boss(10.0).build());
    let end = picked.toward.as_ref().unwrap();
    assert_eq!(end.name.step, Uuid::from_u128(PLATE));
    for height in [3.0, 50.0] {
        assert!((looks(&boss(height).build(), &picked) + Vector3::z()).norm() < 1e-9);
    }

    let pin = |extent: ExtrudeExtent| {
        let mut data = PersistentData::default();
        add(
            &mut data,
            3,
            circle(RADIUS, SketchPlane::World(Plane::XY), 300),
        );
        add(&mut data, HOLE, extrude(3, extent, ExtrudeMode::Add));
        data.build()
    };
    let first = pin(deep(8.0));
    let picked = axis(&first);
    let end = picked.toward.clone().unwrap();
    for extent in [
        deep(-8.0),
        deep(30.0),
        ExtrudeExtent::Symmetric { depth: 8.0 },
        ExtrudeExtent::TwoSides {
            start: 1.0,
            end: 9.0,
        },
    ] {
        let model = pin(extent.clone());
        assert!(
            (looks(&model, &picked) - normal(&model, &end)).norm() < 1e-9,
            "{extent:?}"
        );
    }
}

#[test]
fn a_wall_merged_of_two_pins_keeps_the_end_when_the_first_is_drawn_the_other_way() {
    // The first drawn pin gives the merged wall its surface and its name.
    let stack = |from: f64, depth: f64| {
        let mut data = plate();
        let first = SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: from,
        };
        add(&mut data, 5, circle(RADIUS, first, 500));
        add(&mut data, 6, extrude(5, deep(depth), ExtrudeMode::Add));
        let top = flat(&plate().build(), Vector3::z());
        add(&mut data, 3, circle(RADIUS, on(&top), 300));
        add(&mut data, HOLE, extrude(3, deep(10.0), ExtrudeMode::Add));
        data.build()
    };
    let picked = axis(&stack(8.0, 4.0));
    let turned = stack(12.0, -4.0);
    assert!(turned.errors.is_empty(), "{:?}", turned.errors);
    assert!((looks(&turned, &picked) + Vector3::z()).norm() < 1e-9);
}

#[test]
fn the_bore_of_a_cup_points_out_of_its_opening() {
    for up in [1.0, -1.0] {
        let corners = [
            (0.0, 0.0),
            (6.0, 0.0),
            (6.0, 10.0),
            (RADIUS, 10.0),
            (RADIUS, 3.0),
            (0.0, 3.0),
        ];
        let id = |i: usize| Uuid::from_u128(100 + (i % corners.len()) as u128);
        let point = |(x, y): (f64, f64)| SketchPoint {
            pos: Point2D::new(x, y * up),
            fixed: false,
        };
        let line = |i: usize| SketchEntity::Line {
            start: id(i),
            end: id(i + 1),
        };
        let count = corners.len();
        let half = Sketch {
            plane: SketchPlane::World(Plane::XZ),
            points: (0..count).map(|i| (id(i), point(corners[i]))).collect(),
            entities: (0..count)
                .map(|i| (Uuid::from_u128(200 + i as u128), line(i)))
                .collect(),
            ..Sketch::default()
        };
        let mut data = PersistentData::default();
        add(&mut data, 1, ModelingOperation::Sketch(half));
        let turn = Revolve {
            sketch_id: Uuid::from_u128(1),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        };
        add(&mut data, PLATE, ModelingOperation::Revolve(turn));
        let cup = data.build();
        assert!((looks(&cup, &axis(&cup)).z - up).abs() < 1e-9, "{up}");
    }
}

#[test]
fn a_lost_end_leaves_the_direction_of_the_kernel_and_says_so() {
    let (_, data) = cuts().swap_remove(0);
    let first = beside_block(&data).build();
    let mut hole = axis_of(&first);
    let wall = &walls(&first)[0];
    let (x, y, z) = wall.revolution_axis().unwrap().direction().get_components();
    // A face of a step that is suppressed or gone is never repaired.
    let end = hole.toward.as_mut().unwrap();
    end.name.step = Uuid::from_u128(77);
    end.adjacency.clear();
    end.fingerprint.centroid = [900.0; 3];
    assert!(hole.lost_end(&first.names, &first.shape));
    assert_eq!(looks(&first, &hole), Vector3::new(x, y, z));

    let top = cap(&first, BLOCK, 1.0);
    let at = SnapGeometry::FaceCenter(top);
    let from = AlignPick::new(at, None, &first.names, &first.shape);
    let block = first.body_of_align_pick(&from).unwrap().id.clone();
    let plate = first.body_of_align_pick(&hole).unwrap().id.clone();
    let onto_hole = aligned(&block, &from, AlignTo::Snap(Box::new(hole.clone())), false);
    let ground = AlignTo::Plane(SketchPlane::World(Plane::XY));
    let from_hole = aligned(&plate, &hole, ground, false);
    for (step, again) in [
        (onto_hole, MoveError::MissingTo),
        (from_hole, MoveError::MissingFrom),
    ] {
        let after = with_align(&data, |_| step);
        assert!(after.errors.is_empty(), "{:?}", after.errors);
        let [warning] = after.warnings.as_slice() else {
            panic!("{:?}", after.warnings);
        };
        assert_eq!(warning.step, Uuid::from_u128(ALIGN));
        assert_eq!(
            warning.message,
            "The end a picked axis points to is gone, check which way it looks."
        );
        assert_eq!(warning.pick_again, Some(WalkError::Move(again)));
    }
}

#[test]
fn a_pick_saves_its_end_only_for_an_axis() {
    let model = cuts().swap_remove(1).1.build();
    let hole = axis(&model);
    let saved = serde_json::to_string(&hole).unwrap();
    assert!(saved.contains("\"toward\":{"));
    assert_eq!(serde_json::from_str::<AlignPick>(&saved).unwrap(), hole);
    let top = SnapGeometry::FaceCenter(flat(&model, Vector3::z()));
    let top = AlignPick::new(top, None, &model.names, &model.shape);
    let saved = serde_json::to_string(&top).unwrap();
    assert!(!saved.contains("toward"), "{saved}");
    let middle = hole.frame(&model.names, &model.shape).unwrap() * Point3::origin();
    assert!((middle - Point3::new(0.0, 0.0, 4.0)).norm() < 1e-9);
}
