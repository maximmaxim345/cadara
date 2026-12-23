//! Pins on faces and edges whose names differ from others only in a number, which another one can
//! take over (`docs/specs/comments.md` section 4).

mod common;

use annotations::{PinState, Siblings, Target};
use common::part::*;
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{Plane, Sketch, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::session_data::Rollback;
use std::collections::BTreeSet;
use uuid::Uuid;

const HOLES: u128 = 3;

/// The plate with 5 mm holes at `centers`.
fn drilled(centers: &[Corner]) -> PersistentData {
    let mut part = plate();
    add(&mut part, HOLES, holes(centers));
    part
}

/// A 20 mm round bar drilled from x = 12 toward -x, `depth` deep.
fn cross_drilled(depth: f64) -> PersistentData {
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
}

/// A sketch of rectangles 4 wide across the plate, each from its x on, its lines numbered from
/// `100 * (i + 5) + 10`.
fn slots(at: &[f64]) -> ModelingOperation {
    let mut all = Sketch::default();
    for (i, x) in (5..).zip(at) {
        let ModelingOperation::Sketch(slot) = rectangle(100 * i, (*x, -5.0), (x + 4.0, 55.0))
        else {
            unreachable!("a rectangle is a sketch");
        };
        all.points.extend(slot.points);
        all.entities.extend(slot.entities);
    }
    ModelingOperation::Sketch(all)
}

#[test]
fn a_pin_on_a_rim_is_gone_with_it_and_not_on_the_opposite_rim() {
    let mut part = cross_drilled(30.0);
    let far = pin_edge(&part, [-10.0, 0.0, 23.0]);
    let near = pin_edge(&part, [10.0, 0.0, 23.0]);
    set_depth(&mut part, CUT, -12.0);
    assert_eq!(state(&part, &far), PinState::Gone);
    assert_found(&part, &near, [10.0, 0.0, 23.0]);
    set_depth(&mut part, CUT, -30.0);
    assert_found(&part, &far, [-10.0, 0.0, 23.0]);
}

#[test]
fn a_pin_on_a_hole_stays_on_it_when_another_center_is_removed() {
    let mut part = drilled(&[(10.0, 25.0), (30.0, 25.0), (70.0, 25.0)]);
    let wall = pin_face(&part, [32.5, 25.0, 15.0]);
    let rim = pin_edge(&part, [32.5, 25.0, 30.0]);
    let kept = [(30.0, 25.0), (70.0, 25.0)];
    set_centers(&mut part, HOLES, &kept);
    assert_found(&part, &wall, [32.5, 25.0, 15.0]);
    assert_found(&part, &rim, [32.5, 25.0, 30.0]);
    set_centers(&mut part, HOLES, &kept[1..]);
    assert_eq!(state(&part, &wall), PinState::Gone);
    assert_eq!(state(&part, &rim), PinState::Gone);
}

#[test]
fn a_pin_on_a_body_between_slots_stays_on_it_when_a_slot_goes() {
    let mut whole = plate();
    add(&mut whole, CUT_SKETCH, slots(&[15.0, 35.0, 55.0]));
    add(
        &mut whole,
        CUT,
        extrude(CUT_SKETCH, 40.0, ExtrudeMode::Subtract),
    );
    for x in [7.0, 27.0, 47.0, 67.0] {
        let pin = pin_face(&whole, [x, 12.0, 30.0]);
        for slot in 0..3 {
            let mut part = whole.clone();
            for side in 0..4 {
                delete_entity(&mut part, CUT_SKETCH, 100 * (slot + 5) + 10 + side);
            }
            assert_found(&part, &pin, [x, 12.0, 30.0]);
        }
    }
}

#[test]
fn a_pin_stays_on_its_piece_of_a_rim_and_of_an_edge() {
    let mut part = plate();
    let xy = SketchPlane::World(Plane::XY);
    add(&mut part, 3, circle(xy, 300, (40.0, 25.0), 10.0));
    add(&mut part, 4, extrude(3, 40.0, ExtrudeMode::Subtract));
    let rims = [30.0, 50.0].map(|x| ([x, 25.0, 30.0], pin_edge(&part, [x, 25.0, 30.0])));
    let edge = pin_edge(&part, [0.0, 48.0, 30.0]);
    add(&mut part, 5, rectangle(500, (38.0, -5.0), (42.0, 55.0)));
    add(&mut part, 6, extrude(5, 40.0, ExtrudeMode::Subtract));
    for (at, rim) in &rims {
        assert_found(&part, rim, *at);
    }
    add(&mut part, 7, rectangle(700, (-5.0, 43.0), (20.0, 46.0)));
    add(&mut part, 8, extrude(7, 40.0, ExtrudeMode::Subtract));
    assert_found(&part, &edge, [0.0, 48.0, 30.0]);
}

#[test]
fn a_pin_on_a_piece_is_on_the_whole_face_when_the_cut_no_longer_goes_through() {
    let mut part = plate();
    groove(&mut part, 40.0);
    let tops = [[10.0, 12.0, 30.0], [70.0, 12.0, 30.0]];
    let pins = tops.map(|at| (at, pin_face(&part, at)));
    set_depth(&mut part, CUT, 10.0);
    let faces = part.build().shape.faces().count();
    assert_eq!(faces, 10, "the groove no longer cuts through");
    for (at, pin) in &pins {
        assert_found(&part, pin, *at);
    }
}

#[test]
fn a_pin_stays_on_its_hole_when_every_hole_moves_with_a_number() {
    let mut part = drilled(&[(10.0, 25.0), (20.0, 25.0), (30.0, 25.0)]);
    let pins = [12.5, 22.5, 32.5].map(|x| pin_face(&part, [x, 25.0, 15.0]));
    set_centers(
        &mut part,
        HOLES,
        &[(11.0, 25.0), (22.0, 25.0), (33.0, 25.0)],
    );
    for (pin, x) in pins.iter().zip([13.5, 24.5, 35.5]) {
        assert_found(&part, pin, [x, 25.0, 15.0]);
    }
    // The first two now stand where the second and the third stood.
    set_centers(
        &mut part,
        HOLES,
        &[(20.0, 25.0), (30.0, 25.0), (40.0, 25.0)],
    );
    assert!(matches!(state(&part, &pins[0]), PinState::Unsure { .. }));
    for (pin, x) in pins.iter().zip([12.5, 22.5, 32.5]).skip(1) {
        assert_found(&part, pin, [x, 25.0, 15.0]);
    }
}

#[test]
fn a_pin_on_one_of_two_holes_stays_there_when_the_other_is_removed_and_a_new_one_added() {
    let mut part = drilled(&[(10.0, 25.0), (30.0, 25.0)]);
    let pin = pin_face(&part, [32.5, 25.0, 15.0]);
    set_centers(&mut part, HOLES, &[(30.0, 25.0), (60.0, 25.0)]);
    let (PinState::Found { at } | PinState::Unsure { at }) = state(&part, &pin) else {
        panic!("{:?}", state(&part, &pin));
    };
    assert_near(at, [32.5, 25.0, 15.0]);
}

#[test]
fn a_pin_on_a_rounded_rim_is_not_sure_when_the_fillet_jumps_to_another_hole() {
    let mut part = drilled(&[(10.0, 25.0), (30.0, 25.0), (50.0, 25.0), (70.0, 25.0)]);
    round(
        &mut part,
        HOLES + 1,
        &[[12.5, 25.0, 30.0], [32.5, 25.0, 30.0]],
    );
    let [first, second] = [13.4, 33.4].map(|x| pin_edge(&part, [x + 0.1, 25.0, 30.0]));
    set_centers(
        &mut part,
        HOLES,
        &[(10.0, 25.0), (50.0, 25.0), (70.0, 25.0)],
    );
    assert_found(&part, &first, [13.5, 25.0, 30.0]);
    assert!(
        !matches!(state(&part, &second), PinState::Found { .. }),
        "the step now rounds the hole at x = 50"
    );
}

#[test]
fn a_pin_on_a_piece_shows_before_the_cut_too() {
    let mut part = plate();
    groove(&mut part, 40.0);
    let built = part.build();
    for x in [10.0, 70.0] {
        let pin = pin_face(&part, [x, 12.0, 30.0]);
        let before = Rollback::After(uuid::Uuid::from_u128(PLATE));
        let state = state_in(&part, &built, before, &BTreeSet::new(), &pin);
        assert!(matches!(state, PinState::Found { .. }), "{state:?} at {x}");
    }
}

/// A 20 mm round bar with twelve grooves along it, cut one by one, the first at `turn` and each
/// `pitch` degrees after the one before.
fn grooved_bar(turn: f64, pitch: f64) -> PersistentData {
    let mut part = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(&mut part, BASE, circle(xy.clone(), 100, (0.0, 0.0), 10.0));
    add(&mut part, PLATE, extrude(BASE, 40.0, ExtrudeMode::Add));
    for (i, step) in (0..12).zip((10_u128..).step_by(2)) {
        let angle = (turn + pitch * f64::from(i)).to_radians();
        let center = (10.0 * angle.cos(), 10.0 * angle.sin());
        add(&mut part, step, circle(xy.clone(), 100 * step, center, 1.0));
        add(
            &mut part,
            step + 1,
            extrude(step, 40.0, ExtrudeMode::Subtract),
        );
    }
    part
}

#[test]
fn a_pin_between_two_grooves_of_a_bar_turns_with_them() {
    let on = |angle: f64| {
        let angle = angle.to_radians();
        [10.0 * angle.cos(), 10.0 * angle.sin(), 20.0]
    };
    let before = grooved_bar(5.0, 30.0);
    let after = grooved_bar(5.0, 27.0);
    for i in 0..11 {
        let i = f64::from(i);
        let pin = pin_face(&before, on(5.0 + 30.0 * (i + 0.5)));
        let PinState::Found { at } = state(&after, &pin) else {
            panic!("arc {i}: {:?}", state(&after, &pin));
        };
        let angle = at[1].atan2(at[0]).to_degrees().rem_euclid(360.0);
        let arc = (angle - 5.0) / 27.0;
        assert!(arc > i && arc < i + 1.0, "arc {i} went to {arc}");
    }
}

const PATTERN: u128 = 20;

fn world(axis: WorldAxis) -> Axis {
    let reference = AxisRef::World(axis);
    Axis {
        reference,
        flip: false,
    }
}

/// Copies of the Hole step around Z, `count` with the hole itself.
fn around(count: u32, degrees: f64) -> Pattern {
    Pattern::Circular {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLES)]),
        axis: world(WorldAxis::Z),
        count,
        angle: degrees.to_radians(),
    }
}

