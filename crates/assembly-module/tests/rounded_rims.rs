//! Joints on a circle that was rounded or chamfered after they were picked.

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, Snap};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{Plane, Sketch, SketchEntity, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use nalgebra::Isometry3;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, assembly_of, data_id, extrude, instance, sketch, Fixed};

const PIN: u128 = 1;
const PLATE: u128 = 2;

/// How a rim is broken, by its size.
#[derive(Debug, Clone, Copy)]
enum Break {
    Fillet(f64),
    Chamfer(f64),
}

const BREAKS: [Break; 5] = [
    Break::Fillet(0.2),
    Break::Fillet(2.0),
    Break::Fillet(4.5),
    Break::Chamfer(0.2),
    Break::Chamfer(4.0),
];

impl Break {
    fn of(self, edges: Vec<TopoRef>) -> ModelingOperation {
        match self {
            Self::Fillet(radius) => ModelingOperation::Fillet(Fillet {
                end: None,
                more_sets: Vec::new(),
                radius,
                target: FilletTarget::Edges(edges),
            }),
            Self::Chamfer(distance) => ModelingOperation::Chamfer(Chamfer {
                uneven: None,
                distance,
                target: ChamferTarget::Edges(edges),
            }),
        }
    }
}

fn circle(n: u128, radius: f64) -> (u128, SketchEntity) {
    let center = Uuid::from_u128(100);
    (n, SketchEntity::Circle { center, radius })
}

/// A 40 x 40 plate, 10 high, around a hole of radius 5.
fn plate() -> PersistentData {
    let corners = [(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)];
    let mut points: Vec<_> = (101..)
        .zip(corners)
        .map(|(id, (x, y))| (id, x, y))
        .collect();
    points.push((100, 0.0, 0.0));
    let line = |n: u128| SketchEntity::Line {
        start: Uuid::from_u128(101 + n),
        end: Uuid::from_u128(101 + (n + 1) % 4),
    };
    let mut lines: Vec<_> = (0..4).map(|n| (110 + n, line(n))).collect();
    lines.push(circle(200, 5.0));
    let mut pd = PersistentData::default();
    let mut sketch = sketch(points, lines);
    // Only the ring around the hole is extruded.
    sketch.plane = SketchPlane::World(Plane::XY);
    add(&mut pd, 1, ModelingOperation::Sketch(sketch.clone()));
    add(&mut pd, 2, ring(&sketch, 10.0));
    pd
}

/// The extrude of the largest region of step 1.
fn ring(sketch: &Sketch, depth: f64) -> ModelingOperation {
    use modeling_module::operation::extrude::RegionSelection;
    use modeling_module::profile::{build_profile, RegionRef};
    let profile = build_profile(Uuid::from_u128(1), sketch);
    let region = (profile.regions.iter())
        .find(|region| !region.holes.is_empty())
        .expect("the hole lies in the plate")
        .clone();
    let ModelingOperation::Extrude(whole) = extrude(1, depth) else {
        unreachable!("it makes an extrude")
    };
    ModelingOperation::Extrude(Extrude {
        regions: RegionSelection::Regions(vec![RegionRef {
            boundary: region.key.boundary.clone(),
            key: region.key,
            probe: region.probe,
            pattern: None,
            accepted: Vec::new(),
            must_keep_half: true,
            whole_sketch: false,
        }]),
        ..whole
    })
}

/// A pin of radius 5 around the origin.
fn pin(height: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let round = sketch(vec![(100, 0.0, 0.0)], vec![circle(200, 5.0)]);
    add(&mut pd, 1, ModelingOperation::Sketch(round));
    add(&mut pd, 2, extrude(1, height));
    pd
}

fn build(pd: &PersistentData) -> Arc<BuiltModel> {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Arc::new(built)
}

/// The circle of `built` around the origin's axis at `height`, and the flat and the round face it bounds.
fn rim_at(built: &BuiltModel, height: f64) -> [TopoRef; 3] {
    rim_around(built, [0.0, 0.0, height], 5.0)
}

