//! Sweeps of a round profile, which needs no sketch.
#![expect(
    clippy::disallowed_methods,
    reason = "expected values come from the platform's math library"
)]

use modeling_module::number::Number;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{
    PathCurve, RoundProfile, Sweep, SweepGuide, SweepOrientation,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use std::f64::consts::{FRAC_PI_2, PI};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const PATH: u128 = 1000;
const SWEEP: u128 = 1001;
const FILLET: u128 = 1002;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A sketch on the plane y = 0 with `points` and `entities`.
fn sketch(points: &[(u128, (f64, f64))], entities: Vec<(u128, SketchEntity)>) -> Sketch {
    Sketch {
        points: points
            .iter()
            .map(|(point, (x, y))| {
                let pos = Point2D::new(*x, *y);
                (id(*point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: entities.into_iter().map(|(e, s)| (id(e), s)).collect(),
        ..rect_sketch(SketchPlane::World(Plane::XZ), 1, (0.0, 0.0), (1.0, 1.0))
    }
}

fn line(start: u128, end: u128) -> SketchEntity {
    SketchEntity::Line {
        start: id(start),
        end: id(end),
    }
}

/// An arc running counterclockwise from `start` to `end`.
fn arc(center: u128, start: u128, end: u128) -> SketchEntity {
    SketchEntity::Arc {
        center: id(center),
        start: id(start),
        end: id(end),
    }
}

/// 30 mm along X, a quarter turn of radius `bend` and 40 mm up.
fn bent_path(bend: f64) -> (Sketch, Vec<Uuid>) {
    let points = [
        (1, (0.0, 0.0)),
        (2, (30.0, 0.0)),
        (3, (30.0, bend)),
        (4, (30.0 + bend, bend)),
        (5, (30.0 + bend, bend + 40.0)),
    ];
    let entities = vec![(10, line(1, 2)), (11, arc(3, 2, 4)), (12, line(4, 5))];
    (sketch(&points, entities), [10, 11, 12].map(id).to_vec())
}

const fn tube(diameter: f64, wall: f64) -> RoundProfile {
    RoundProfile {
        diameter,
        wall: Some(wall),
    }
}

const fn rod(diameter: f64) -> RoundProfile {
    RoundProfile {
        diameter,
        wall: None,
    }
}

fn along(path: &(Sketch, Vec<Uuid>), round: RoundProfile) -> PersistentData {
    swept(
        path,
        Sweep {
            round: Some(round),
            ..Sweep::default()
        },
    )
}

/// `sweep` along the curves of `path`.
fn swept((path, curves): &(Sketch, Vec<Uuid>), sweep: Sweep) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, PATH, ModelingOperation::Sketch(path.clone()));
    let sweep = Sweep {
        path_sketch: id(PATH),
        path: curves.clone(),
        ..sweep
    };
    add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
    pd
}

/// The volume of the only solid and its bounding box, once nothing failed.
#[track_caller]
fn solid(built: &BuiltModel) -> (f64, [f64; 3], [f64; 3]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let solids = built.shape.solids();
    assert_eq!(solids.len(), 1);
    let (min, max) = solids[0].bounding_box().expect("the solid has a size");
    (solids[0].volume(), min, max)
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-3 * expected.abs().max(1.0),
        "{value} instead of {expected}"
    );
}

#[test]
fn a_tube_through_a_bend_has_its_section_times_the_length() {
    let built = along(&bent_path(20.0), tube(10.0, 2.0)).build();
    let (volume, ..) = solid(&built);
    let length = 30.0 + 20.0 * FRAC_PI_2 + 40.0;
    assert_close(volume, PI * (25.0 - 9.0) * length);
    // Outside and inside along three curves, and two ends.
    let faces: Vec<_> = built.shape.faces().collect();
    assert_eq!(faces.len(), 8);
    assert!(faces
        .iter()
        .all(|face| built.names.name_of(&Shape::from_face(face)).is_some()));
}

/// Both ends of these paths lie in the plane of the profile, which must stay on the first.
#[test]
fn a_rod_follows_paths_that_come_back_to_their_start_plane() {
    let half = (
        sketch(
            &[(1, (0.0, 0.0)), (2, (20.0, 0.0)), (3, (10.0, 0.0))],
            vec![(10, arc(3, 2, 1))],
        ),
        vec![id(10)],
    );
    let (volume, min, max) = solid(&along(&half, rod(4.0)).build());
    assert_close(volume, PI * 4.0 * PI * 10.0);
    assert!(
        min[2].abs() < 0.1 && (max[2] - 12.0).abs() < 0.1,
        "{min:?} {max:?}"
    );

    let hook = (
        sketch(
            &[
                (1, (0.0, 0.0)),
                (2, (0.0, 30.0)),
                (3, (10.0, 30.0)),
                (4, (20.0, 30.0)),
                (5, (20.0, 0.0)),
            ],
            vec![(10, line(1, 2)), (11, arc(3, 4, 2)), (12, line(4, 5))],
        ),
        [10, 11, 12].map(id).to_vec(),
    );
    let (volume, min, max) = solid(&along(&hook, rod(4.0)).build());
    assert_close(volume, PI * 4.0 * (60.0 + PI * 10.0));
    assert!(
        min[2].abs() < 0.1 && (max[2] - 42.0).abs() < 0.1,
        "{min:?} {max:?}"
    );
}

#[test]
fn a_ring_closes_around_a_circle() {
    let center = [(1, (0.0, 0.0))];
    let circle = SketchEntity::Circle {
        center: id(1),
        radius: 15.0,
    };
    let path = (sketch(&center, vec![(10, circle)]), vec![id(10)]);
    let (volume, ..) = solid(&along(&path, tube(6.0, 1.0)).build());
    assert_close(volume, PI * (9.0 - 4.0) * 2.0 * PI * 15.0);
}

#[test]
fn sizes_that_leave_no_rod_or_tube_say_so() {
    for (round, expected) in [
        (rod(0.0), ProfileError::ZeroDiameter),
        (rod(-1.0), ProfileError::ZeroDiameter),
        (tube(10.0, 0.0), ProfileError::ZeroWall),
        (tube(10.0, 5.0), ProfileError::WallFillsTube),
        (tube(10.0, 7.0), ProfileError::WallFillsTube),
    ] {
        let built = along(&bent_path(20.0), round).build();
        let errors: Vec<_> = built.errors.iter().map(|e| e.error.clone()).collect();
        assert_eq!(errors, [WalkError::Profile(expected)], "{round:?}");
    }
}

#[test]
fn a_bend_tighter_than_the_rod_says_so() {
    for (bend, builds) in [(5.5, true), (4.5, false), (2.0, false)] {
        for round in [rod(10.0), tube(10.0, 1.0)] {
            let built = along(&bent_path(bend), round).build();
            let errors: Vec<_> = built.errors.iter().map(|e| e.error.clone()).collect();
            let expected = WalkError::Profile(ProfileError::SweepSelfIntersects);
            let expected = if builds { vec![] } else { vec![expected] };
            assert_eq!(errors, expected, "bend {bend}, {round:?}");
        }
    }
}

/// What the dialog hides for a round profile stays saved and changes nothing.
#[test]
fn a_round_profile_reads_neither_the_sketch_nor_its_options() {
    let path = bent_path(20.0);
    let plain = solid(&along(&path, rod(4.0)).build());
    let sweep = Sweep {
        profile_sketch: id(77),
        regions: RegionSelection::Regions(Vec::new()),
        path_sketch: id(PATH),
        orientation: SweepOrientation::Parallel,
        twist: 1.0,
        taper: 0.1,
        guide: Some(SweepGuide::default()),
        round: Some(rod(4.0)),
        ..Sweep::default()
    };
    assert_eq!(solid(&swept(&path, sweep.clone()).build()), plain);
    let operation = ModelingOperation::Sweep(sweep.clone());
    assert_eq!(operation.consumed_sketches(), [id(PATH)]);
    let drawn = ModelingOperation::Sweep(Sweep {
        round: None,
        ..sweep
    });
    assert!(drawn.consumed_sketches().contains(&id(77)));
}

#[test]
fn a_fillet_on_the_end_of_a_tube_holds_when_its_sizes_change() {
    let path = bent_path(20.0);
    let built = along(&path, tube(10.0, 2.0)).build();
    let end = built
        .shape
        .edges()
        .find(|edge| {
            let middle = edge.centroid().expect("an edge has a middle");
            middle.x().abs() < 1e-6 && edge.circle_radius().is_some_and(|r| (r - 5.0).abs() < 1e-6)
        })
        .expect("the tube starts with a circle");
    let edge = built
        .names
        .reference(&Shape::from_edge(&end), &built.shape)
        .expect("every edge has a name");
    let fillet = Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(vec![edge]),
        end: None,
        more_sets: Vec::new(),
    };
    for round in [tube(10.0, 2.0), tube(16.0, 1.0), rod(12.0)] {
        let mut pd = along(&path, round);
        let sharp = solid(&pd.build()).0;
        add(&mut pd, FILLET, ModelingOperation::Fillet(fillet.clone()));
        let cut = sharp - solid(&pd.build()).0;
        // Around a circle of radius r, the rounding of a square corner takes (1 - pi/4) of its square.
        let expected = (1.0 - PI / 4.0) * 0.25 * PI * round.diameter;
        assert!(
            (cut - expected).abs() < 0.05 * expected,
            "{cut} instead of {expected}"
        );
    }
}

/// Where the end named `side` lies.
#[track_caller]
fn end(built: &BuiltModel, side: CapSide) -> [f64; 3] {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let cap = built.shape.faces().map(|f| Shape::from_face(&f)).find(|f| {
        built.names.name_of(f).is_some_and(|name| {
            matches!(&name.tag, NameTag::ExtrudeCap { side: s, .. } if *s == side)
                && name.step == id(SWEEP)
        })
    });
    let cap = cap.expect("the end has a name");
    NameRegistry::fingerprint(&cap).centroid
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
}

/// A rod along `curves` in every order they can be stored in starts in one place, and a fillet
/// around its start stays there. Gives that place.
#[track_caller]
fn assert_starts_in_one_place(base: &PersistentData, curves: &[PathCurve]) -> [f64; 3] {
    let rod_along = |curves: Vec<PathCurve>| {
        let mut sweep = Sweep {
            round: Some(rod(4.0)),
            mode: ExtrudeMode::NewBody,
            ..Sweep::default()
        };
        sweep.set_path_curves(curves);
        let mut pd = base.clone();
        add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
        pd
    };
    let rims = |built: &BuiltModel, at: [f64; 3]| -> Vec<Shape> {
        (built.shape.edges())
            .filter(|edge| edge.circle_radius().is_some_and(|r| (r - 2.0).abs() < 1e-6))
            .filter(|edge| {
                edge.centroid()
                    .is_some_and(|c| near([c.x(), c.y(), c.z()], at))
            })
            .map(|edge| Shape::from_edge(&edge))
            .collect()
    };
    let built = rod_along(curves.to_vec()).build();
    let start = end(&built, CapSide::Start);
    let first = rims(&built, start);
    let fillet = Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(vec![built
            .names
            .reference(&first[0], &built.shape)
            .expect("every edge has a name")]),
        end: None,
        more_sets: Vec::new(),
    };
    let backward = curves.iter().rev().cloned().collect();
    let mut turned = curves.to_vec();
    turned.rotate_left(1);
    for order in [curves.to_vec(), backward, turned] {
        let mut pd = rod_along(order);
        let built = pd.build();
        assert!(near(end(&built, CapSide::Start), start), "{start:?}");
        let other = end(&built, CapSide::End);
        add(&mut pd, FILLET, ModelingOperation::Fillet(fillet.clone()));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(rims(&built, start).is_empty(), "the fillet moved");
        assert!(!rims(&built, other).is_empty(), "the fillet moved");
    }
    start
}