/// Copies of `steps` along `axis`, `count` with the original.
fn along(steps: &[u128], axis: WorldAxis, count: u32, spacing: f64) -> Pattern {
    let steps = steps.iter().map(|step| Uuid::from_u128(*step)).collect();
    Pattern::Linear {
        source: PatternSource::Features(steps),
        direction: world(axis),
        count,
        spacing,
    }
}

/// `z` up the wall of a hole 20 mm from Z at `degrees`, on the side away from Z.
fn on_wall(degrees: f64, z: f64) -> [f64; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [22.5 * cos, 22.5 * sin, z]
}

#[test]
fn a_pin_on_a_copy_stays_on_the_hole_it_is_on_when_the_count_changes() {
    let mut part = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(&mut part, BASE, circle(xy, 100, (0.0, 0.0), 30.0));
    add(&mut part, PLATE, extrude(BASE, 30.0, ExtrudeMode::Add));
    add(&mut part, HOLES, holes(&[(20.0, 0.0)]));
    let pattern = ModelingOperation::Pattern(around(4, 360.0));
    add(&mut part, PATTERN, pattern);
    let half = pin_face(&part, on_wall(180.0, 15.0));
    let rim = pin_edge(&part, on_wall(180.0, 30.0));
    let quarter = pin_face(&part, on_wall(90.0, 15.0));
    for count in [8, 2, 6] {
        set_pattern(&mut part, PATTERN, around(count, 360.0));
        assert_found(&part, &half, on_wall(180.0, 15.0));
        assert_found(&part, &rim, on_wall(180.0, 30.0));
    }
    for (count, there) in [(8, true), (3, false), (6, false)] {
        set_pattern(&mut part, PATTERN, around(count, 360.0));
        let state = state(&part, &quarter);
        let found = matches!(state, PinState::Found { .. });
        let unsure = matches!(state, PinState::Unsure { .. });
        assert_eq!((found, unsure), (there, !there), "{count}: {state:?}");
    }
    // As many copies as before, so the third hole is still the third.
    set_pattern(&mut part, PATTERN, around(4, 240.0));
    let PinState::Found { at } = state(&part, &half) else {
        panic!("{:?}", state(&part, &half));
    };
    let angle = at[1].atan2(at[0]).to_degrees().rem_euclid(360.0);
    assert!((angle - 160.0).abs() < 10.0, "at {angle} degrees");
}

