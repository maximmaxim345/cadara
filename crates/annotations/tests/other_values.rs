//! Pins between two models of the same steps, one with the part's own values and one with those a
//! placement gives it (`docs/specs/comments.md` section 4.2).

mod common;

use annotations::{NoCounterpart, PartPins, Pin, PinState, Target};
use common::part::*;
use modeling_module::operation::extrude::{ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::hole::{Drill, Hole, HoleTip, SketchPoints};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::session_data::Rollback;
use module::DataSection;
use occara::shape::Shape;
use project::DataId;
use std::collections::BTreeSet;
use uuid::Uuid;

const HOLES: u128 = 3;
const PATTERN: u128 = 9;

/// A pin on what `part` has at a point, picked there with its own values.
type Pick = fn(&PersistentData, [f64; 3]) -> Pin;

/// Asks `ask` about the models of `own` and `placed`, in this order.
fn between<T>(
    own: &PersistentData,
    placed: &PersistentData,
    ask: impl FnOnce(&PartPins<'_>, &PartPins<'_>) -> T,
) -> T {
    let none = BTreeSet::new();
    let (own_built, placed_built) = (own.build(), placed.build());
    let shown = shown(Rollback::End, &none);
    ask(
        &PartPins::new(own, &own_built, shown),
        &PartPins::new(placed, &placed_built, shown),
    )
}

/// Where the part gets a comment written at `at` of a placement with other values.
fn written(
    own: &PersistentData,
    placed: &PersistentData,
    pick: Pick,
    at: [f64; 3],
) -> Result<[f64; 3], NoCounterpart> {
    let picked = pick(placed, at);
    let pin = between(own, placed, |own, placed| own.pin_from(placed, &picked))?;
    match state(own, &pin) {
        PinState::Found { at } => Ok(at),
        other => panic!("written on the part and {other:?} in it"),
    }
}

/// Where a placement with other values shows a comment at `at` of the part.
fn seen(own: &PersistentData, placed: &PersistentData, pick: Pick, at: [f64; 3]) -> PinState {
    let pin = pick(own, at);
    between(own, placed, |own, placed| placed.state_from(own, &pin))
}

/// Asserts that a comment goes from `at` of the part to `there` of the placement and back.
#[track_caller]
fn assert_same(
    own: &PersistentData,
    placed: &PersistentData,
    pick: Pick,
    at: [f64; 3],
    there: [f64; 3],
) {
    match seen(own, placed, pick, at) {
        PinState::Found { at } => assert_near(at, there),
        other => panic!("{other:?} instead of found at {there:?}"),
    }
    match written(own, placed, pick, there) {
        Ok(back) => assert_near(back, at),
        Err(other) => panic!("{other:?} instead of written at {at:?}"),
    }
}

/// Copies along x of what `source` names, `count` with the original.
fn along(source: PatternSource, count: u32, spacing: f64) -> Pattern {
    Pattern::Linear {
        source,
        direction: Axis {
            reference: AxisRef::World(WorldAxis::X),
            flip: false,
            oriented: false,
        },
        count,
        spacing,
        second: None,
    }
}

/// A block of 20 x 10 mm, `height` high, `count` times `spacing` apart.
fn blocks(height: f64, count: u32, spacing: f64) -> PersistentData {
    let mut part = PersistentData::default();
    add(&mut part, BASE, rectangle(100, (0.0, 0.0), (20.0, 10.0)));
    add(&mut part, PLATE, extrude(BASE, height, ExtrudeMode::Add));
    let source = PatternSource::Features(vec![Uuid::from_u128(PLATE)]);
    let pattern = ModelingOperation::Pattern(along(source, count, spacing));
    add(&mut part, PATTERN, pattern);
    part
}

fn drilled(centers: &[f64]) -> PersistentData {
    let mut part = plate();
    let centers: Vec<Corner> = centers.iter().map(|x| (*x, 25.0)).collect();
    add(&mut part, HOLES, holes(&centers));
    part
}

#[test]
fn a_comment_on_a_copy_stays_on_that_copy_whatever_the_spacing() {
    let (own, placed) = (blocks(30.0, 3, 60.0), blocks(30.0, 3, 30.0));
    for copy in [0.0, 1.0, 2.0] {
        let (at, there) = (60.0 * copy, 30.0 * copy);
        let top = |x: f64| [x + 5.0, 4.0, 30.0];
        assert_same(&own, &placed, pin_face, top(at), top(there));
        let edge = |x: f64| [x + 5.0, 0.0, 30.0];
        assert_same(&own, &placed, pin_edge, edge(at), edge(there));
        let side = |x: f64| [x + 20.0, 4.0, 7.0];
        assert_same(&own, &placed, pin_face, side(at), side(there));
    }
}

#[test]
fn a_comment_on_a_copy_of_another_height_is_taken() {
    let (own, placed) = (blocks(60.0, 2, 30.0), blocks(80.0, 4, 30.0));
    for x in [5.0, 35.0] {
        assert_same(&own, &placed, pin_face, [x, 4.0, 60.0], [x, 4.0, 80.0]);
    }
    for x in [65.0, 95.0] {
        let taken = written(&own, &placed, pin_face, [x, 4.0, 80.0]);
        assert_eq!(taken, Err(NoCounterpart::Missing));
    }
}

#[test]
fn a_comment_on_a_copy_the_placement_lacks_is_not_shown_on_another() {
    let own = blocks(30.0, 3, 30.0);
    for (count, spacing) in [(2, 30.0), (2, 60.0), (1, 30.0)] {
        let placed = blocks(30.0, count, spacing);
        for (pick, at) in [
            (pin_face as Pick, [65.0, 4.0, 30.0]),
            (pin_edge, [65.0, 0.0, 30.0]),
        ] {
            assert_eq!(seen(&own, &placed, pick, at), PinState::NotShown);
        }
    }
}

#[test]
fn a_comment_on_a_hole_stays_on_it_when_the_holes_move_or_grow() {
    let own = drilled(&[10.0, 30.0, 50.0]);
    let mut placed = drilled(&[10.0, 20.0, 30.0]);
    set_diameter(&mut placed, HOLES, 7.0);
    for (at, there) in [(10.0, 10.0), (30.0, 20.0), (50.0, 30.0)] {
        let wall = |x: f64, r: f64| [x + r, 25.0, 15.0];
        assert_same(&own, &placed, pin_face, wall(at, 2.5), wall(there, 3.5));
        let rim = |x: f64, r: f64| [x + r, 25.0, 30.0];
        assert_same(&own, &placed, pin_edge, rim(at, 2.5), rim(there, 3.5));
    }
}

const LEFT: u128 = 50;
const RIGHT: u128 = 51;
const ROW: u128 = 40;

/// Two rows of holes along x, the left one at y 15 and the right one at y 35, each `count` holes
/// `spacing` apart from x 10 on, drilled by one Hole step at the points of one sketch. The step
/// picked four points of each row, the left ones first.
fn rows(left: (u32, f64), right: (u32, f64)) -> PersistentData {
    let mut sketch = Sketch::default();
    for (id, x, y) in [(ROW, 0.0, 5.0), (ROW + 1, 5.0, 5.0)] {
        sketch.apply_change(add_point(id, x, y));
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: Uuid::from_u128(ROW + 2),
        entity: SketchEntity::Line {
            start: Uuid::from_u128(ROW),
            end: Uuid::from_u128(ROW + 1),
        },
    });
    let mut points = Vec::new();
    for (row, y, (count, spacing)) in [(LEFT, 15.0, left), (RIGHT, 35.0, right)] {
        let (center, circle) = (row + 10, row + 20);
        sketch.apply_change(add_point(center, 10.0, y));
        sketch.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(circle),
            entity: SketchEntity::Circle {
                center: Uuid::from_u128(center),
                radius: 1.0,
            },
        });
        sketch.apply_change(SketchChange::SetPattern {
            id: Uuid::from_u128(row),
            pattern: SketchPattern {
                sources: vec![Uuid::from_u128(circle)],
                kind: PatternKind::Linear {
                    first: PatternRow {
                        direction: Uuid::from_u128(ROW + 2),
                        count,
                        spacing,
                    },
                    second: None,
                },
                mixed_ids: false,
            },
        });
        let copy = |index| copy_id(Uuid::from_u128(row), Uuid::from_u128(center), index);
        points.push(Uuid::from_u128(center));
        points.extend([copy(1), copy(2), copy(3)]);
    }
    let mut part = PersistentData::default();
    add(&mut part, BASE, rectangle(100, (0.0, 0.0), (120.0, 50.0)));
    add(&mut part, PLATE, extrude(BASE, 30.0, ExtrudeMode::Add));
    add(&mut part, CUT_SKETCH, ModelingOperation::Sketch(sketch));
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(CUT_SKETCH),
            points,
        }),
        extent: ExtrudeExtent::ThroughAll,
        drill: Some(Drill {
            tip: HoleTip::Flat,
            flipped: true,
            oriented: true,
            both_ways: false,
        }),
        ..Hole::new(5.0)
    };
    add(&mut part, CUT, ModelingOperation::Hole(hole));
    part
}

