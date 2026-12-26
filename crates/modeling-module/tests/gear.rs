//! The Gear step: where it sits, its solid, its names and its failures.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::gear_tooth::{GearTooth, OutlineCurve};
use modeling_module::number::Number;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::gear::{Gear, GearCenter, GearChange};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::snap::FaceNormal;
use modeling_module::step_error::{
    ChamferError, GearError, ProfileError, ProfileFeature, WalkError,
};
use modeling_module::topo::name::{CapSide, GearFace, NameTag, TopoRef};
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const GEAR: u128 = 300;
const SECOND: u128 = 400;
const POINT: Uuid = Uuid::from_u128(77);

fn built(gear: Gear) -> BuiltModel {
    let mut pd = PersistentData::default();
    add(&mut pd, GEAR, ModelingOperation::Gear(gear));
    pd.build()
}

fn extrude(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A plate from (-40, -30, 0) to (60, 30, 5).
fn plate() -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        1000,
        (-40.0, -30.0),
        (60.0, 30.0),
    );
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(&mut pd, 2, extrude(1, 5.0));
    pd
}

/// A round bar of radius 6 around (3, 4) from z 0 up to 20.
fn bar() -> PersistentData {
    let mut pd = PersistentData::default();
    let center = Uuid::from_u128(1000);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(3.0, 4.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(1010),
            SketchEntity::Circle {
                center,
                radius: 6.0,
            },
        )],
        ..Sketch::default()
    };
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(&mut pd, 2, extrude(1, 20.0));
    pd
}

/// The flat face of `model` whose middle lies at height `z`.
fn face_at(model: &BuiltModel, z: f64) -> TopoRef {
    let face = model
        .shape
        .faces()
        .find(|face| {
            face.surface().as_plane().is_some()
                && face.centroid().is_some_and(|c| (c.z() - z).abs() < 1e-9)
        })
        .unwrap();
    model
        .names
        .reference(&Shape::from_face(&face), &model.shape)
        .unwrap()
}

fn errors(model: &BuiltModel) -> Vec<WalkError> {
    model.errors.iter().map(|e| e.error.clone()).collect()
}

/// The exact area of the outline from the middle of its cubics and arcs, by summing trapezoids.
fn outline_area(tooth: &GearTooth) -> f64 {
    let mut points: Vec<[f64; 2]> = Vec::new();
    for curve in tooth.outline(0.3).iter().flatten() {
        match curve {
            OutlineCurve::Spline(pieces) => {
                for ([a, b, c, d], _) in pieces {
                    for i in 0..60 {
                        let t = f64::from(i) / 60.0;
                        let s = 1.0 - t;
                        points.push([0, 1].map(|k| {
                            s * s * s * a[k]
                                + 3.0 * s * s * t * b[k]
                                + 3.0 * s * t * t * c[k]
                                + t * t * t * d[k]
                        }));
                    }
                }
            }
            OutlineCurve::Arc([a, _, c]) => {
                let from = a[1].atan2(a[0]);
                let over = (c[1].atan2(c[0]) - from).rem_euclid(TAU);
                points.extend((0..60).map(|i| {
                    let angle = from + over * f64::from(i) / 60.0;
                    [
                        tooth.tip_radius() * angle.cos(),
                        tooth.tip_radius() * angle.sin(),
                    ]
                }));
            }
            OutlineCurve::Line(_) => panic!("a gear with teeth outside has no straight edges"),
        }
    }
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        / 2.0
}

fn assert_whole(model: &BuiltModel, volume: f64) {
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert!(model.shape.is_valid());
    let off = model.shape.volume() / volume - 1.0;
    assert!(off.abs() < 1e-5, "volume off by {off:e}");
}