fn in_sketch(curves: &[Uuid]) -> Vec<PathCurve> {
    (curves.iter())
        .map(|curve| PathCurve::Sketch {
            sketch: id(PATH),
            curve: *curve,
        })
        .collect()
}

#[test]
fn a_rod_along_a_sketch_starts_at_the_same_end_in_every_pick_order() {
    let (mut path, curves) = bent_path(20.0);
    // Both lines are drawn from the bend outward, as in a path drawn from its middle.
    path.entities[0].1 = line(2, 1);
    let mut pd = PersistentData::default();
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    let start = assert_starts_in_one_place(&pd, &in_sketch(&curves));
    assert!(near(start, [0.0; 3]), "{start:?}");
}

/// Edges get a new id with every pick, so the rod starts by what they are named.
#[test]
fn a_rod_along_edges_starts_at_the_same_end_in_every_pick_order() {
    let mut pd = PersistentData::default();
    let base = rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (60.0, 40.0));
    add(&mut pd, 2000, ModelingOperation::Sketch(base));
    add(
        &mut pd,
        2001,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(2000),
            extent: ExtrudeExtent::Blind { depth: 20.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    let edges = |pd: &PersistentData, keep: &dyn Fn([f64; 3]) -> bool| -> Vec<TopoRef> {
        let built = pd.build();
        (built.shape.edges())
            .filter(|edge| edge.centroid().is_some_and(|c| keep([c.x(), c.y(), c.z()])))
            .filter_map(|edge| {
                built
                    .names
                    .reference(&Shape::from_edge(&edge), &built.shape)
            })
            .fold(Vec::new(), |mut found, edge| {
                if !found.contains(&edge) {
                    found.push(edge);
                }
                found
            })
    };
    let corner = edges(&pd, &|at| near(at, [60.0, 0.0, 10.0]));
    let rounding = Fillet {
        radius: 5.0,
        target: FilletTarget::Edges(corner),
        end: None,
        more_sets: Vec::new(),
    };
    add(&mut pd, 2002, ModelingOperation::Fillet(rounding));
    let front = edges(&pd, &|[_, y, z]| y < 1e-6 && z > 19.999);
    let rim = pd.build().edge_chain(&front[0]);
    assert_eq!(rim.len(), 3);
    let picked = || -> Vec<PathCurve> {
        (rim.iter())
            .map(|edge| PathCurve::Edge {
                id: Uuid::new_v4(),
                reference: Box::new(edge.clone()),
            })
            .collect()
    };
    let start = assert_starts_in_one_place(&pd, &picked());
    // One edge alone, whose ends differ by the faces around them.
    let alone = assert_starts_in_one_place(&pd, &picked()[..1]);
    for _ in 0..5 {
        assert!(near(assert_starts_in_one_place(&pd, &picked()), start));
        assert!(near(assert_starts_in_one_place(&pd, &picked()[..1]), alone));
    }
}

#[test]
fn the_dialog_numbers_follow_the_profile() {
    let mut operation = ModelingOperation::Sweep(Sweep::default());
    assert_eq!(*Number::of(&operation), [Number::Taper, Number::Twist]);
    let set = |operation: &mut ModelingOperation, round| {
        if let ModelingOperation::Sweep(sweep) = operation {
            sweep.round = Some(round);
        }
    };
    set(&mut operation, rod(8.0));
    assert_eq!(*Number::of(&operation), [Number::Diameter]);
    assert_eq!(Number::Thickness.get(&operation), None);
    set(&mut operation, tube(8.0, 1.5));
    assert_eq!(
        *Number::of(&operation),
        [Number::Diameter, Number::Thickness]
    );
    Number::Diameter.set(&mut operation, 9.0);
    Number::Thickness.set(&mut operation, 2.5);
    assert_eq!(Number::Diameter.get(&operation), Some(9.0));
    assert_eq!(Number::Thickness.get(&operation), Some(2.5));
    assert!(!Number::Diameter.accepts(0.0) && !Number::Thickness.accepts(0.0));
}

#[test]
fn a_round_profile_is_one_change() {
    let mut sweep = Sweep::default();
    let target = Sweep {
        round: Some(tube(6.0, 1.0)),
        ..Sweep::default()
    };
    let changes = sweep.changes_to(&target);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].undo_name(), "Set round profile");
    for change in changes {
        sweep.apply_change(change);
    }
    assert_eq!(sweep, target);
    let saved = serde_json::to_value(Sweep::default()).expect("a sweep serializes");
    assert!(saved.get("round").is_none(), "older sweeps read the same");
}

