//! The numbers that keep flanges on the pieces of a split edge apart. Each case replays the stored changes
//! of a part, as opening a project does.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::flange::{Flange, FlangeChange};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Plane, PlaneFrame, Point2D, SketchChange, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{TopoName, TopoRef};
use module::DataSection;
use occara::shape::{PointState, Shape};
use std::collections::HashMap;
use uuid::Uuid;

mod common;
use common::rect_sketch;

const PLATE: u128 = 10;
const FLANGE: u128 = 500;
const HOLE: u128 = 600;

fn create(id: u128, operation: ModelingOperation) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        folder: None,
        joins_touching: true,
    })
}

fn block(
    log: &mut Vec<ModelingTransaction>,
    base: u128,
    (min, max): ((f64, f64), (f64, f64)),
    mode: ExtrudeMode,
) {
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), base * 1000, min, max);
    log.push(create(base, ModelingOperation::Sketch(sketch)));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(base),
        extent: ExtrudeExtent::Blind { depth: 2.0 },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    log.push(create(base + 1, ModelingOperation::Extrude(extrude)));
}

/// A plate 100 wide whose front edge notches of 10 split at `notches`, their middles.
fn plate(notches: &[f64]) -> Vec<ModelingTransaction> {
    let mut log = Vec::new();
    let corners = ((0.0, 0.0), (100.0, 60.0));
    block(&mut log, PLATE, corners, ExtrudeMode::Add);
    for (base, x) in (20..).step_by(10).zip(notches) {
        let corners = ((x - 5.0, 0.0), (x + 5.0, 10.0));
        block(&mut log, base, corners, ExtrudeMode::Subtract);
    }
    log
}

/// Makes the plate run from `left` to `right`.
fn widen(left: f64, right: f64) -> Vec<ModelingTransaction> {
    [(left, 0.0), (right, 0.0), (right, 60.0), (left, 60.0)]
        .into_iter()
        .zip(PLATE * 1000..)
        .map(|((x, y), point)| ModelingTransaction::Edit {
            step_id: Uuid::from_u128(PLATE),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(point),
                pos: Point2D::new(x, y),
            }),
        })
        .collect()
}

fn replay(log: &[ModelingTransaction]) -> PersistentData {
    let mut pd = PersistentData::default();
    for transaction in log {
        pd.apply(transaction.clone());
    }
    pd
}

/// The front edge of the plate that ends or runs at `x`, as a pick in the part of `log` without a flange.
fn piece(log: &[ModelingTransaction], x: f64) -> TopoRef {
    let of_plate = |transaction: &&ModelingTransaction| match transaction {
        ModelingTransaction::Create(step) => step.id.as_u128() < FLANGE,
        ModelingTransaction::Edit { step_id, .. } => step_id.as_u128() < FLANGE,
        _ => false,
    };
    let log: Vec<_> = log.iter().filter(of_plate).cloned().collect();
    let built = replay(&log).build();
    let mut edges = built.shape.edges().filter(|edge| {
        let points = edge.sample(3).expect("the edge has points");
        points
            .iter()
            .all(|p| p.y().abs() < 1e-6 && (p.z() - 2.0).abs() < 1e-6)
            && points[0].x().min(points[2].x()) < x
            && points[0].x().max(points[2].x()) > x
    });
    let edge = Shape::from_edge(&edges.next().expect("a piece of the edge is there"));
    built
        .names
        .reference(&edge, &built.shape)
        .expect("the edge has a name")
}

fn flange_on(edges: Vec<TopoRef>) -> ModelingTransaction {
    create(
        FLANGE,
        ModelingOperation::Flange(Flange {
            edges,
            length: 20.0,
            ..Flange::default()
        }),
    )
}

fn set_edges(edges: &[&TopoRef]) -> ModelingTransaction {
    let edges = edges.iter().map(|edge| (*edge).clone()).collect();
    ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FLANGE),
        change: ModelingChange::Flange(FlangeChange::SetEdges(edges)),
    }
}