/// The same for the circle of `radius` around `center`.
fn rim_around(built: &BuiltModel, center: [f64; 3], radius: f64) -> [TopoRef; 3] {
    let named = |sub: &Shape| {
        let reference = built.names.reference(sub, &built.shape);
        reference.expect("every subshape has a name")
    };
    let rim = built.shape.edges().find(|e| {
        e.circle_axis().is_some_and(|axis| {
            let at = axis.location();
            let apart = [at.x() - center[0], at.y() - center[1], at.z() - center[2]];
            let round = e.circle_radius().is_some_and(|r| (r - radius).abs() < 1e-6);
            round && apart.iter().all(|c| c.abs() < 1e-6)
        })
    });
    let rim = Shape::from_edge(&rim.expect("the part has a rim there"));
    let beside = |flat: bool| {
        let mut faces = built.shape.faces();
        let face = faces.find(|f| {
            f.surface().as_plane().is_some() == flat
                && f.edges().any(|e| Shape::from_edge(&e).is_same(&rim))
        });
        named(&Shape::from_face(
            &face.expect("a rim bounds a flat and a round face"),
        ))
    };
    [named(&rim), beside(true), beside(false)]
}

/// Every snap that names the rim: its center picked from either face and the end of its cylinder.
fn snaps([rim, flat, wall]: [TopoRef; 3]) -> [Snap; 3] {
    let snap = |at, on| Snap::new(Uuid::from_u128(PIN), at, on);
    [
        snap(SnapGeometry::CircleCenter(rim.clone()), Some(flat)),
        snap(SnapGeometry::CircleCenter(rim.clone()), Some(wall.clone())),
        snap(
            SnapGeometry::CylinderEnd {
                face: Box::new(wall),
                rim,
            },
            None,
        ),
    ]
}

/// An assembly of one instance [`PIN`] of `source`.
fn placed(source: &Arc<BuiltModel>) -> BuiltModel {
    let data = data_id();
    let built = assembly_of(data, &[(PIN, 0.0, true)])
        .build(None, &Fixed::of(&[(data, Arc::clone(source))]));
    Arc::try_unwrap(built.model).expect("nobody else holds it")
}

fn assert_same(a: Isometry3<f64>, b: Isometry3<f64>, what: &str) {
    let apart =
        (a.translation.vector - b.translation.vector).norm() + a.rotation.angle_to(&b.rotation);
    assert!(apart < 1e-6, "{what}: {a} is not {b}");
}

/// The snaps on the rim of `was` at `height`, picked there, each with its frame.
fn picked(was: &Arc<BuiltModel>, height: f64) -> Vec<(Snap, Isometry3<f64>)> {
    let model = placed(was);
    let snaps = snaps(rim_at(was, height)).map(|snap| {
        let snap = snap.picked_in(&model);
        let frame = snap.frame(&model).expect("it was just picked");
        (snap, frame)
    });
    snaps.into()
}

/// How high each of `snaps` lies on `model`, `None` for a lost one.
fn heights(snaps: &[Snap], model: &BuiltModel) -> Vec<Option<f64>> {
    let round = |f: Isometry3<f64>| (f.translation.vector.z * 1e6).round() / 1e6;
    snaps.iter().map(|s| s.frame(model).map(round)).collect()
}

#[test]
fn a_snap_on_a_rim_stays_where_it_was_when_the_rim_is_rounded() {
    for (part, height) in [
        (pin(20.0), 20.0),
        (pin(20.0), 0.0),
        (plate(), 10.0),
        (plate(), 0.0),
    ] {
        let was = build(&part);
        let rim = rim_at(&was, height)[0].clone();
        for (snap, frame) in picked(&was, height) {
            for how in BREAKS {
                let mut part = part.clone();
                add(&mut part, 3, how.of(vec![rim.clone()]));
                let now = placed(&build(&part));
                let what = format!("{how:?} at {height}, {:?}", snap.at);
                let after = snap.frame(&now).unwrap_or_else(|| panic!("{what} is lost"));
                assert_same(after, frame, &what);
            }
        }
    }
}

/// A round plate of radius 15 and 10 high, a circle of radius 5 on it extruded from `from` by
/// `depth`.
fn on_plate(from: f64, depth: f64, mode: ExtrudeMode) -> PersistentData {
    let mut pd = PersistentData::default();
    let round = sketch(vec![(100, 0.0, 0.0)], vec![circle(200, 15.0)]);
    add(&mut pd, 1, ModelingOperation::Sketch(round));
    add(&mut pd, 2, extrude(1, 10.0));
    let mut round = sketch(vec![(100, 0.0, 0.0)], vec![circle(200, 5.0)]);
    round.plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: from,
    };
    add(&mut pd, 3, ModelingOperation::Sketch(round));
    let ModelingOperation::Extrude(whole) = extrude(3, depth) else {
        unreachable!("it makes an extrude")
    };
    let extrude = Extrude {
        picked_mode: Some(mode),
        ..whole
    };
    add(&mut pd, 4, ModelingOperation::Extrude(extrude));
    pd
}