fn add_point(id: u128, x: f64, y: f64) -> SketchChange {
    SketchChange::AddPoint {
        id: Uuid::from_u128(id),
        point: SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    }
}

#[test]
fn a_comment_on_a_hole_stays_on_its_sketch_point_when_the_row_has_other_values() {
    // The part's holes of the left row are at 10, 30, 50 and 70, the placement's at 10, 50 and 90.
    let own = rows((4, 20.0), (1, 20.0));
    let placed = rows((3, 40.0), (1, 20.0));
    let wall = |x: f64, y: f64| [x + 2.5, y, 15.0];
    let rim = |x: f64, y: f64| [x + 2.5, y, 30.0];
    for (at, there, y) in [
        (10.0, 10.0, 15.0),
        (30.0, 50.0, 15.0),
        (50.0, 90.0, 15.0),
        (10.0, 10.0, 35.0),
    ] {
        assert_same(&own, &placed, pin_face, wall(at, y), wall(there, y));
        assert_same(&own, &placed, pin_edge, rim(at, y), rim(there, y));
    }
    for (pick, last) in [
        (pin_face as Pick, wall(70.0, 15.0)),
        (pin_edge, rim(70.0, 15.0)),
    ] {
        assert_eq!(seen(&own, &placed, pick, last), PinState::NotShown);
        // The other way round only the placement has that hole.
        let taken = written(&placed, &own, pick, last);
        assert_eq!(taken, Err(NoCounterpart::Missing));
    }
}