/// A hole through the flat part of the flange that stands at `x` in the part of `log`.
fn hole_at(log: &[ModelingTransaction], x: f64) -> ModelingTransaction {
    let built = replay(log).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // The inside of the flat part, 2 in front of the plate.
    let (reference, middle) = built
        .shape
        .faces()
        .filter_map(|face| {
            built
                .names
                .reference(&Shape::from_face(&face), &built.shape)
        })
        .map(|face| {
            let middle = face.fingerprint.centroid;
            (face, middle)
        })
        .find(|(_, at)| (at[1] + 2.0).abs() < 1e-6 && at[2] > 4.0 && (at[0] - x).abs() < 25.0)
        .expect("a flange stands there");
    create(
        HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::Face {
                reference: Box::new(reference),
                frame_hint: PlaneFrame::new(middle, [1.0, 0.0, 0.0]),
            },
            centers: vec![Point2D::new(0.0, 0.0)],
            ..Hole::new(3.0)
        }),
    )
}

/// Whether the part says that the pick of the hole is lost or was repaired.
fn told(built: &BuiltModel) -> bool {
    let hole = Uuid::from_u128(HOLE);
    built.errors.iter().any(|error| error.step == hole)
        || built.warnings.iter().any(|warning| warning.step == hole)
}

/// Whether the flange above `x` has a hole there.
fn drilled(built: &BuiltModel, x: f64) -> bool {
    let points: Vec<[f64; 3]> = (0..=12).map(|i| [x, -3.0, 6.0 + f64::from(i)]).collect();
    let states = built.shape.classify_points(&points, 1e-7).expect("points");
    states.contains(&PointState::Outside)
}

#[test]
fn a_piece_picked_in_place_of_another_leaves_the_hole_of_the_first() {
    let mut log = plate(&[50.0]);
    let (a, b) = (piece(&log, 20.0), piece(&log, 80.0));
    assert_eq!(a.name, b.name);
    log.push(flange_on(vec![a.clone()]));
    log.push(hole_at(&log, 22.5));
    let built = replay(&log).build();
    assert!(!told(&built) && drilled(&built, 22.5));
    log.push(set_edges(&[&b]));
    assert!(told(&replay(&log).build()));
    // The first one picked again gets its hole back.
    log.push(set_edges(&[&b, &a]));
    let built = replay(&log).build();
    assert!(!told(&built) && drilled(&built, 22.5) && !drilled(&built, 77.5));
}

#[test]
fn pieces_picked_again_the_other_way_round_do_not_swap_their_holes() {
    let mut log = plate(&[50.0]);
    let (a, b) = (piece(&log, 20.0), piece(&log, 80.0));
    log.push(flange_on(vec![a.clone(), b.clone()]));
    log.push(hole_at(&log, 22.5));
    log.extend(widen(-20.0, 120.0));
    let (wide_a, wide_b) = (piece(&log, 20.0), piece(&log, 80.0));
    assert!(wide_a != a && wide_b != b && wide_a.name == a.name);
    log.push(set_edges(&[&wide_b, &wide_a]));
    assert!(told(&replay(&log).build()));
    // Also when the edges were cleared in a step of their own.
    let last = log.len() - 1;
    log.insert(last, set_edges(&[]));
    assert!(told(&replay(&log).build()));
}

#[test]
fn edges_two_people_set_apart_from_each_other_get_numbers_of_their_own() {
    let mut log = plate(&[33.0, 66.0]);
    let [a, b, c] = [14.0, 50.0, 85.0].map(|x| piece(&log, x));
    log.push(flange_on(vec![a.clone()]));
    log.push(set_edges(&[&a, &b]));
    log.push(hole_at(&log, 50.0));
    let built = replay(&log).build();
    assert!(!told(&built) && drilled(&built, 49.5));
    // The other one hadn't seen B.
    log.push(set_edges(&[&a, &c]));
    assert!(told(&replay(&log).build()));
}

#[test]
fn one_of_three_pieces_picked_again_does_not_take_the_hole_of_another() {
    let mut log = plate(&[33.0, 66.0]);
    let [a, b, c] = [14.0, 50.0, 85.0].map(|x| piece(&log, x));
    log.push(flange_on(vec![a.clone(), b.clone(), c.clone()]));
    log.push(hole_at(&log, 14.0));
    log.push(set_edges(&[&c]));
    assert!(told(&replay(&log).build()));
    log.push(set_edges(&[&c, &b]));
    assert!(told(&replay(&log).build()));
    log.push(set_edges(&[&c, &b, &a]));
    let built = replay(&log).build();
    assert!(!told(&built) && drilled(&built, 14.0) && !drilled(&built, 49.5));
}