#[test]
fn a_snap_on_an_inner_rim_stays_where_it_was_when_the_rim_is_rounded() {
    let base = (on_plate(0.0, 25.0, ExtrudeMode::Add), 10.0);
    let floor = (on_plate(4.0, 10.0, ExtrudeMode::Subtract), 4.0);
    for (part, height) in [base, floor] {
        let was = build(&part);
        let rim = rim_at(&was, height)[0].clone();
        for (snap, frame) in picked(&was, height) {
            for how in [Break::Fillet(1.0), Break::Chamfer(1.0)] {
                let mut part = part.clone();
                add(&mut part, 5, how.of(vec![rim.clone()]));
                let what = format!("{how:?} at {height}, {:?}", snap.at);
                let after = snap.frame(&placed(&build(&part)));
                let after = after.unwrap_or_else(|| panic!("{what} is lost"));
                assert_same(after, frame, &what);
            }
        }
    }
}

#[test]
fn a_snap_on_a_rounded_rim_follows_a_resize_and_the_rim_when_it_is_sharp_again() {
    let was = build(&pin(20.0));
    let rim = rim_at(&was, 20.0)[0].clone();
    let mut taller = pin(33.0);
    let sharp = placed(&build(&taller));
    add(&mut taller, 3, Break::Chamfer(1.5).of(vec![rim]));
    let rounded = placed(&build(&taller));
    for (snap, _) in picked(&was, 20.0) {
        let after = snap.frame(&rounded).expect("it follows the rim");
        assert!((after.translation.vector.z - 33.0).abs() < 1e-6);
        assert_same(
            snap.frame(&sharp).expect("the rim is back"),
            after,
            "sharp again",
        );
        assert_eq!(snap.settled(&rounded), snap);
        let again = snap.picked_in(&rounded);
        assert_same(
            again.frame(&sharp).expect("the rim is back"),
            after,
            "picked again",
        );
        assert_same(
            again.frame(&rounded).expect("it is there"),
            after,
            "picked again",
        );
    }
}

/// The parts of a joint: a pin put with the end at `height` onto the hole of a plate.
fn joined(pin_then: &PersistentData, pin_now: &PersistentData, height: f64) -> BuiltAssembly {
    let (plate_data, pin_data) = (data_id(), data_id());
    let (plate, was) = (build(&plate()), build(pin_then));
    let mut assembly = assembly_of(plate_data, &[(PLATE, 0.0, true)]);
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        PIN, pin_data, 50.0, false,
    )));
    let on = |built: &BuiltModel, id: u128, height| {
        let [_, _, end] = snaps(rim_at(built, height));
        Snap {
            instance: Uuid::from_u128(id),
            ..end
        }
    };
    let sources = |pin| Fixed::of(&[(plate_data, plate.clone()), (pin_data, pin)]);
    let model = assembly.build(None, &sources(was.clone())).model;
    let first = on(&was, PIN, height).picked_in(&model);
    let second = on(&plate, PLATE, 10.0).picked_in(&model);
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: Uuid::from_u128(9),
        first: Some(Box::new(first)),
        second: Some(Box::new(second)),
        ..Joint::default()
    }));
    assembly.build(None, &sources(build(pin_now)))
}

#[test]
fn a_pin_with_a_rounded_end_stays_seated_without_a_warning() {
    let sharp = pin(20.0);
    let place = |built: &BuiltAssembly| {
        assert_eq!(built.joint_errors, []);
        assert_eq!(built.joint_warnings, []);
        assert_eq!(built.seated.len(), 1);
        let mut occurrences = built.model.occurrences.iter();
        let pin = occurrences.find(|o| o.id == Uuid::from_u128(PIN));
        pin.expect("the pin is placed").placement
    };
    let before = place(&joined(&sharp, &sharp, 0.0));
    let rim = rim_at(&build(&sharp), 0.0)[0].clone();
    for how in BREAKS {
        let mut rounded = pin(20.0);
        add(&mut rounded, 3, how.of(vec![rim.clone()]));
        let after = place(&joined(&sharp, &rounded, 0.0));
        assert_same(after, before, &format!("{how:?}"));
    }
}

