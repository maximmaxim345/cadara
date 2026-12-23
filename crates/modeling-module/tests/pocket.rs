//! Holes that are not round: hexagons for nuts and D shapes for shafts.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::number::Number;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip, SketchPoints};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::HoleError;
use modeling_module::topo::name::{hole_section, NameTag, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::{PointState, Shape};
use std::collections::BTreeSet;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const HOLE: u128 = 3;
const DEPTH: f64 = 4.0;

/// A plate `size` wide and long on XY, 10 mm thick.
fn plate(size: (f64, f64)) -> PersistentData {
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), size);
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    pd
}

fn face_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let face = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|face| {
            let c = NameRegistry::fingerprint(face).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the plate has a face there");
    built
        .names
        .reference(&face, &built.shape)
        .expect("every face is named")
}

/// A pocket of `kind` at `center` on the top of a plate `size` wide and long, framed in its corner.
fn pocket(pd: &PersistentData, size: (f64, f64), kind: HoleKind, center: Point2D) -> Hole {
    let top = face_at(&pd.build(), [size.0 / 2.0, size.1 / 2.0, 10.0]);
    Hole {
        plane: SketchPlane::Face {
            reference: Box::new(top),
            frame_hint: PlaneFrame::new([0.0, 0.0, 10.0], [1.0, 0.0, 0.0]),
        },
        centers: vec![center],
        kind,
        extent: ExtrudeExtent::Blind { depth: DEPTH },
        ..Hole::new(5.0)
    }
}

fn build(pd: &mut PersistentData, hole: Hole) -> BuiltModel {
    add(pd, HOLE, ModelingOperation::Hole(hole));
    pd.build()
}

/// The names of the walls and floors the hole leaves.
fn sections(built: &BuiltModel) -> BTreeSet<(bool, u8)> {
    built
        .shape
        .faces()
        .filter_map(|f| {
            built
                .names
                .name_of(&Shape::from_face(&f))
                .and_then(|n| match n.tag {
                    NameTag::HoleWall { section, .. } => Some((false, section)),
                    NameTag::HoleFloor { section, .. } => Some((true, section)),
                    _ => None,
                })
        })
        .collect()
}

/// The area `kind` cuts into its face.
fn area(kind: HoleKind) -> f64 {
    match kind {
        HoleKind::Hexagon { width, .. } => 3.0_f64.sqrt() / 2.0 * width * width,
        HoleKind::DShaft { diameter, flat, .. } => {
            let radius = diameter / 2.0;
            let reach = flat - radius;
            let cut = radius * radius * (reach / radius).acos()
                - reach * (radius * radius - reach * reach).sqrt();
            PI * radius * radius - cut
        }
        _ => unreachable!("only pockets are measured here"),
    }
}

/// Whether `offset` from its center, in the plane, lies inside `kind` lined up with `along`.
fn cuts(kind: HoleKind, along: f64, offset: [f64; 2]) -> bool {
    let flat = |turn: f64, side: f64| {
        let toward = along + PI / 2.0 + turn + side * PI / 3.0;
        offset[0] * toward.cos() + offset[1] * toward.sin()
    };
    match kind {
        HoleKind::Hexagon { width, turn } => {
            (0..6).all(|side| flat(turn, f64::from(side)) < width / 2.0)
        }
        HoleKind::DShaft {
            diameter,
            flat: across,
            turn,
        } => {
            offset[0].hypot(offset[1]) < diameter / 2.0 && flat(turn, 0.0) < across - diameter / 2.0
        }
        _ => unreachable!("only pockets are measured here"),
    }
}

