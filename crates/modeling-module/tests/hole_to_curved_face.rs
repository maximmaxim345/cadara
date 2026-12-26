// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip, SketchPoints};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{HoleError, WalkError};
use modeling_module::topo::name::{hole_section, NameTag, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, assert_numbered_apart, rect_sketch};

const BLOCK_SKETCH: u128 = 100;
const BLOCK: u128 = 200;
const ROUND_SKETCH: u128 = 300;
const ROUND: u128 = 400;
const HOLE_SKETCH: u128 = 500;
const HOLE: u128 = 600;

const ACROSS: SketchPlane = SketchPlane::World(Plane::YZ);

const ROUND_RADIUS: f64 = 5.0;
const RADIUS: f64 = 1.0;

/// A circle of radius 5 around the X axis extruded along X from -20 to 20.
fn round(pd: &mut PersistentData, mode: ExtrudeMode) {
    let center = Uuid::from_u128(ROUND_SKETCH + 1);
    let sketch = Sketch {
        plane: ACROSS,
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(ROUND_SKETCH + 2),
            SketchEntity::Circle {
                center,
                radius: ROUND_RADIUS,
            },
        )],
        ..Sketch::default()
    };
    add(pd, ROUND_SKETCH, ModelingOperation::Sketch(sketch));
    extrude(
        pd,
        ROUND,
        ROUND_SKETCH,
        ExtrudeExtent::Symmetric { depth: 40.0 },
        mode,
    );
}

fn extrude(
    pd: &mut PersistentData,
    id: u128,
    sketch: u128,
    extent: ExtrudeExtent,
    mode: ExtrudeMode,
) {
    add(
        pd,
        id,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent,
            picked_mode: Some(mode),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
}

/// A lying shaft of radius 5 around the X axis.
fn shaft() -> PersistentData {
    let mut pd = PersistentData::default();
    round(&mut pd, ExtrudeMode::Add);
    pd
}

/// A block 40 long, 30 wide and 20 high around the X axis.
fn block() -> PersistentData {
    let mut pd = PersistentData::default();
    let bottom = SketchPlane::World(Plane::XY).with_offset(-10.0);
    add(
        &mut pd,
        BLOCK_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            bottom,
            BLOCK_SKETCH + 10,
            (-20.0, -15.0),
            (20.0, 15.0),
        )),
    );
    extrude(
        &mut pd,
        BLOCK,
        BLOCK_SKETCH,
        ExtrudeExtent::Blind { depth: 20.0 },
        ExtrudeMode::Add,
    );
    pd
}

/// The block with a tunnel of radius 5 along the X axis.
fn tunneled_block() -> PersistentData {
    let mut pd = block();
    round(&mut pd, ExtrudeMode::Subtract);
    pd
}

