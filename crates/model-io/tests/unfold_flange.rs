//! Flanges the Flange step bends up a plate, laid flat with the reliefs beside them.
#![cfg(not(target_arch = "wasm32"))]
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use model_io::flat::unfold::Unfolded;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use modeling_module::operation::flange::{Flange, FlangePosition, Relief};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::{PI, SQRT_2};
use uuid::Uuid;

const K: f64 = 0.44;
const SIZE: [f64; 2] = [100.0, 60.0];
const THICKNESS: f64 = 2.0;
const RADIUS: f64 = 3.0;
const LENGTH: f64 = 20.0;
const GAP: f64 = 0.5;
/// The middles of the plate's top edges: front, right, back and left.
const TOP: [[f64; 3]; 4] = [
    [50.0, 0.0, 2.0],
    [100.0, 30.0, 2.0],
    [50.0, 60.0, 2.0],
    [0.0, 30.0, 2.0],
];
const POSITIONS: [FlangePosition; 2] = [FlangePosition::Beyond, FlangePosition::Flush];
const ANGLES: [f64; 3] = [45.0, 90.0, 120.0];

fn add(part: &mut PersistentData, id: u128, operation: ModelingOperation) {
    part.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        name: format!("Step {id}"),
        before: None,
        operation,
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
}

/// A plate of [`SIZE`] on the XY plane.
fn plate() -> PersistentData {
    let id = Uuid::from_u128;
    let [x, y] = SIZE;
    let corners = [(0.0, 0.0), (x, 0.0), (x, y), (0.0, y)];
    let sketch = Sketch {
        points: (100..)
            .zip(corners)
            .map(|(point, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                let (start, end) = (id(100 + i), id(100 + (i + 1) % 4));
                (id(200 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let mut part = PersistentData::default();
    add(&mut part, 1, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind { depth: THICKNESS },
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    add(&mut part, 2, ModelingOperation::Extrude(extrude));
    part
}

fn edge_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let edge = built
        .shape
        .edges()
        .find(|edge| {
            let middle = edge.sample(3).expect("the edge has points")[1].clone();
            let apart = [middle.x() - at[0], middle.y() - at[1], middle.z() - at[2]];
            apart.iter().all(|apart| apart.abs() < 1e-3)
        })
        .expect("an edge has its middle there");
    built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("the edge has a name")
}

/// `part` with `flange` on the edges whose middles are `at`, as step `id`.
fn bent(mut part: PersistentData, id: u128, at: &[[f64; 3]], flange: Flange) -> PersistentData {
    let built = part.build();
    let edges = at.iter().map(|at| edge_at(&built, *at)).collect();
    let flange = Flange { edges, ..flange };
    add(&mut part, id, ModelingOperation::Flange(flange));
    part
}

fn flange(angle: f64, position: FlangePosition) -> Flange {
    Flange {
        angle: angle.to_radians(),
        bend_radius: RADIUS,
        length: LENGTH,
        gap: GAP,
        position,
        ..Flange::default()
    }
}

/// Lays `part` flat without a doubt and checks its bends and its area.
fn assert_flat(part: &PersistentData, bends: usize, area: f64) {
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let unfolded = Unfolded::of(&built.shape, None, K).expect("the part lies flat");
    assert!(unfolded.doubts.is_empty(), "{:?}", unfolded.doubts);
    assert_eq!(unfolded.bends.len(), bends);
    // Holes run the other way round.
    let flat: f64 = unfolded.flat.cut.iter().map(|path| path.area()).sum();
    assert!(
        (flat.abs() - area).abs() < 1e-6 * area,
        "{flat} is not {area}"
    );
}

/// How far the bend's outside reaches, the length of the bend laid flat and of the flat part.
fn lengths(flange: &Flange) -> [f64; 3] {
    let reach = (RADIUS + THICKNESS) * (flange.angle / 2.0).tan().min(1.0);
    let bend = K.mul_add(THICKNESS, RADIUS) * flange.angle;
    [reach, bend, LENGTH - reach]
}

fn setback(flange: &Flange) -> f64 {
    match flange.position {
        FlangePosition::Beyond => 0.0,
        FlangePosition::Flush => lengths(flange)[0],
    }
}

const PLATE: f64 = SIZE[0] * SIZE[1];

#[test]
fn a_flange_along_a_whole_edge_lies_flat() {
    for position in POSITIONS {
        for angle in [2.0, 45.0, 90.0, 120.0, 170.0] {
            let flange = flange(angle, position);
            let [_, bend, leg] = lengths(&flange);
            let area = PLATE + 100.0 * (bend + leg - setback(&flange));
            assert_flat(&bent(plate(), 3, &[TOP[0]], flange), 1, area);
        }
    }
}

#[test]
fn a_flange_between_two_reliefs_lies_flat() {
    for relief in [Relief::Square, Relief::Round, Relief::None] {
        for position in POSITIONS {
            if relief == Relief::None && position == FlangePosition::Flush {
                continue;
            }
            for angle in ANGLES {
                let flange = Flange {
                    inset: [20.0, 30.0],
                    relief,
                    ..flange(angle, position)
                };
                let [_, bend, leg] = lengths(&flange);
                let behind = setback(&flange);
                let cut = 2.0 * behind
                    + match relief {
                        Relief::None => 0.0,
                        Relief::Square => 4.0,
                        Relief::Round => 2.0 + PI / 2.0,
                    };
                let area = PLATE + 50.0 * (bend + leg - behind) - 2.0 * cut;
                assert_flat(&bent(plate(), 3, &[TOP[0]], flange), 1, area);
            }
        }
    }
}

#[test]
fn a_tray_lies_flat() {
    for position in POSITIONS {
        for angle in ANGLES {
            let flange = flange(angle, position);
            let ([_, bend, leg], behind) = (lengths(&flange), setback(&flange));
            let (sin, cos) = flange.angle.sin_cos();
            let past = RADIUS * sin - GAP / SQRT_2;
            let mut area = -4.0 * THICKNESS * THICKNESS;
            let [x, y] = SIZE.map(|side| side - 2.0 * behind);
            area += x * y;
            for side in [x, y] {
                area += 2.0 * (side - 2.0 * THICKNESS) * bend;
                area += 2.0 * (side + 2.0 * past + leg * cos) * leg;
            }
            assert_flat(&bent(plate(), 3, &TOP, flange), 4, area);
        }
    }
}

#[test]
fn a_flange_on_a_flange_lies_flat() {
    for (y, up) in [(-3.0, true), (-5.0, false)] {
        let part = bent(plate(), 3, &[TOP[0]], flange(90.0, FlangePosition::Beyond));
        let next = flange(90.0, FlangePosition::Beyond);
        let [_, bend, leg] = lengths(&next);
        let part = bent(part, 4, &[[50.0, y, LENGTH]], next);
        assert_flat(&part, 2, 2.0f64.mul_add(100.0 * (bend + leg), PLATE));
        let unfolded = Unfolded::of(&part.build().shape, None, K).expect("the part lies flat");
        let same_way = unfolded.bends[0].up == unfolded.bends[1].up;
        assert_eq!(same_way, up);
    }
}