#[test]
fn a_new_gear_is_44_mm_across_and_10_mm_wide_on_the_origin() {
    let gear = Gear::default();
    assert!((gear.size() - 44.0).abs() < 1e-12);
    let area = outline_area(&gear.tooth());
    let model = built(gear);
    assert_whole(&model, area * 10.0);
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(model.shape.faces().count(), 82);
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    let (min, max) = model.shape.bounding_box().unwrap();
    assert!((max[0] - 22.0).abs() < 1e-6 && (min[0] + 22.0).abs() < 1e-6);
    assert!(min[2].abs() < 1e-6 && (max[2] - 10.0).abs() < 1e-6);
}

#[test]
fn gears_of_every_kind_of_root_are_whole_solids() {
    for (teeth, module, play) in [
        (8, 0.5, 0.0),
        (8, 2.0, 1.0),
        (13, 20.0, 0.4),
        (17, 2.0, 0.4),
        (18, 1.25, 0.3),
        (47, 1.0, 0.2),
    ] {
        let gear = Gear {
            teeth,
            module,
            play,
            turn: 1.0,
            ..Gear::default()
        };
        let area = outline_area(&gear.tooth());
        let model = built(gear);
        assert_whole(&model, area * 10.0);
        assert_eq!(model.shape.faces().count(), 4 * teeth as usize + 2);
    }
}

#[test]
fn every_face_is_named_by_its_tooth_from_the_one_turn_points_at() {
    let turn = 0.7;
    let model = built(Gear {
        teeth: 11,
        turn,
        ..Gear::default()
    });
    let mut named = BTreeSet::new();
    for face in model.shape.faces() {
        let name = model.names.name_of(&Shape::from_face(&face)).unwrap();
        let NameTag::GearTooth { tooth, face: side } = name.tag else {
            assert!(matches!(name.tag, NameTag::GearEnd { .. }), "{name:?}");
            continue;
        };
        named.insert((tooth, side));
        let at = face.centroid().unwrap();
        let pitch = TAU / 11.0;
        let off = (at.y().atan2(at.x()) - turn - pitch * f64::from(tooth)).rem_euclid(TAU);
        let off = if off > PI { off - TAU } else { off } / pitch;
        let place = match side {
            GearFace::Gap => (-0.5, 1e-6),
            GearFace::Right => (-0.25, 0.1),
            GearFace::Tip => (0.0, 1e-6),
            GearFace::Left => (0.25, 0.1),
        };
        assert!((off - place.0).abs() < place.1, "{tooth} {side:?} at {off}");
    }
    assert_eq!(named.len(), 44);
}

#[test]
fn a_picked_face_survives_every_change_of_size() {
    let mut pd = PersistentData::default();
    add(&mut pd, GEAR, ModelingOperation::Gear(Gear::default()));
    let model = pd.build();
    let tip = model
        .shape
        .faces()
        .find_map(|face| {
            let face = Shape::from_face(&face);
            let tag = &model.names.name_of(&face)?.tag;
            matches!(
                tag,
                NameTag::GearTooth {
                    tooth: 7,
                    face: GearFace::Tip
                }
            )
            .then(|| model.names.reference(&face, &model.shape).unwrap())
        })
        .unwrap();
    for change in [
        GearChange::SetTeeth(31),
        GearChange::SetModule(1.0),
        GearChange::SetWidth(4.0),
        GearChange::SetPlay(0.1),
        GearChange::SetTurn(2.0),
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(GEAR),
            change: ModelingChange::Gear(change),
        });
        let model = pd.build();
        let face = model.names.resolve_single(&tip).unwrap();
        assert_eq!(model.names.name_of(face).unwrap(), &tip.name);
        assert!(!model.names.found_by_fingerprint(&tip));
    }
}

#[test]
fn a_gear_on_a_face_stands_on_its_center_and_joins_the_body() {
    let mut pd = plate();
    let top = face_at(&pd.build(), 5.0);
    let gear = Gear {
        center: GearCenter::Face(top),
        ..Gear::default()
    };
    let area = outline_area(&gear.tooth());
    add(&mut pd, GEAR, ModelingOperation::Gear(gear));
    let model = pd.build();
    assert_whole(&model, area.mul_add(10.0, 100.0 * 60.0 * 5.0));
    assert_eq!(model.bodies.len(), 1);
    let (_, max) = model.shape.bounding_box().unwrap();
    assert!((max[2] - 15.0).abs() < 1e-6);
    let end = model
        .shape
        .faces()
        .find(|face| {
            let name = model.names.name_of(&Shape::from_face(face));
            name.is_some_and(|n| n.tag == NameTag::GearEnd { side: CapSide::End })
        })
        .unwrap();
    let middle = end.centroid().unwrap();
    assert!((middle.x() - 10.0).abs() < 1e-6 && middle.y().abs() < 1e-6);
}

