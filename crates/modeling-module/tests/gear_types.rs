//! Rings and racks of the Gear step: their solids, names, limits and the gear that runs with them.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::{Expression, Units};
use modeling_module::gear_tooth::OutlineCurve;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::gear::{Gear, GearCenter, GearType};
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchPlane, SketchPoint};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{GearFace, GearSide, NameTag};
use module::DataSection;
use occara::shape::Shape;
use std::collections::BTreeSet;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const GEAR: u128 = 300;
const SECOND: u128 = 400;
const POINT: Uuid = Uuid::from_u128(77);

fn of(kind: GearType) -> Gear {
    Gear {
        kind,
        teeth: 40,
        ..Gear::default()
    }
}

fn built(gear: Gear) -> BuiltModel {
    let mut pd = PersistentData::default();
    add(&mut pd, GEAR, ModelingOperation::Gear(gear));
    pd.build()
}

/// The area inside `curves`, their cubics, arcs around the origin and lines followed in small steps.
fn area(curves: &[OutlineCurve]) -> f64 {
    let mut points: Vec<[f64; 2]> = Vec::new();
    for curve in curves {
        match curve {
            OutlineCurve::Spline(pieces) => {
                for ([a, b, c, d], _) in pieces {
                    points.extend((0..60).map(|i| {
                        let t = f64::from(i) / 60.0;
                        let s = 1.0 - t;
                        [0, 1].map(|k| {
                            s * s * s * a[k]
                                + 3.0 * s * s * t * b[k]
                                + 3.0 * s * t * t * c[k]
                                + t * t * t * d[k]
                        })
                    }));
                }
            }
            OutlineCurve::Arc([from, _, to]) => {
                let radius = from[0].hypot(from[1]);
                let start = from[1].atan2(from[0]);
                let over = (to[1].atan2(to[0]) - start).rem_euclid(2.0 * PI);
                points.extend((0..60).map(|i| {
                    let angle = over.mul_add(f64::from(i) / 60.0, start);
                    [radius * angle.cos(), radius * angle.sin()]
                }));
            }
            OutlineCurve::Line([from, _]) => points.push(*from),
        }
    }
    let next = points.iter().cycle().skip(1);
    let doubled = points
        .iter()
        .zip(next)
        .map(|(a, b)| a[0].mul_add(b[1], -(b[0] * a[1])));
    doubled.sum::<f64>() / 2.0
}

fn assert_whole(model: &BuiltModel, volume: f64) {
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert!(model.shape.is_valid());
    assert_eq!(model.bodies.len(), 1);
    let off = model.shape.volume() / volume - 1.0;
    assert!(off.abs() < 1e-5, "volume off by {off:e}");
}

/// The tag of every named face, failing on a face without a name.
fn tags(model: &BuiltModel) -> Vec<NameTag> {
    let name = |face| model.names.name_of(&Shape::from_face(&face)).unwrap();
    model.shape.faces().map(|f| name(f).tag.clone()).collect()
}

#[test]
fn rings_are_whole_solids_as_wide_as_the_dialog_says() {
    for (teeth, module, play, back) in [
        (20, 2.0, 0.0, 5.0),
        (21, 0.5, 0.2, 1.0),
        (40, 2.0, 0.4, 5.0),
        (97, 1.25, 1.0, 12.0),
    ] {
        let gear = Gear {
            teeth,
            module,
            play,
            back,
            turn: 0.7,
            ..of(GearType::Ring)
        };
        let outside = gear.size() / 2.0;
        assert!(
            (outside - (f64::from(teeth) / 2.0).mul_add(module, 1.25 * module) - back).abs() < 1e-9
        );
        let opening: Vec<_> = gear.ring_tooth().outline(gear.turn).into_flattened();
        let volume = (PI * outside * outside - area(&opening)) * gear.width;
        let model = built(gear);
        assert_whole(&model, volume);
        assert_eq!(model.shape.faces().count(), 4 * teeth as usize + 3);
        let (_, max) = model.shape.bounding_box().unwrap();
        assert!((max[0] - outside).abs() < 1e-6 && (max[2] - 10.0).abs() < 1e-6);
    }
}