#[test]
fn a_comment_on_a_hole_never_goes_to_the_other_row_when_as_many_holes_are_left() {
    let own = rows((3, 20.0), (2, 20.0));
    let mirrored = rows((2, 20.0), (3, 20.0));
    let wall = |x: f64, y: f64| [x + 2.5, y, 15.0];
    for (x, y) in [(10.0, 15.0), (30.0, 15.0), (10.0, 35.0), (30.0, 35.0)] {
        assert_same(&own, &mirrored, pin_face, wall(x, y), wall(x, y));
    }
    let last_left = wall(50.0, 15.0);
    let shown = seen(&own, &mirrored, pin_face, last_left);
    assert_eq!(shown, PinState::NotShown);
    let last_right = written(&own, &mirrored, pin_face, wall(50.0, 35.0));
    assert_eq!(last_right, Err(NoCounterpart::Missing));
}

#[test]
fn a_comment_on_an_edge_that_took_the_place_of_another_is_not_taken() {
    // A round groove along y, whose two edges on the top lie 4 mm beside its middle.
    let grooved = |x: f64| {
        let mut part = plate();
        let xz = SketchPlane::World(Plane::XZ);
        add(&mut part, CUT_SKETCH, circle(xz, 300, (x, 27.0), 5.0));
        let cut = extrude(CUT_SKETCH, -60.0, ExtrudeMode::Subtract);
        add(&mut part, CUT, cut);
        part
    };
    let edge = |x: f64| [x, 25.0, 30.0];
    let own = grooved(20.0);
    for (x, there) in [(16.0, 18.0), (24.0, 26.0)] {
        assert_same(&own, &grooved(22.0), pin_edge, edge(x), edge(there));
    }
    // Moved by its width, its left edge is where the right one is in the part.
    let placed = grooved(28.0);
    for x in [24.0, 32.0] {
        let taken = written(&own, &placed, pin_edge, edge(x));
        assert_eq!(taken, Err(NoCounterpart::Unclear), "{x}");
    }
    for x in [16.0, 24.0] {
        assert_eq!(seen(&own, &placed, pin_edge, edge(x)), PinState::NotShown);
    }
    // Beside the plate it has its right edge only.
    let taken = written(&grooved(3.0), &grooved(11.0), pin_edge, edge(7.0));
    assert_eq!(taken, Err(NoCounterpart::Unclear));
}