#[test]
fn a_new_body_stays_apart_from_the_body_it_stands_on() {
    let mut pd = plate();
    let top = face_at(&pd.build(), 5.0);
    let gear = Gear {
        center: GearCenter::Face(top),
        new_body: true,
        ..Gear::default()
    };
    add(&mut pd, GEAR, ModelingOperation::Gear(gear));
    let model = pd.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert_eq!(model.bodies.len(), 2);
}

#[test]
fn a_gear_on_a_round_edge_grows_out_of_the_flat_end_it_bounds() {
    for (z, up) in [(20.0, true), (0.0, false)] {
        let mut pd = bar();
        let model = pd.build();
        let edge = model
            .shape
            .edges()
            .find(|e| {
                e.circle_axis()
                    .is_some_and(|a| (a.location().z() - z).abs() < 1e-9)
            })
            .unwrap();
        let edge = model
            .names
            .reference(&Shape::from_edge(&edge), &model.shape)
            .unwrap();
        let gear = Gear {
            center: GearCenter::Edge(edge),
            ..Gear::default()
        };
        let area = outline_area(&gear.tooth());
        add(&mut pd, GEAR, ModelingOperation::Gear(gear));
        let model = pd.build();
        assert_whole(&model, area.mul_add(10.0, PI * 36.0 * 20.0));
        let (min, max) = model.shape.bounding_box().unwrap();
        let (low, high) = if up { (0.0, 30.0) } else { (-10.0, 20.0) };
        assert!((min[2] - low).abs() < 1e-6 && (max[2] - high).abs() < 1e-6);
        assert!((f64::midpoint(min[1], max[1]) - 4.0).abs() < 1e-6);
    }
}

/// A sketch on XZ with one point at (12, 5).
fn point_sketch() -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: vec![(
            POINT,
            SketchPoint {
                pos: Point2D::new(12.0, 5.0),
                fixed: false,
            },
        )],
        ..Sketch::default()
    }
}

fn on_point() -> Gear {
    Gear {
        center: GearCenter::Point {
            sketch: Uuid::from_u128(1),
            point: POINT,
        },
        ..Gear::default()
    }
}

#[test]
fn a_gear_on_a_sketch_point_grows_along_the_normal_of_its_sketch() {
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(point_sketch()));
    add(&mut pd, GEAR, ModelingOperation::Gear(on_point()));
    let model = pd.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let (min, max) = model.shape.bounding_box().unwrap();
    assert!((max[0] - 34.0).abs() < 1e-6 && (min[1] + 10.0).abs() < 1e-6);
    assert!(max[1].abs() < 1e-6 && (f64::midpoint(min[2], max[2]) - 5.0).abs() < 1e-6);
}

#[test]
fn a_gear_whose_center_is_gone_says_so() {
    let mut pd = PersistentData::default();
    let mut sketch = point_sketch();
    sketch.points.clear();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(&mut pd, GEAR, ModelingOperation::Gear(on_point()));
    assert_eq!(errors(&pd.build()), [GearError::MissingPoint.into()]);

    let gone = PersistentData::default();
    let mut pd = gone;
    add(&mut pd, GEAR, ModelingOperation::Gear(on_point()));
    let missing = ProfileError::MissingSketch(ProfileFeature::Gear);
    assert_eq!(errors(&pd.build()), [missing.into()]);

    let mut pd = plate();
    let mut face = face_at(&pd.build(), 5.0);
    face.name.step = Uuid::from_u128(9);
    face.fingerprint.centroid = [900.0; 3];
    let gear = Gear {
        center: GearCenter::Face(face),
        ..Gear::default()
    };
    add(&mut pd, GEAR, ModelingOperation::Gear(gear));
    assert_eq!(errors(&pd.build()), [GearError::MissingFace.into()]);
}