/// The names the flanges of the part are made after, each with its pick.
fn names(pd: &PersistentData) -> Vec<((TopoName, u32), TopoRef)> {
    let step = pd.steps().iter().find(|s| s.id.as_u128() == FLANGE);
    let Some(ModelingOperation::Flange(flange)) = step.map(|step| &step.operation) else {
        panic!("the part has a flange");
    };
    let numbers = flange.numbers();
    assert_eq!(numbers.len(), flange.edges.len());
    let edges = flange.edges.iter().zip(numbers);
    edges
        .map(|(edge, number)| ((edge.name.clone(), number), edge.clone()))
        .collect()
}

#[test]
fn an_edge_that_did_not_change_keeps_its_number_when_another_gets_its_name() {
    let log = plate(&[50.0]);
    let (a, b) = (piece(&log, 20.0), piece(&log, 80.0));
    // A pick from when the edge had another name.
    let mut old = a.clone();
    old.name.step = Uuid::from_u128(PLATE);
    for edges in [vec![old.clone(), b.clone()], vec![b.clone(), old.clone()]] {
        let mut pd = replay(&log);
        pd.apply(flange_on(edges));
        assert!(names(&pd).iter().all(|((_, number), _)| *number == 0));
        pd.apply(ModelingTransaction::ReplaceReferences {
            step_id: Uuid::from_u128(FLANGE),
            replacements: vec![(old.clone(), a.clone())],
        });
        for ((_, number), edge) in names(&pd) {
            assert_eq!(number, u32::from(edge == a));
        }
    }
}

#[test]
fn no_name_ever_stands_for_two_pieces() {
    const NOTCHES: [f64; 3] = [25.0, 50.0, 75.0];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % n as u64).expect("a small number")
    };
    // Each piece as a pick in plates of three thicknesses.
    let first = [10.0, 37.0, 62.0, 90.0].map(|x| piece(&plate(&NOTCHES), x));
    let picks = [0.0, 0.5, 1.0].map(|thicker| {
        first.clone().map(|mut pick| {
            pick.fingerprint.centroid[2] += thicker;
            pick
        })
    });
    let piece_of = |pick: &TopoRef| {
        let places = picks.iter().map(|size| size.iter().position(|p| p == pick));
        places.flatten().next().expect("a pick of the plate")
    };
    for _ in 0..300 {
        let mut pd = replay(&plate(&NOTCHES));
        pd.apply(flange_on(vec![picks[0][random(4)].clone()]));
        let mut given: HashMap<(TopoName, u32), usize> = HashMap::new();
        for _ in 0..30 {
            let size = random(3);
            let mut edges: Vec<TopoRef> = names(&pd).into_iter().map(|(_, edge)| edge).collect();
            match random(4) {
                0 if !edges.is_empty() => {
                    edges.remove(random(edges.len()));
                    pd.apply(set_edges(&edges.iter().collect::<Vec<_>>()));
                }
                1 if !edges.is_empty() => {
                    // Looks right on a pick of another size.
                    let from = edges[random(edges.len())].clone();
                    let to = picks[size][piece_of(&from)].clone();
                    pd.apply(ModelingTransaction::ReplaceReferences {
                        step_id: Uuid::from_u128(FLANGE),
                        replacements: vec![(from, to)],
                    });
                }
                2 => pd.apply(set_edges(&[])),
                _ => {
                    let new = random(4);
                    if edges.iter().all(|edge| piece_of(edge) != new) {
                        edges.insert(random(edges.len() + 1), picks[size][new].clone());
                    }
                    pd.apply(set_edges(&edges.iter().collect::<Vec<_>>()));
                }
            }
            let now = names(&pd);
            for (i, (name, edge)) in now.iter().enumerate() {
                assert!(now[..i].iter().all(|(other, _)| other != name));
                let piece = piece_of(edge);
                assert_eq!(*given.entry(name.clone()).or_insert(piece), piece);
            }
        }
    }
}