#[test]
fn a_pin_on_a_copy_in_a_grid_stays_there_when_either_count_changes() {
    let mut part = drilled(&[(10.0, 10.0)]);
    let x = |count, spacing| along(&[HOLES], WorldAxis::X, count, spacing);
    let y = |count| along(&[HOLES, PATTERN], WorldAxis::Y, count, 15.0);
    add(&mut part, PATTERN, ModelingOperation::Pattern(x(3, 20.0)));
    add(&mut part, PATTERN + 1, ModelingOperation::Pattern(y(2)));
    let corner = [52.5, 25.0, 15.0];
    let pin = pin_face(&part, corner);
    set_pattern(&mut part, PATTERN + 1, y(3));
    assert_found(&part, &pin, corner);
    set_pattern(&mut part, PATTERN, x(4, 20.0));
    assert_found(&part, &pin, corner);
    set_pattern(&mut part, PATTERN + 1, y(2));
    set_pattern(&mut part, PATTERN, x(3, 22.0));
    assert_found(&part, &pin, [56.5, 25.0, 15.0]);
    set_pattern(&mut part, PATTERN, x(4, 22.0));
    let state = state(&part, &pin);
    assert!(matches!(state, PinState::Unsure { .. }), "{state:?}");
}

#[test]
fn a_pin_among_very_many_holes_saves_only_their_number() {
    let many = |count: usize| -> Siblings { (0..count).map(|i| [i as f64, 0.0, 0.0]).collect() };
    assert_eq!(many(300).middles().len(), 300);
    assert_eq!(many(301), Siblings::Count(301));

    let mut part = drilled(&[(10.0, 25.0), (30.0, 25.0), (50.0, 25.0)]);
    let mut pin = pin_face(&part, [32.5, 25.0, 15.0]);
    let Target::Item { numbered, .. } = &mut pin.on else {
        unreachable!("a pinned face is an item");
    };
    *numbered = Siblings::Count(3);
    set_centers(
        &mut part,
        HOLES,
        &[(11.0, 25.0), (32.0, 25.0), (53.0, 25.0)],
    );
    assert_found(&part, &pin, [34.5, 25.0, 15.0]);
    set_centers(&mut part, HOLES, &[(11.0, 25.0), (32.0, 25.0)]);
    assert!(matches!(state(&part, &pin), PinState::Unsure { .. }));
    set_centers(&mut part, HOLES, &[(30.0, 25.0), (50.0, 25.0)]);
    assert_found(&part, &pin, [32.5, 25.0, 15.0]);
}