#[test]
fn a_comment_on_a_cut_face_goes_to_the_piece_over_it_and_to_no_other() {
    let grooved = |height: f64, depth: f64, from: f64, to: f64| {
        let mut part = plate();
        set_depth(&mut part, PLATE, height);
        add(
            &mut part,
            CUT_SKETCH,
            rectangle(300, (from, -5.0), (to, 55.0)),
        );
        let cut = extrude(CUT_SKETCH, depth, ExtrudeMode::Subtract);
        add(&mut part, CUT, cut);
        part
    };
    let own = grooved(30.0, 40.0, 35.0, 45.0);
    let (left, right) = ([10.0, 12.0, 30.0], [70.0, 12.0, 30.0]);
    let raised = |at: [f64; 3], z: f64| [at[0], at[1], z];
    // The cut no longer goes through, so both pieces are one face.
    let whole = grooved(48.0, 40.0, 35.0, 45.0);
    for at in [left, right] {
        assert_same(&own, &whole, pin_face, at, raised(at, 48.0));
    }
    // The cut takes the right piece away.
    let open = grooved(30.0, 40.0, 35.0, 90.0);
    assert!(matches!(
        seen(&own, &open, pin_face, left),
        PinState::Found { .. }
    ));
    assert_eq!(seen(&own, &open, pin_face, right), PinState::NotShown);
    assert_eq!(written(&open, &own, pin_face, right).ok(), None);
}

#[test]
fn a_comment_on_a_rim_is_not_shown_where_the_hole_has_another_number_of_rims() {
    let cross_drilled = |depth: f64| {
        let mut part = PersistentData::default();
        let xy = SketchPlane::World(Plane::XY);
        add(&mut part, BASE, circle(xy, 100, (0.0, 0.0), 10.0));
        add(&mut part, PLATE, extrude(BASE, 40.0, ExtrudeMode::Add));
        let beside = SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: 12.0,
        };
        add(&mut part, CUT_SKETCH, circle(beside, 300, (0.0, 20.0), 3.0));
        let cut = extrude(CUT_SKETCH, -depth, ExtrudeMode::Subtract);
        add(&mut part, CUT, cut);
        part
    };
    let (through, blind) = (cross_drilled(30.0), cross_drilled(12.0));
    let (near, far) = ([10.0, 0.0, 23.0], [-10.0, 0.0, 23.0]);
    for at in [near, far] {
        assert_eq!(seen(&through, &blind, pin_edge, at), PinState::NotShown);
        let taken = written(&blind, &through, pin_edge, at);
        assert_eq!(taken, Err(NoCounterpart::Unclear));
    }
}

#[test]
fn an_unsure_pin_stays_unsure_at_a_placement() {
    let mut own = plate();
    let side = pin_face(&own, [80.0, 20.0, 5.0]);
    for change in [
        SketchChange::DeleteEntity {
            id: Uuid::from_u128(111),
        },
        SketchChange::AddEntity {
            id: Uuid::from_u128(119),
            entity: line(100, 1),
        },
    ] {
        own.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(BASE),
            change: ModelingChange::Sketch(change),
        });
    }
    let mut placed = own.clone();
    set_depth(&mut placed, PLATE, 48.0);
    let there = between(&own, &placed, |own, placed| placed.state_from(own, &side));
    assert!(matches!(there, PinState::Unsure { .. }), "{there:?}");
}