#[test]
fn pockets_cut_their_outline_at_every_size_turn_and_place() {
    let size = (60.0, 40.0);
    let mut kinds = Vec::new();
    for turn in [0.0, 17.0, -30.0, 60.0, 200.0, 359.0] {
        let turn = f64::to_radians(turn);
        kinds.extend([4.3, 8.3, 13.3].map(|width| HoleKind::Hexagon { width, turn }));
        for (diameter, flat) in [(3.25, 2.75), (6.25, 4.75), (8.25, 3.0), (8.0, 0.5)] {
            kinds.push(HoleKind::DShaft {
                diameter,
                flat,
                turn,
            });
        }
    }
    for (i, kind) in (0u8..).zip(kinds) {
        let (center, lined) = match i % 3 {
            0 => (Point2D::new(10.0, 10.0), None),
            1 => (Point2D::new(31.7, 22.2), Some(0.4_f64)),
            _ => (Point2D::new(49.0, 29.0), Some(-1.2)),
        };
        let mut pd = plate(size);
        let mut hole = pocket(&pd, size, kind, center);
        hole.along = lined.map(|angle| Box::new(Point2D::new(angle.cos(), angle.sin())));
        let built = build(&mut pd, hole);
        assert!(built.errors.is_empty(), "{kind:?}: {:?}", built.errors);
        let left = size.0 * size.1 * 10.0 - area(kind) * DEPTH;
        let volume = built.shape.volume();
        assert!(
            (volume - left).abs() < 1e-6 * left,
            "{kind:?} at {center:?}"
        );

        let mut offsets = Vec::new();
        for x in -9..=9 {
            for y in -9..=9 {
                offsets.push([
                    f64::from(x).mul_add(0.83, 0.011),
                    f64::from(y).mul_add(0.83, 0.007),
                ]);
            }
        }
        let points: Vec<[f64; 3]> = offsets
            .iter()
            .map(|[x, y]| [center.x + x, center.y + y, 10.0 - DEPTH / 2.0])
            .collect();
        let states = built
            .shape
            .classify_points(&points, 1e-7)
            .expect("the plate is a solid");
        for (offset, state) in offsets.into_iter().zip(states) {
            let expected = if cuts(kind, lined.unwrap_or(0.0), offset) {
                PointState::Outside
            } else {
                PointState::Inside
            };
            assert_eq!(state, expected, "{kind:?} at {offset:?}");
        }
    }
}

#[test]
fn a_picked_wall_holds_through_another_size_and_turn() {
    let size = (60.0, 40.0);
    let at = Point2D::new(30.0, 20.0);
    for (from, to, flats) in [
        (
            HoleKind::Hexagon {
                width: 5.8,
                turn: 0.0,
            },
            HoleKind::Hexagon {
                width: 13.3,
                turn: 2.0,
            },
            6,
        ),
        (
            HoleKind::DShaft {
                diameter: 5.25,
                flat: 4.75,
                turn: 0.0,
            },
            HoleKind::DShaft {
                diameter: 8.25,
                flat: 3.0,
                turn: -2.5,
            },
            1,
        ),
    ] {
        let mut pd = plate(size);
        let mut hole = pocket(&pd, size, from, at);
        let before = build(&mut pd, hole.clone());
        let mut expected: BTreeSet<(bool, u8)> = (0..flats)
            .map(|side| (false, hole_section::FLAT + side))
            .collect();
        expected.insert((true, hole_section::BORE));
        if flats == 1 {
            expected.insert((false, hole_section::BORE));
        }
        assert_eq!(sections(&before), expected);

        hole.kind = to;
        let mut changed = plate(size);
        let after = build(&mut changed, hole);
        for face in before.shape.faces().map(|f| Shape::from_face(&f)) {
            let Some(reference) = before.names.reference(&face, &before.shape) else {
                panic!("every face is named");
            };
            let held = after.names.resolve_single(&reference);
            let name = held.and_then(|face| after.names.name_of(face));
            assert_eq!(name, before.names.name_of(&face));
        }
    }
}

#[test]
fn a_pocket_lines_up_with_the_longest_straight_edge_of_its_face() {
    let nut = HoleKind::Hexagon {
        width: 5.8,
        turn: 0.0,
    };
    for (size, along) in [
        ((60.0, 40.0), Point2D::new(1.0, 0.0)),
        ((40.0, 60.0), Point2D::new(0.0, 1.0)),
        ((40.0, 40.0), Point2D::new(1.0, 0.0)),
    ] {
        let pd = plate(size);
        let hole = pocket(&pd, size, nut, Point2D::new(20.0, 20.0));
        let found = pd
            .build()
            .pocket_along(&hole, pd.steps())
            .expect("the plate has straight edges");
        assert!(
            (found.x - along.x).abs() < 1e-9 && (found.y - along.y).abs() < 1e-9,
            "{size:?}: {found:?}"
        );
    }
}