/// The block with its long top edge at y = 15 rounded from y = 10 on.
fn filleted_block() -> PersistentData {
    let mut pd = block();
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            let [x, y, z] = NameRegistry::fingerprint(edge).centroid;
            x.abs() < 1e-6 && (y - 15.0).abs() < 1e-6 && (z - 10.0).abs() < 1e-6
        })
        .expect("the block has the edge");
    let edge = built
        .names
        .reference(&edge, &built.shape)
        .expect("every edge is named");
    add(
        &mut pd,
        ROUND,
        ModelingOperation::Fillet(Fillet {
            radius: ROUND_RADIUS,
            target: FilletTarget::Edges(vec![edge]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    pd
}

/// A sketch across the X axis with points on the Z axis at `heights`, numbered from 1, and the
/// entities `made` from their ids, numbered from 11.
fn on_the_z_axis(
    heights: &[f64],
    made: impl Fn(&dyn Fn(u128) -> Uuid) -> Vec<SketchEntity>,
) -> Sketch {
    let id = |i: u128| Uuid::from_u128(ROUND_SKETCH + i);
    Sketch {
        plane: ACROSS,
        points: (1..)
            .zip(heights)
            .map(|(i, z)| {
                let pos = Point2D::new(0.0, *z);
                (id(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (11..).map(id).zip(made(&id)).collect(),
        ..Sketch::default()
    }
}

/// Like `round`, with a wall of radius 6 on the side of negative y that runs smoothly into the
/// one of radius 5 at the crown.
fn two_walled_round(pd: &mut PersistentData, mode: ExtrudeMode) {
    let sketch = on_the_z_axis(&[ROUND_RADIUS, 0.0, -5.0, -1.0, -7.0], |id| {
        vec![
            SketchEntity::Arc {
                center: id(2),
                start: id(3),
                end: id(1),
            },
            SketchEntity::Arc {
                center: id(4),
                start: id(1),
                end: id(5),
            },
            SketchEntity::Line {
                start: id(5),
                end: id(3),
            },
        ]
    });
    add(pd, ROUND_SKETCH, ModelingOperation::Sketch(sketch));
    let both_ways = ExtrudeExtent::Symmetric { depth: 40.0 };
    extrude(pd, ROUND, ROUND_SKETCH, both_ways, mode);
}

/// The block with a ball of radius 5 cut out of its middle.
fn hollow_block() -> PersistentData {
    let mut pd = block();
    let sketch = on_the_z_axis(&[-ROUND_RADIUS, 0.0, ROUND_RADIUS], |id| {
        vec![
            SketchEntity::Arc {
                center: id(2),
                start: id(1),
                end: id(3),
            },
            SketchEntity::Line {
                start: id(1),
                end: id(3),
            },
        ]
    });
    add(&mut pd, ROUND_SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        ROUND,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(ROUND_SKETCH),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(ROUND_SKETCH),
                    entity: Uuid::from_u128(ROUND_SKETCH + 12),
                },
                flip: false,
                oriented: false,
            }),
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Subtract,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
    );
    pd
}

/// A reference to the first face of the model `accept` takes.
fn face(pd: &PersistentData, accept: impl Fn(&Shape) -> bool) -> TopoRef {
    let built = pd.build();
    let face = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(accept)
        .expect("the model has the face");
    built
        .names
        .reference(&face, &built.shape)
        .expect("every face is named")
}

fn round_face(pd: &PersistentData) -> TopoRef {
    face(pd, |face| {
        face.as_face()
            .is_some_and(|f| f.surface().as_plane().is_none())
    })
}

/// A hole of radius 1 to the round face, on the points at `centers` of a sketch at height `z`.
fn hole_from(pd: &mut PersistentData, z: f64, centers: &[(f64, f64)]) -> Hole {
    let points: Vec<Uuid> = (0..)
        .take(centers.len())
        .map(|i| Uuid::from_u128(HOLE_SKETCH + 1 + i))
        .collect();
    let extent = ExtrudeExtent::UpToFace(Box::new(round_face(pd)));
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY).with_offset(z),
        points: points
            .iter()
            .zip(centers)
            .map(|(id, (x, y))| {
                let pos = Point2D::new(*x, *y);
                (*id, SketchPoint { pos, fixed: false })
            })
            .collect(),
        ..Sketch::default()
    };
    add(pd, HOLE_SKETCH, ModelingOperation::Sketch(sketch));
    Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(HOLE_SKETCH),
            points,
        }),
        extent,
        ..Hole::new(2.0 * RADIUS)
    }
}

/// The volume `hole` removes from `pd`.
fn removed(mut pd: PersistentData, hole: Hole) -> f64 {
    let before = pd.shape().volume();
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_numbered_apart(&built);
    before - built.shape.volume()
}

/// `hole` drilled the other way.
fn flipped(hole: Hole) -> Hole {
    let drill = hole.drill.map(|drill| Drill {
        flipped: true,
        ..drill
    });
    Hole { drill, ..hole }
}

fn failure(mut pd: PersistentData, hole: Hole) -> Vec<WalkError> {
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    pd.build().errors.into_iter().map(|e| e.error).collect()
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-3 * expected,
        "{actual} != {expected}"
    );
}