#[test]
fn a_circle_a_later_cut_leaves_on_the_rounding_is_not_the_rim() {
    let was = build(&pin(20.0));
    let rim = rim_at(&was, 20.0)[0].clone();
    let mut cut = pin(20.0);
    add(&mut cut, 3, Break::Chamfer(4.0).of(vec![rim]));
    let mut top = sketch(vec![(100, 0.0, 0.0)], vec![circle(200, 30.0)]);
    top.plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 18.0,
    };
    add(&mut cut, 4, ModelingOperation::Sketch(top));
    let ModelingOperation::Extrude(whole) = extrude(4, 10.0) else {
        unreachable!("it makes an extrude")
    };
    add(
        &mut cut,
        5,
        ModelingOperation::Extrude(Extrude {
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            ..whole
        }),
    );
    let snaps: Vec<Snap> = picked(&was, 20.0).into_iter().map(|(s, _)| s).collect();
    // The end of the cylinder goes to where its wall ends now.
    let now = placed(&build(&cut));
    assert_eq!(heights(&snaps, &now), [None, None, Some(16.0)]);
}

#[test]
fn a_rounding_that_is_rounded_again_or_takes_the_whole_end_leaves_no_rim() {
    let was = build(&pin(20.0));
    let rim = rim_at(&was, 20.0)[0].clone();
    let mut twice = pin(20.0);
    add(&mut twice, 3, Break::Chamfer(2.0).of(vec![rim.clone()]));
    let next = rim_around(&build(&twice), [0.0, 0.0, 20.0], 3.0)[0].clone();
    add(&mut twice, 4, Break::Fillet(0.5).of(vec![next]));
    let mut dome = pin(20.0);
    add(&mut dome, 3, Break::Fillet(5.0).of(vec![rim]));
    let snaps: Vec<Snap> = picked(&was, 20.0).into_iter().map(|(s, _)| s).collect();
    for (now, wall_end) in [(twice, 18.0), (dome, 15.0)] {
        let now = placed(&build(&now));
        assert_eq!(heights(&snaps, &now), [None, None, Some(wall_end)]);
    }
}

#[test]
fn a_joint_saved_without_its_place_never_follows_a_rounded_rim() {
    let was = build(&pin(20.0));
    let [rim, flat, wall] = rim_at(&was, 20.0);
    let mut rounded = pin(20.0);
    add(&mut rounded, 3, Break::Fillet(0.2).of(vec![rim.clone()]));
    let now = placed(&build(&rounded));
    let saved = snaps([rim, flat, wall]);
    assert_eq!(heights(&saved, &now), [None, None, Some(19.8)]);
}

#[test]
fn a_snap_on_a_copy_of_a_pattern_or_in_a_sub_assembly_follows_its_own_rim() {
    let copies = |how: Option<Break>, before: bool| {
        let mut part = pin(20.0);
        let rim = rim_at(&build(&part), 20.0)[0].clone();
        let mut features = vec![Uuid::from_u128(1), Uuid::from_u128(2)];
        if let Some(how) = how.filter(|_| before) {
            add(&mut part, 3, how.of(vec![rim]));
            features.push(Uuid::from_u128(3));
        }
        let pattern = Pattern::Linear {
            source: PatternSource::Features(features),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 30.0,
            second: None,
        };
        add(&mut part, 4, ModelingOperation::Pattern(pattern));
        if let Some(how) = how.filter(|_| !before) {
            let rim = rim_around(&build(&part), [30.0, 0.0, 20.0], 5.0)[0].clone();
            add(&mut part, 5, how.of(vec![rim]));
        }
        build(&part)
    };
    let was = copies(None, false);
    let model = placed(&was);
    for snap in snaps(rim_around(&was, [30.0, 0.0, 20.0], 5.0)) {
        let snap = snap.picked_in(&model);
        let frame = snap.frame(&model).expect("it was just picked");
        for before in [true, false] {
            let now = placed(&copies(Some(Break::Fillet(1.0)), before));
            let what = format!("before {before} {:?}", snap.at);
            let after = snap.frame(&now).unwrap_or_else(|| panic!("{what} is lost"));
            assert_same(after, frame, &what);
        }
    }

    // The same pin twice, each in a part of its own, so only the names tell the two apart.
    let (first, second) = (data_id(), data_id());
    let mut inner = assembly_of(first, &[(7, 0.0, true)]);
    inner.apply(AssemblyTransaction::AddInstance(instance(
        8, second, 0.0, true,
    )));
    let nested = |rounded: [bool; 2]| {
        let part = |rounded: bool| {
            let mut part = pin(20.0);
            let rim = rim_at(&build(&part), 20.0)[0].clone();
            if rounded {
                add(&mut part, 3, Break::Fillet(1.0).of(vec![rim]));
            }
            build(&part)
        };
        let sources = [(first, part(rounded[0])), (second, part(rounded[1]))];
        inner.build(None, &Fixed::of(&sources)).model
    };
    let was = nested([false, false]);
    let model = placed(&was);
    for snap in snaps(rim_at(&was, 20.0)) {
        let snap = snap.picked_in(&model);
        let frame = snap.frame(&model).expect("it was just picked");
        for rounded in [[true, true], [true, false], [false, true]] {
            let now = placed(&nested(rounded));
            let after = snap.frame(&now).expect("it follows its rim");
            assert_same(after, frame, &format!("{rounded:?} {:?}", snap.at));
        }
    }
}