#[test]
fn a_pin_stays_on_its_hole_when_holes_are_added_and_the_plate_gets_thicker_later() {
    let mut part = drilled(&[(10.0, 12.0), (30.0, 25.0), (52.0, 30.0), (70.0, 40.0)]);
    let rim = pin_edge(&part, [32.5, 25.0, 30.0]);
    let wall = pin_face(&part, [32.5, 25.0, 15.0]);
    // Another first hole, then without the old third.
    let first = [
        (60.0, 12.0),
        (10.0, 12.0),
        (30.0, 25.0),
        (52.0, 30.0),
        (70.0, 40.0),
    ];
    let anew = [(59.0, 36.0), (10.0, 12.0), (30.0, 25.0), (77.0, 46.0)];
    for (centers, depth) in [(&first[..], 33.0), (&anew[..], 90.0)] {
        set_centers(&mut part, HOLES, centers);
        set_depth(&mut part, PLATE, depth);
        assert_found(&part, &rim, [32.5, 25.0, depth]);
        let PinState::Found { at } = state(&part, &wall) else {
            panic!("{:?}", state(&part, &wall));
        };
        assert_near([at[0], at[1], 0.0], [32.5, 25.0, 0.0]);
    }
    set_diameter(&mut part, HOLES, 6.0);
    for pin in [&rim, &wall] {
        let PinState::Found { at } = state(&part, pin) else {
            panic!("{:?}", state(&part, pin));
        };
        assert_near([at[0], at[1], 0.0], [33.0, 25.0, 0.0]);
    }
}