#[test]
fn racks_are_whole_solids_centered_on_the_line_a_gear_rolls_on() {
    for (teeth, module, play) in [(8, 2.0, 0.0), (9, 0.5, 0.2), (40, 2.0, 0.4)] {
        let gear = Gear {
            teeth,
            module,
            play,
            ..of(GearType::Rack)
        };
        let volume = area(&gear.rack_tooth().outline(gear.back, 0.0)) * gear.width;
        let length = gear.size();
        assert!((length - PI * module * f64::from(teeth)).abs() < 1e-9);
        let model = built(gear);
        assert_whole(&model, volume);
        assert_eq!(model.shape.faces().count(), 4 * teeth as usize + 6);
        let (min, max) = model.shape.bounding_box().unwrap();
        assert!((max[0] - length / 2.0).abs() < 1e-6 && (min[0] + length / 2.0).abs() < 1e-6);
        assert!((max[1] - module).abs() < 1e-6);
        assert!((min[1] + 1.25_f64.mul_add(module, 5.0)).abs() < 1e-6);
    }
}

#[test]
fn a_turned_rack_leans_as_a_whole() {
    let model = built(Gear {
        turn: 90.0_f64.to_radians(),
        ..of(GearType::Rack)
    });
    let (min, max) = model.shape.bounding_box().unwrap();
    assert!((max[1] - 40.0 * PI).abs() < 1e-6);
    assert!((min[0] + 2.0).abs() < 1e-6 && (max[0] - 7.5).abs() < 1e-6);
}

#[test]
fn every_face_of_a_ring_and_a_rack_has_a_name_of_its_own() {
    for (kind, turn, gaps, backs) in [
        (GearType::Ring, 0.7, 40, vec![GearSide::Back]),
        (
            GearType::Rack,
            0.7,
            41,
            vec![GearSide::Back, GearSide::First, GearSide::Last],
        ),
    ] {
        let tags = tags(&built(Gear { turn, ..of(kind) }));
        let unique: BTreeSet<_> = tags.iter().cloned().collect();
        assert_eq!(unique.len(), tags.len());
        for face in [
            GearFace::Right,
            GearFace::Tip,
            GearFace::Left,
            GearFace::Gap,
        ] {
            let count = if face == GearFace::Gap { gaps } else { 40 };
            for tooth in 0..count {
                assert!(
                    unique.contains(&NameTag::GearTooth { tooth, face }),
                    "{kind:?} {tooth} {face:?}"
                );
            }
        }
        for side in backs {
            assert!(
                unique.contains(&NameTag::GearBack { side }),
                "{kind:?} {side:?}"
            );
        }
    }
}

/// Where the middle of the face with `tag` lies on XY.
fn middle(model: &BuiltModel, tag: &NameTag) -> [f64; 2] {
    let face = model.shape.faces().find(|face| {
        let name = model.names.name_of(&Shape::from_face(face));
        name.is_some_and(|name| name.tag == *tag)
    });
    let at = face.unwrap().centroid().unwrap();
    [at.x(), at.y()]
}

#[test]
fn teeth_count_leftwards_as_they_stand_pointing_up() {
    let tag = |tooth, face| NameTag::GearTooth { tooth, face };
    let ring = built(of(GearType::Ring));
    let [x, y] = middle(&ring, &tag(0, GearFace::Tip));
    assert!(x > 38.0 && y.abs() < 1e-6, "the first tooth stands along X");
    assert!(middle(&ring, &tag(0, GearFace::Right))[1] > 0.0);
    assert!(middle(&ring, &tag(1, GearFace::Tip))[1] < 0.0);
    let rack = built(of(GearType::Rack));
    let [x, y] = middle(&rack, &tag(0, GearFace::Tip));
    assert!((x - 39.0 * PI).abs() < 1e-6 && (y - 2.0).abs() < 1e-6);
    assert!(middle(&rack, &tag(0, GearFace::Right))[0] > x);
    assert!(middle(&rack, &tag(1, GearFace::Tip))[0] < x);
}

#[test]
fn a_ring_below_20_teeth_says_how_many_it_needs() {
    let small = Gear {
        teeth: 19,
        ..of(GearType::Ring)
    };
    let model = built(small.clone());
    assert_eq!(
        model.errors[0].error.to_string(),
        "A ring needs 20 teeth or more. Enter more teeth."
    );
    let refusal = |gear: Gear, teeth| Number::Teeth.refusal(&ModelingOperation::Gear(gear), teeth);
    assert!(refusal(small.clone(), 19.0).is_some());
    assert_eq!(refusal(small.clone(), 20.0), None);
    let rack = Gear {
        kind: GearType::Rack,
        ..small
    };
    assert_eq!(refusal(rack, 8.0), None);
}

#[test]
fn only_a_ring_and_a_rack_have_a_back() {
    let has_back = |kind| Number::of(&ModelingOperation::Gear(of(kind))).contains(&Number::Back);
    assert!(!has_back(GearType::Outside));
    assert!(has_back(GearType::Ring) && has_back(GearType::Rack));
}