#[test]
fn a_center_that_is_gone_or_changed_its_shape_says_which() {
    fn on(mut pd: PersistentData, center: GearCenter) -> Vec<WalkError> {
        let gear = Gear {
            center,
            ..Gear::default()
        };
        add(&mut pd, GEAR, ModelingOperation::Gear(gear));
        errors(&pd.build())
    }
    let named = |model: &BuiltModel, shape: Shape| {
        let reference = model.names.reference(&shape, &model.shape);
        reference.unwrap()
    };

    let pd = bar();
    let model = pd.build();
    let side = (model.shape.faces())
        .find(|f| f.surface().as_plane().is_none())
        .unwrap();
    let side = named(&model, Shape::from_face(&side));
    assert_eq!(
        on(pd.clone(), GearCenter::Face(side)),
        [GearError::CurvedFace.into()]
    );

    let round = (model.shape.edges())
        .find(|e| e.circle_axis().is_some())
        .unwrap();
    let mut gone = named(&model, Shape::from_edge(&round));
    gone.name.step = Uuid::from_u128(9);
    gone.fingerprint.centroid = [900.0; 3];
    let step = ModelingOperation::Gear(Gear {
        center: GearCenter::Edge(gone.clone()),
        ..Gear::default()
    });
    assert_eq!(step.pick_again(&gone), Some(GearError::MissingEdge.into()));
    assert_eq!(
        on(pd, GearCenter::Edge(gone)),
        [GearError::MissingEdge.into()]
    );

    let pd = plate();
    let model = pd.build();
    let straight = named(
        &model,
        Shape::from_edge(&model.shape.edges().next().unwrap()),
    );
    assert_eq!(
        on(pd, GearCenter::Edge(straight)),
        [GearError::StraightEdge.into()]
    );
}

#[test]
fn a_pick_on_a_tooth_that_is_gone_is_lost_until_the_tooth_is_back() {
    let mut pd = PersistentData::default();
    add(&mut pd, GEAR, ModelingOperation::Gear(Gear::default()));
    let model = pd.build();
    let last_tip = |face: &occara::shape::Face| {
        let name = model.names.name_of(&Shape::from_face(face)).unwrap();
        let tag = NameTag::GearTooth {
            tooth: 19,
            face: GearFace::Tip,
        };
        name.tag == tag
    };
    let tip = model.shape.faces().find(last_tip).unwrap();
    let edge = tip
        .edges()
        .find(|e| {
            e.circle_axis()
                .is_some_and(|a| a.location().z().abs() < 1e-9)
        })
        .unwrap();
    let edge = model
        .names
        .reference(&Shape::from_edge(&edge), &model.shape)
        .unwrap();
    let chamfer = Chamfer {
        distance: 0.2,
        target: ChamferTarget::Edges(vec![edge]),
        uneven: None,
    };
    add(&mut pd, SECOND, ModelingOperation::Chamfer(chamfer));
    let whole = pd.build();
    assert!(whole.errors.is_empty(), "{:?}", whole.errors);
    assert!(whole.warnings.is_empty(), "{:?}", whole.warnings);
    let mut with = |teeth| {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(GEAR),
            change: ModelingChange::Gear(GearChange::SetTeeth(teeth)),
        });
        pd.build()
    };

    for teeth in [19, 10] {
        assert_eq!(errors(&with(teeth)), [ChamferError::MissingTarget.into()]);
    }
    let back = with(20);
    assert!(back.errors.is_empty(), "{:?}", back.errors);
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
}