/// The names of the walls and floors the hole of `built` leaves, in order.
fn hole_faces(built: &BuiltModel) -> Vec<NameTag> {
    let mut tags: Vec<NameTag> = built
        .shape
        .faces()
        .filter_map(|face| built.names.name_of(&Shape::from_face(&face)))
        .filter(|name| name.step == Uuid::from_u128(HOLE))
        .map(|name| name.tag.clone())
        .collect();
    tags.sort_by_key(|tag| format!("{tag:?}"));
    tags
}

#[test]
fn a_hexagon_opens_into_a_tunnel_with_named_flats() {
    let mut pd = tunneled_block();
    let hexagon = Hole {
        kind: HoleKind::Hexagon {
            width: 2.0,
            turn: 0.0,
        },
        ..hole_from(&mut pd, 10.0, &[(0.0, 0.0)])
    };
    let mut drilled = pd.clone();
    add(&mut drilled, HOLE, ModelingOperation::Hole(hexagon.clone()));
    let walls: Vec<NameTag> = (0..6)
        .map(|side| NameTag::HoleWall {
            center: 0,
            section: hole_section::FLAT + side,
        })
        .collect();
    assert_eq!(hole_faces(&drilled.build()), walls);

    // The tunnel's crown falls by y * y / 10 beside its middle, by 0.0278 on average.
    let area = 2.0 * 3.0_f64.sqrt();
    assert_close(removed(pd, hexagon), area * 5.0278);
}

/// The volume over a disc of `radius` up to `height`, which varies across the X axis only.
fn over_disc(radius: f64, height: impl Fn(f64) -> f64) -> f64 {
    let steps = 200_000;
    let width = 2.0 * radius / f64::from(steps);
    (0..steps)
        .map(|i| {
            let y = (f64::from(i) + 0.5).mul_add(width, -radius);
            2.0 * y.mul_add(-y, radius * radius).sqrt() * height(y) * width
        })
        .sum()
}

/// The volume over a disc of `radius` around the axis of the round face up to its crown side.
fn under_round(radius: f64) -> f64 {
    over_disc(radius, |y| {
        y.mul_add(-y, ROUND_RADIUS * ROUND_RADIUS).sqrt()
    })
}

fn circle(radius: f64) -> f64 {
    PI * radius * radius
}

#[test]
fn a_hole_from_a_face_opens_into_the_tunnel_below_it() {
    let pd = tunneled_block();
    let top = [0.0, 0.0, 10.0];
    let hole = Hole {
        plane: SketchPlane::Face {
            reference: Box::new(face(&pd, |face| {
                let centroid = NameRegistry::fingerprint(face).centroid;
                (0..3).all(|i| (centroid[i] - top[i]).abs() < 1e-6)
            })),
            frame_hint: PlaneFrame::new(top, [1.0, 0.0, 0.0]),
        },
        centers: vec![Point2D::new(0.0, 0.0)],
        extent: ExtrudeExtent::UpToFace(Box::new(round_face(&pd))),
        ..Hole::new(2.0 * RADIUS)
    };
    assert_close(
        removed(pd, hole),
        10.0f64.mul_add(circle(RADIUS), -under_round(RADIUS)),
    );
}

#[test]
fn a_hole_that_starts_in_the_material_ends_on_the_far_side_of_a_shaft() {
    let mut pd = shaft();
    let hole = hole_from(&mut pd, 2.0, &[(0.0, 0.0)]);
    assert_close(
        removed(pd, hole),
        2.0f64.mul_add(circle(RADIUS), under_round(RADIUS)),
    );
}

#[test]
fn a_hole_from_outside_a_shaft_goes_through_to_its_far_side() {
    for start in [ROUND_RADIUS, 8.0] {
        let mut pd = shaft();
        let hole = hole_from(&mut pd, start, &[(0.0, 0.0)]);
        assert_close(removed(pd, hole), 2.0 * under_round(RADIUS));
    }
}