#[test]
fn pockets_at_sketch_points_line_up_with_the_face_under_the_sketch() {
    let size = (40.0, 60.0);
    let mut pd = plate(size);
    let nut = HoleKind::Hexagon {
        width: 5.8,
        turn: 0.0,
    };
    let on_face = pocket(&pd, size, nut, Point2D::new(0.0, 0.0));
    let point = |x: f64, y: f64| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let (a, b) = (Uuid::from_u128(500), Uuid::from_u128(501));
    let mut sketch = Sketch {
        plane: on_face.plane.clone(),
        ..Sketch::default()
    };
    sketch.points = vec![(a, point(10.0, 10.0)), (b, point(30.0, 50.0))];
    add(&mut pd, 9, ModelingOperation::Sketch(sketch));
    let mut hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(9),
            points: vec![a, b],
        }),
        ..on_face
    };
    hole.along = pd.build().pocket_along(&hole, pd.steps()).map(Box::new);
    let along = hole.along.as_ref().expect("the face has straight edges");
    assert!(along.y > 1.0 - 1e-9, "{along:?}");
    let built = build(&mut pd, hole);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let left = 40.0 * 60.0 * 10.0 - 2.0 * area(nut) * DEPTH;
    assert!((built.shape.volume() - left).abs() < 1e-3);
}

#[test]
fn a_flat_past_the_round_side_fails_with_what_to_enter() {
    let size = (60.0, 40.0);
    for flat in [0.0, 5.0, 6.0] {
        let mut pd = plate(size);
        let kind = HoleKind::DShaft {
            diameter: 5.0,
            flat,
            turn: 0.0,
        };
        let hole = pocket(&pd, size, kind, Point2D::new(30.0, 20.0));
        let built = build(&mut pd, hole);
        assert_eq!(built.errors.len(), 1);
        assert_eq!(built.errors[0].error, HoleError::FlatOutside.into());
    }
}

#[test]
fn a_pocket_through_all_and_flipped_cuts_its_outline() {
    let size = (60.0, 40.0);
    let nut = HoleKind::Hexagon {
        width: 8.3,
        turn: 0.3,
    };
    let mut pd = plate(size);
    let hole = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..pocket(&pd, size, nut, Point2D::new(30.0, 20.0))
    };
    let through = build(&mut pd, hole);
    let left = 24000.0 - area(nut) * 10.0;
    assert!((through.shape.volume() - left).abs() < 1e-3);

    let mut pd = plate(size);
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        drill: Some(Drill {
            tip: HoleTip::Flat,
            flipped: true,
            oriented: true,
        }),
        ..pocket(&pd, size, nut, Point2D::new(30.0, 20.0))
    };
    let from_below = build(&mut pd, hole);
    let left = 24000.0 - area(nut) * DEPTH;
    assert!((from_below.shape.volume() - left).abs() < 1e-3);
}

#[test]
fn the_numbers_of_a_pocket_read_and_write_its_shape() {
    let mut nut = Hole::new(5.0);
    nut.kind = HoleKind::Hexagon {
        width: 5.8,
        turn: 0.0,
    };
    let mut operation = ModelingOperation::Hole(nut);
    assert_eq!(
        Number::of(&operation),
        [Number::AcrossFlats, Number::HoleDepth, Number::Turn]
    );
    Number::AcrossFlats.set(&mut operation, 7.0);
    Number::Turn.set(&mut operation, 45.0);
    let ModelingOperation::Hole(hole) = &operation else {
        unreachable!("it stays a hole");
    };
    assert_eq!(
        hole.kind,
        HoleKind::Hexagon {
            width: 7.0,
            turn: 45.0_f64.to_radians()
        }
    );
}