#[test]
fn play_that_leaves_no_tip_fails_and_small_teeth_get_a_note() {
    let small = |play| Gear {
        teeth: 8,
        module: 1.0,
        play,
        ..Gear::default()
    };
    assert_eq!(errors(&built(small(1.0))), [GearError::NoTip.into()]);
    let notes: Vec<String> = built(small(0.2))
        .notes
        .into_iter()
        .map(|n| n.message)
        .collect();
    assert_eq!(
        notes,
        [
            "Below 12 teeth a gear runs less evenly.",
            "The teeth are 0.42 mm wide at the tip. A 0.4 mm nozzle needs 0.8 mm for two lines.",
        ]
    );
}

/// Two gears placed as [`Gear::partner`] says clear each other by half the play on both sides of a tooth.
#[test]
fn a_gear_and_its_partner_interlock_with_the_play_between_them() {
    for (teeth, other, turn) in [(20, 40, 0.0), (20, 9, 0.35), (13, 20, -2.0)] {
        let first = Gear {
            teeth,
            turn,
            ..Gear::default()
        };
        let partner = first.partner(other);
        let mut pd = PersistentData::default();
        let sketch = Sketch {
            points: vec![(
                POINT,
                SketchPoint {
                    pos: Point2D::new(partner.distance, 0.0),
                    fixed: false,
                },
            )],
            ..Sketch::default()
        };
        add(&mut pd, 1, ModelingOperation::Sketch(sketch));
        add(&mut pd, GEAR, ModelingOperation::Gear(first));
        let second = Gear {
            teeth: other,
            turn: partner.turn,
            new_body: true,
            ..on_point()
        };
        add(&mut pd, SECOND, ModelingOperation::Gear(second));
        let model = pd.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        let [a, b] = model.bodies.as_slice() else {
            panic!("{} bodies", model.bodies.len());
        };
        // Straight across the sides half of the play is shorter by the cosine of the pressure angle.
        let clear = 0.2 * 20.0_f64.to_radians().cos();
        let found = a.shape.distance(&b.shape).unwrap().value;
        assert!((found - clear).abs() < 2e-3, "{teeth}:{other} {found}");
    }
}

/// A block from y -20 up to 0 whose side towards +X leans back.
fn leaning_block() -> PersistentData {
    let mut sketch = rect_sketch(
        SketchPlane::World(Plane::XZ),
        1000,
        (-20.0, 0.0),
        (30.0, 30.0),
    );
    sketch.points[2].1.pos = Point2D::new(10.0, 30.0);
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(&mut pd, 2, extrude(1, 20.0));
    pd
}

/// The middle of the flat face of `model` that faces along `normal`, with the face.
fn face_along(model: &BuiltModel, normal: Vector3<f64>) -> (TopoRef, Point3<f64>) {
    let face = model
        .shape
        .faces()
        .find(|face| {
            FaceNormal::Outward
                .of(face)
                .is_some_and(|n| (n - normal.normalize()).norm() < 1e-9)
        })
        .unwrap();
    let middle = face.centroid().unwrap();
    let reference = model
        .names
        .reference(&Shape::from_face(&face), &model.shape)
        .unwrap();
    (reference, Point3::new(middle.x(), middle.y(), middle.z()))
}