#[test]
fn a_ring_and_a_rack_join_the_plate_they_stand_in() {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        1000,
        (-60.0, -60.0),
        (60.0, 60.0),
    );
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let plate = Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, 2, ModelingOperation::Extrude(plate));
    for kind in [GearType::Ring, GearType::Rack] {
        let gear = Gear {
            teeth: 20,
            center: GearCenter::Origin,
            ..of(kind)
        };
        let mut pd = pd.clone();
        add(&mut pd, GEAR, ModelingOperation::Gear(gear));
        let model = pd.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert_eq!(model.bodies.len(), 1);
        assert!(model.shape.is_valid());
    }
}

/// How far a gear of `teeth` teeth stays from `first` where the calculator puts it.
fn gap_to_partner(first: Gear, teeth: u32) -> f64 {
    let partner = first.partner(teeth);
    let toward = match first.kind {
        GearType::Rack => first.turn + PI / 2.0,
        GearType::Outside | GearType::Ring => 0.0,
    };
    let sketch = Sketch {
        points: vec![(
            POINT,
            SketchPoint {
                pos: Point2D::new(
                    partner.distance * toward.cos(),
                    partner.distance * toward.sin(),
                ),
                fixed: false,
            },
        )],
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(&mut pd, GEAR, ModelingOperation::Gear(first));
    let second = Gear {
        teeth,
        turn: partner.turn,
        new_body: true,
        center: GearCenter::Point {
            sketch: Uuid::from_u128(1),
            point: POINT,
        },
        ..Gear::default()
    };
    add(&mut pd, SECOND, ModelingOperation::Gear(second));
    let model = pd.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let [a, b] = model.bodies.as_slice() else {
        panic!("{} bodies", model.bodies.len());
    };
    a.shape.distance(&b.shape).unwrap().value
}

#[test]
fn a_gear_stands_in_a_ring_and_on_a_rack_with_the_play_between_them() {
    // Straight across the sides half of the play is shorter by the cosine of the pressure angle.
    let clear = 0.2 * 20.0_f64.to_radians().cos();
    for (kind, teeth, other, turn) in [
        (GearType::Ring, 40, 20, 0.0),
        (GearType::Ring, 41, 12, 0.35),
        (GearType::Ring, 28, 20, -2.0),
        (GearType::Rack, 20, 20, 0.0),
        (GearType::Rack, 21, 12, 0.35),
        (GearType::Rack, 12, 9, -2.0),
    ] {
        let first = Gear {
            teeth,
            turn,
            ..of(kind)
        };
        let found = gap_to_partner(first, other);
        assert!(
            (found - clear).abs() < 5e-3,
            "{kind:?} {teeth}:{other} {found}"
        );
    }
}

#[test]
fn a_ring_takes_gears_with_at_least_8_teeth_fewer() {
    let most = |kind, teeth| Gear { teeth, ..of(kind) }.most_partner_teeth();
    assert_eq!(most(GearType::Ring, 40), Some(32));
    assert_eq!(most(GearType::Ring, 20), Some(12));
    assert_eq!(most(GearType::Ring, 19), None);
    assert_eq!(most(GearType::Rack, 8), Some(200));
    assert_eq!(most(GearType::Outside, 8), Some(200));
}

#[test]
fn an_expression_with_too_few_teeth_for_a_ring_names_the_limits_of_a_ring() {
    let mut pd = PersistentData::default();
    add(&mut pd, GEAR, ModelingOperation::Gear(of(GearType::Ring)));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(GEAR),
        input: Input::Number(Number::Teeth),
        expression: Some(Expression::new("2 + 3", Units::default())),
        settled: None,
    });
    let errors = pd.build().errors;
    assert!(
        errors.iter().any(|e| e
            .to_string()
            .contains("A ring takes a whole number from 20 to 200, like 40.")),
        "{errors:?}"
    );
}

#[test]
fn a_gear_saved_before_there_were_types_reads_as_one_outside_and_is_written_as_before() {
    let old = r#"{"center":"Origin","teeth":20,"module":2.0,"width":10.0,"play":0.4,"turn":0.0,"new_body":false}"#;
    let gear: Gear = serde_json::from_str(old).unwrap();
    assert_eq!(gear, Gear::default());
    assert_eq!(serde_json::to_string(&gear).unwrap(), old);
}

#[test]
fn changes_turn_a_gear_into_a_ring() {
    let target = Gear {
        back: 7.0,
        ..of(GearType::Ring)
    };
    let mut gear = Gear {
        teeth: 40,
        ..Gear::default()
    };
    let changes = gear.changes_to(&target);
    assert_eq!(changes.len(), 2);
    for change in changes {
        gear.apply_change(change);
    }
    assert_eq!(gear, target);
}