#[test]
fn every_hole_ends_where_it_meets_the_face_itself() {
    let mut pd = tunneled_block();
    let hole = hole_from(&mut pd, 10.0, &[(-10.0, 0.0), (10.0, 3.0)]);
    let one = 10.0f64.mul_add(circle(RADIUS), -under_round(RADIUS));
    let both = removed(pd, hole);
    assert!(both > 2.0 * one + 1.0, "{both} is not above twice {one}");
}

#[test]
fn a_counterbore_and_a_countersink_open_a_hole_to_a_round_face() {
    let bore = |depth: f64| HoleKind::Counterbore {
        diameter: 2.0 * RADIUS,
        bore_diameter: 4.0,
        bore_depth: depth,
    };
    let sink = |diameter: f64| HoleKind::Countersink {
        diameter: 2.0 * RADIUS,
        sink_diameter: diameter,
        angle: PI / 2.0,
    };
    let hole = |kind: HoleKind| {
        let mut pd = tunneled_block();
        let hole = hole_from(&mut pd, 10.0, &[(0.0, 0.0)]);
        (pd, Hole { kind, ..hole })
    };
    let straight = 10.0f64.mul_add(circle(RADIUS), -under_round(RADIUS));

    let (pd, bored) = hole(bore(3.0));
    assert_close(
        removed(pd, bored),
        3.0f64.mul_add(circle(2.0) - circle(RADIUS), straight),
    );
    let (pd, sunk) = hole(sink(4.0));
    let cone = PI / 3.0 * (4.0 + 2.0 + 1.0);
    assert_close(removed(pd, sunk), straight + cone - circle(RADIUS));

    // The crown of the tunnel lies 5 below the top, its nearest point to the hole.
    let (pd, bored) = hole(bore(5.05));
    assert_eq!(
        failure(pd, bored),
        [WalkError::Hole(HoleError::BoreTooDeep)]
    );
    let (pd, sunk) = hole(sink(12.1));
    assert_eq!(failure(pd, sunk), [WalkError::Hole(HoleError::SinkTooDeep)]);
}