#[test]
fn a_comment_on_two_merged_faces_goes_to_the_one_under_it() {
    let stepped = |height: f64| {
        let mut part = plate();
        let beside = rectangle(300, (80.0, 0.0), (120.0, 50.0));
        add(&mut part, CUT_SKETCH, beside);
        let added = extrude(CUT_SKETCH, height, ExtrudeMode::Add);
        add(&mut part, CUT, added);
        part
    };
    let (own, merged) = (stepped(20.0), stepped(30.0));
    for (at, there) in [
        ([10.0, 12.0, 30.0], [10.0, 12.0, 30.0]),
        ([110.0, 40.0, 20.0], [110.0, 40.0, 30.0]),
    ] {
        assert!(matches!(
            seen(&own, &merged, pin_face, at),
            PinState::Found { .. }
        ));
        let back = written(&own, &merged, pin_face, there).expect("one of them lies under it");
        assert!((back[2] - at[2]).abs() < 1e-6, "{back:?} instead of {at:?}");
    }
}

#[test]
fn a_comment_on_merged_faces_is_not_taken_where_one_of_them_is_unclear() {
    let stepped = |height: f64| {
        let mut part = plate();
        let beside = rectangle(300, (80.0, 0.0), (120.0, 50.0));
        add(&mut part, CUT_SKETCH, beside);
        let added = extrude(CUT_SKETCH, height, ExtrudeMode::Add);
        add(&mut part, CUT, added);
        add(&mut part, 5, rectangle(500, (100.0, -5.0), (105.0, 55.0)));
        add(&mut part, 6, extrude(5, 25.0, ExtrudeMode::Subtract));
        part
    };
    let (own, merged) = (stepped(20.0), stepped(30.0));
    // The slot goes through the block of the part and ends under the top of the placement.
    let taken = written(&own, &merged, pin_face, [102.0, 12.0, 30.0]);
    assert_eq!(taken, Err(NoCounterpart::Unclear));
    for (x, z) in [(10.0, 30.0), (110.0, 20.0)] {
        let back = written(&own, &merged, pin_face, [x, 12.0, 30.0]);
        assert_near(back.expect("a face lies under it"), [x, 12.0, z]);
    }
}

/// The faces and edges of `built`, each with its middle.
fn items(built: &BuiltModel) -> Vec<(Shape, [f64; 3])> {
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let named = faces.chain(edges).filter_map(|item| {
        let (_, measured) = built.names.live_of(&item)?;
        Some((item, measured.centroid))
    });
    named.collect()
}

#[test]
fn between_models_with_the_same_values_every_face_and_edge_is_its_own() {
    let mut cut = plate();
    groove(&mut cut, 40.0);
    add(&mut cut, 6, holes(&[(10.0, 25.0), (25.0, 25.0)]));
    let xy = SketchPlane::World(Plane::XY);
    add(&mut cut, 7, circle(xy, 700, (60.0, 25.0), 9.0));
    add(&mut cut, 8, extrude(7, 40.0, ExtrudeMode::Subtract));
    for part in [
        blocks(30.0, 3, 30.0),
        blocks(30.0, 3, 15.0),
        drilled(&[10.0, 13.0, 50.0]),
        cut,
    ] {
        let none = BTreeSet::new();
        let (one, other) = (part.build(), part.build());
        let shown = shown(Rollback::End, &none);
        let own = PartPins::new(&part, &one, shown);
        let placed = PartPins::new(&part, &other, shown);
        for (item, middle) in items(&one) {
            let data = DataId::from_uuid(Uuid::from_u128(9));
            let pin = own.pin(data, &item, middle).expect("it has a name");
            let measured = |pin: &Pin| match &pin.on {
                Target::Item { on, .. } => on.clone(),
                _ => unreachable!("a pinned face is an item"),
            };
            let on = measured(&pin);
            let name = &on.name;
            assert_eq!(placed.state_from(&own, &pin), own.state(&pin), "{name:?}");
            let back = placed.pin_from(&own, &pin);
            let back = back.unwrap_or_else(|no| panic!("{no:?}: {name:?}"));
            assert_eq!(measured(&back), on);
        }
    }
}