/// The calculator promises the same pair whether a gear sits on a face or on a sketch point of it.
#[test]
fn odd_partners_interlock_on_a_face_and_on_the_points_of_its_sketch() {
    const FIRST_POINT: Uuid = Uuid::from_u128(78);
    let normals = [
        Vector3::y(),
        -Vector3::x(),
        Vector3::new(3.0, 0.0, 2.0),
        -Vector3::z(),
    ];
    for normal in normals {
        let mut base = leaning_block();
        let (face, middle) = face_along(&base.build(), normal);
        let plane = SketchPlane::Face {
            reference: Box::new(face.clone()),
            frame_hint: PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]),
        };
        let first = Gear {
            teeth: 13,
            turn: 0.1,
            new_body: true,
            ..Gear::default()
        };
        let partner = first.partner(13);
        let empty = Sketch {
            plane,
            ..Sketch::default()
        };
        add(&mut base, 3, ModelingOperation::Sketch(empty.clone()));
        let model = base.build();
        let (_, frame) = (model.sketch_frames.iter())
            .find(|(id, _)| *id == Uuid::from_u128(3))
            .unwrap();
        let at = frame.project(middle);
        let point = |id, x| {
            let pos = Point2D::new(x, at.y);
            (id, SketchPoint { pos, fixed: false })
        };
        let points = Sketch {
            points: vec![
                point(FIRST_POINT, at.x),
                point(POINT, at.x + partner.distance),
            ],
            ..empty
        };
        add(&mut base, 4, ModelingOperation::Sketch(points));
        let on = |point| GearCenter::Point {
            sketch: Uuid::from_u128(4),
            point,
        };
        for center in [GearCenter::Face(face.clone()), on(FIRST_POINT)] {
            let on_face = matches!(center, GearCenter::Face(_));
            let mut pd = base.clone();
            let first = Gear {
                center,
                ..first.clone()
            };
            let second = Gear {
                center: on(POINT),
                turn: partner.turn,
                ..first.clone()
            };
            add(&mut pd, GEAR, ModelingOperation::Gear(first));
            add(&mut pd, SECOND, ModelingOperation::Gear(second));
            let model = pd.build();
            assert!(model.errors.is_empty(), "{:?}", model.errors);
            let [_, a, b] = model.bodies.as_slice() else {
                panic!("{} bodies", model.bodies.len());
            };
            let clear = 0.2 * 20.0_f64.to_radians().cos();
            let found = a.shape.distance(&b.shape).unwrap().value;
            assert!(
                (found - clear).abs() < 2e-3,
                "along {normal:?}, on a face {on_face}: {found}"
            );
        }
    }
}

#[test]
fn the_calculator_gives_the_numbers_of_the_design() {
    let gear = Gear::default();
    let turn = |teeth| gear.partner(teeth).turn.to_degrees();
    assert!((gear.partner(20).distance - 40.0).abs() < 1e-12);
    assert!((gear.partner(40).distance - 60.0).abs() < 1e-12);
    assert!((turn(20) - 9.0).abs() < 1e-9);
    assert!((turn(40) - 4.5).abs() < 1e-9);
    assert!(turn(21).abs() < 1e-9);
}

#[test]
fn the_numbers_take_only_what_builds() {
    for (number, good, bad) in [
        (Number::Teeth, [8.0, 200.0], [7.0, 20.5]),
        (Number::Module, [0.5, 20.0], [0.4, 21.0]),
        (Number::Play, [0.0, 0.4], [-0.1, f64::NAN]),
        (Number::Width, [0.1, 10.0], [0.0, -1.0]),
    ] {
        assert!(good.iter().all(|v| number.accepts(*v)), "{number:?}");
        assert!(!bad.iter().any(|v| number.accepts(*v)), "{number:?}");
    }
}

#[test]
fn changes_turn_one_gear_into_another() {
    use modeling_module::operation::Operation;
    let target = Gear {
        teeth: 33,
        module: 1.5,
        width: 7.0,
        play: 0.2,
        turn: 0.1,
        new_body: true,
        ..on_point()
    };
    let mut gear = Gear::default();
    let changes = gear.changes_to(&target);
    assert_eq!(changes.len(), 7);
    for change in changes {
        gear.apply_change(change);
    }
    assert_eq!(gear, target);
}

#[test]
fn half_angle_follows_the_outline() {
    let tooth = GearTooth::new(2.0, 9, 0.4);
    let teeth = tooth.outline(0.0);
    let [_, _, _, OutlineCurve::Spline(left)] = &teeth[0] else {
        panic!("a tooth ends with its left side");
    };
    let OutlineCurve::Spline(gap) = &teeth[1][0] else {
        panic!("a tooth starts with its gap");
    };
    for ([at, ..], _) in left.iter().chain(&gap[..4]) {
        let found = tooth.half_angle(Point3::new(at[0], at[1], 0.0).coords.norm());
        assert!((found - at[1].atan2(at[0])).abs() < 1e-9);
    }
}