#[test]
fn a_round_floor_keeps_the_names_of_a_flat_one() {
    let names = |tip: HoleTip| {
        let mut pd = block();
        round(&mut pd, ExtrudeMode::NewBody);
        let hole = hole_from(&mut pd, 10.0, &[(0.0, 0.0)]);
        let drill = hole.drill.map(|drill| Drill { tip, ..drill });
        add(
            &mut pd,
            HOLE,
            ModelingOperation::Hole(Hole { drill, ..hole }),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let mut tags: Vec<NameTag> = built
            .shape
            .faces()
            .filter_map(|face| {
                let name = built.names.name_of(&Shape::from_face(&face))?;
                (name.step == Uuid::from_u128(HOLE)).then(|| name.tag.clone())
            })
            .collect();
        tags.sort();
        tags
    };
    let section = hole_section::BORE;
    let expected = [
        NameTag::HoleWall { center: 0, section },
        NameTag::HoleFloor { center: 0, section },
    ];
    assert_eq!(names(HoleTip::Flat), expected);
    assert_eq!(names(HoleTip::Angle { angle: 2.0 }), expected);
}

#[test]
fn a_round_face_a_hole_does_not_reach_fails_on_the_end_face() {
    let above = |y: f64| {
        let mut pd = tunneled_block();
        let hole = hole_from(&mut pd, 10.0, &[(0.0, y)]);
        failure(pd, hole)
    };
    assert_eq!(above(5.0), [WalkError::Hole(HoleError::MissesEndFace)]);
    assert_eq!(above(10.0), [WalkError::Hole(HoleError::NeverMeetsEndFace)]);

    let mut pd = tunneled_block();
    let hole = hole_from(&mut pd, 10.0, &[(0.0, 0.0)]);
    assert_eq!(
        failure(pd, flipped(hole)),
        [WalkError::Hole(HoleError::EndFaceBehind)]
    );
}

#[test]
fn a_hole_over_the_border_of_two_smooth_walls_ends_on_both() {
    let height = |y: f64| {
        if y < 0.0 {
            y.mul_add(-y, 36.0).sqrt() - 1.0
        } else {
            y.mul_add(-y, 25.0).sqrt()
        }
    };
    for center in [0.0, 0.5, -0.5] {
        let mut pd = block();
        two_walled_round(&mut pd, ExtrudeMode::Subtract);
        let hole = hole_from(&mut pd, 10.0, &[(0.0, center)]);
        let above = over_disc(RADIUS, |y| 10.0 - height(center + y));
        assert_close(removed(pd, hole), above);

        let mut pd = PersistentData::default();
        two_walled_round(&mut pd, ExtrudeMode::Add);
        let up = flipped(hole_from(&mut pd, 2.0, &[(0.0, center)]));
        let below = over_disc(RADIUS, |y| height(center + y) - 2.0);
        assert_close(removed(pd, up), below);
    }
}

#[test]
fn a_hole_partly_under_a_fillet_ends_on_the_flat_face_it_runs_into() {
    for (y, radius) in [(10.0, 1.0), (10.5, 1.0), (12.0, 2.5)] {
        let mut pd = filleted_block();
        let hole = flipped(hole_from(&mut pd, -10.0, &[(0.0, y)]));
        let kind = HoleKind::Simple {
            diameter: 2.0 * radius,
        };
        let hole = Hole { kind, ..hole };
        let all = Hole {
            extent: ExtrudeExtent::ThroughAll,
            ..hole.clone()
        };
        assert_close(removed(pd.clone(), hole), removed(pd, all));
    }

    // Past y = 15 the hole leaves the block, so nothing is left there to end it.
    let mut pd = filleted_block();
    let hole = flipped(hole_from(&mut pd, -10.0, &[(0.0, 14.5)]));
    assert_eq!(
        failure(pd, hole),
        [WalkError::Hole(HoleError::MissesEndFace)]
    );
}

#[test]
fn a_hole_opens_into_a_ball_below_it() {
    let mut pd = hollow_block();
    let hole = hole_from(&mut pd, 10.0, &[(0.0, 0.0)]);
    let chord = ROUND_RADIUS.mul_add(ROUND_RADIUS, -(RADIUS * RADIUS));
    let below_the_top = 2.0 * PI / 3.0 * (ROUND_RADIUS.powi(3) - chord.powf(1.5));
    assert_close(
        removed(pd, hole),
        10.0f64.mul_add(circle(RADIUS), -below_the_top),
    );
}

#[test]
fn a_hole_that_ends_above_the_material_says_so() {
    let mut pd = filleted_block();
    let hole = hole_from(&mut pd, 20.0, &[(0.0, 12.0)]);
    let block_top = face(&pd, |face| {
        (NameRegistry::fingerprint(face).centroid[2] - 10.0).abs() < 1e-6
    });
    let flat = Hole {
        extent: ExtrudeExtent::UpToFace(Box::new(block_top)),
        ..hole.clone()
    };
    for hole in [hole, flat] {
        let mut pd = pd.clone();
        add(&mut pd, HOLE, ModelingOperation::Hole(hole));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let warnings: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(
            warnings,
            ["This hole ends before it reaches any material. Pick an end face behind the material, or pick All."]
        );
    }
}

#[test]
fn a_round_face_that_goes_away_fails_the_hole_to_it() {
    let mut pd = tunneled_block();
    let hole = hole_from(&mut pd, 10.0, &[(0.0, 0.0)]);
    let mut without = PersistentData::default();
    for (id, step) in [BLOCK_SKETCH, BLOCK, HOLE_SKETCH]
        .into_iter()
        .zip(pd.steps().iter().filter(|step| {
            ![ROUND_SKETCH, ROUND]
                .map(Uuid::from_u128)
                .contains(&step.id)
        }))
    {
        assert_eq!(step.id, Uuid::from_u128(id));
        add(&mut without, id, step.operation.clone());
    }
    assert_eq!(
        failure(without, hole),
        [WalkError::Hole(HoleError::MissingEndFace)]
    );
}