/// A 40 x 20 slab, 10 high, whose ends are half circles.
fn slab() -> PersistentData {
    let points = vec![
        (101, -10.0, -10.0),
        (102, 10.0, -10.0),
        (103, 10.0, 10.0),
        (104, -10.0, 10.0),
        (105, 10.0, 0.0),
        (106, -10.0, 0.0),
    ];
    let id = Uuid::from_u128;
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    let arc = |center, start, end| SketchEntity::Arc {
        center: id(center),
        start: id(start),
        end: id(end),
    };
    let entities = vec![
        (110, line(101, 102)),
        (111, arc(105, 102, 103)),
        (112, line(103, 104)),
        (113, arc(106, 104, 101)),
    ];
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(sketch(points, entities)),
    );
    add(&mut pd, 2, extrude(1, 10.0));
    pd
}

#[test]
fn a_snap_on_an_arc_keeps_its_center_when_the_arc_is_rounded() {
    let was = build(&slab());
    let model = placed(&was);
    let [arc, flat, _] = rim_around(&was, [10.0, 0.0, 10.0], 10.0);
    let snap = Snap::new(
        Uuid::from_u128(PIN),
        SnapGeometry::CircleCenter(arc.clone()),
        Some(flat.clone()),
    );
    let snap = snap.picked_in(&model);
    let frame = snap.frame(&model).expect("it was just picked");
    let around: Vec<TopoRef> = (was.shape.edges())
        .map(|e| Shape::from_edge(&e))
        .map(|e| was.names.reference(&e, &was.shape).expect("it has a name"))
        .filter(|e| (e.fingerprint.centroid[2] - 10.0).abs() < 1e-6)
        .collect();
    assert_eq!(around.len(), 4);
    for how in [Break::Fillet(2.0), Break::Chamfer(2.0)] {
        let mut part = slab();
        add(&mut part, 3, how.of(around.clone()));
        let after = snap.frame(&placed(&build(&part)));
        assert_same(
            after.expect("it follows the arc"),
            frame,
            &format!("{how:?}"),
        );
    }
}

#[test]
fn a_snap_on_the_middle_or_end_of_a_straight_edge_is_lost_when_the_edge_is_rounded() {
    let was = build(&slab());
    let edge = (was.shape.edges().map(|e| Shape::from_edge(&e)))
        .map(|e| was.names.reference(&e, &was.shape).expect("it has a name"))
        .find(|e| {
            let c = e.fingerprint.centroid;
            c[0].abs() < 1e-6 && (c[1] + 10.0).abs() < 1e-6 && (c[2] - 10.0).abs() < 1e-6
        })
        .expect("the slab has a straight front");
    let top = rim_around(&was, [10.0, 0.0, 10.0], 10.0)[1].clone();
    let snap = Snap::new(
        Uuid::from_u128(PIN),
        SnapGeometry::EdgeMidpoint(edge.clone()),
        Some(top),
    );
    let snap = snap.picked_in(&placed(&was));
    let mut part = slab();
    add(&mut part, 3, Break::Chamfer(2.0).of(vec![edge]));
    let now = placed(&build(&part));
    assert_eq!(snap.frame(&now), None);
}