#[test]
fn the_size_handles_sit_at_the_start_of_the_path() {
    let (path, curves) = bent_path(20.0);
    let backward = curves.iter().rev().copied().collect();
    for curves in [curves, backward] {
        handles_sit_at_the_start((path.clone(), curves));
    }
}

fn handles_sit_at_the_start((mut path, curves): (Sketch, Vec<Uuid>)) {
    // Both ends of the path are the last point of their line.
    path.entities[0].1 = line(2, 1);
    let mut pd = PersistentData::default();
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    let sweep = Sweep {
        path_sketch: id(PATH),
        path: curves,
        round: Some(tube(10.0, 2.0)),
        ..Sweep::default()
    };
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: id(SWEEP),
                name: String::new(),
                operation: ModelingOperation::Sweep(sweep),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                piece_marks: vec![],
                joins_touching: true,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    let preview = built.preview.expect("the session previews its draft");
    let tip = |anchor: &HandleAnchor, value: f64| match anchor {
        HandleAnchor::Arrow { origin, direction } => {
            [0, 1, 2].map(|i| direction[i].mul_add(value, origin[i]))
        }
        other => panic!("{other:?} is no arrow"),
    };
    let diameter = preview.handle.expect("the diameter has a handle");
    let center = tip(&diameter, 0.0);
    assert!(near(center, [0.0; 3]), "{center:?}");
    let distance = |a: [f64; 3]| {
        let square: f64 = (0..3).map(|i| (a[i] - center[i]).powi(2)).sum();
        square.sqrt()
    };
    assert_close(distance(tip(&diameter, 10.0)), 5.0);
    let [(Number::Thickness, wall)] = &preview.number_handles[..] else {
        panic!("{:?}", preview.number_handles);
    };
    assert_close(distance(tip(wall, 2.0)), 3.0);
}
