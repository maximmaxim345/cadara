//! Which of two walls a To next extrude between them keeps when a wall changes later.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::step_error::{ExtentError, ProfileError, WalkError};
use module::DataSection;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const BASE: u128 = 100;
const LEFT: u128 = 200;
const RIGHT: u128 = 300;
const PROFILE: u128 = 400;
const TO_NEXT: u128 = 500;
const PATTERN: u128 = 600;

/// The volume of the base, 80 by 40 by 6.
const BASE_VOLUME: f64 = 80.0 * 40.0 * 6.0;
/// What a hole of radius 4 takes out of the left wall, 8 thick.
const LEFT_HOLE: f64 = PI * 16.0 * 8.0;
/// What a hole of radius 4 takes out of the right wall, 12 thick.
const RIGHT_HOLE: f64 = PI * 16.0 * 12.0;

/// Adds step `id + 1`, which raises the rectangle of sketch `id` by `height` from XY.
fn raise(pd: &mut PersistentData, id: u128, min: (f64, f64), max: (f64, f64), height: f64) {
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), id + 10, min, max);
    add(pd, id, ModelingOperation::Sketch(sketch));
    add(
        pd,
        id + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(id),
            extent: ExtrudeExtent::Blind { depth: height },
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        }),
    );
}

/// A base with a wall from x -40 to -32 and one from x 28 to 40, `left` and `right` high from
/// XY, none for 0.
fn walls(left: f64, right: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    raise(&mut pd, BASE, (-40.0, -20.0), (40.0, 20.0), 6.0);
    if left > 0.0 {
        raise(&mut pd, LEFT, (-40.0, -20.0), (-32.0, 20.0), left);
    }
    if right > 0.0 {
        raise(&mut pd, RIGHT, (28.0, -20.0), (40.0, 20.0), right);
    }
    pd
}

/// The volume of [`walls`].
fn walls_volume(left: f64, right: f64) -> f64 {
    let above = |height: f64| (height - 6.0).max(0.0) * 40.0;
    BASE_VOLUME + above(left) * 8.0 + above(right) * 12.0
}

/// A circle of radius 4 on YZ at `y`, 25 above XY.
fn circle(y: f64) -> Sketch {
    let center = Uuid::from_u128(PROFILE + 1);
    Sketch {
        plane: SketchPlane::World(Plane::YZ),
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(y, 25.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(PROFILE + 2),
            SketchEntity::Circle {
                center,
                radius: 4.0,
            },
        )],
        ..Sketch::default()
    }
}

/// `pd` with the circle extruded by `extent` in `mode`.
fn to_next(mut pd: PersistentData, extent: ExtrudeExtent, mode: ExtrudeMode) -> PersistentData {
    add(&mut pd, PROFILE, ModelingOperation::Sketch(circle(0.0)));
    add(
        &mut pd,
        TO_NEXT,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(PROFILE),
            extent,
            picked_mode: Some(mode),
            regions: RegionSelection::All,
            ..Extrude::default()
        }),
    );
    pd
}

fn cut(left: f64, right: f64, extent: ExtrudeExtent) -> PersistentData {
    to_next(walls(left, right), extent, ExtrudeMode::Subtract)
}

#[track_caller]
fn assert_volume(pd: &PersistentData, expected: f64) {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!((volume - expected).abs() < 1e-2, "{volume} != {expected}");
}

fn warnings(pd: &PersistentData) -> Vec<String> {
    let built = pd.build();
    built.warnings.into_iter().map(|w| w.message).collect()
}

const PART_TURNED: &str = "Part of the profile misses the body on the side this was made for, so it now cuts on the other side.";
const TURNED: &str =
    "The profile meets no body on the side this was made for, so it now cuts on the other side.";

#[test]
fn a_cut_that_stores_its_side_stays_in_its_wall_as_the_other_one_grows() {
    for right in [15.0, 25.0, 35.0, 40.0] {
        let pd = cut(40.0, right, ExtrudeExtent::UpToNextBackward);
        assert_volume(&pd, walls_volume(40.0, right) - LEFT_HOLE);
        assert_eq!(warnings(&pd), Vec::<String>::new(), "right wall {right}");
    }
    assert!((walls_volume(40.0, 40.0) - LEFT_HOLE - 45997.88).abs() < 1e-2);
}

#[test]
fn a_saved_cut_that_stores_no_side_builds_as_it_did() {
    let low = cut(40.0, 15.0, ExtrudeExtent::UpToNext);
    assert_volume(&low, 33997.88);
    assert_eq!(warnings(&low), Vec::<String>::new());
    let high = cut(40.0, 40.0, ExtrudeExtent::UpToNext);
    assert_volume(&high, 45796.81);
    assert_eq!(warnings(&high), Vec::<String>::new());
}

#[test]
fn a_cut_whose_circle_half_misses_the_near_wall_goes_through_the_far_one_and_says_so() {
    let pd = cut(40.0, 25.0, ExtrudeExtent::UpToNext);
    assert_volume(&pd, 38797.88);
    assert_eq!(warnings(&pd), [PART_TURNED]);

    let stored = cut(25.0, 40.0, ExtrudeExtent::UpToNextBackward);
    assert_volume(&stored, walls_volume(25.0, 40.0) - RIGHT_HOLE);
    assert_eq!(warnings(&stored), [PART_TURNED]);
}

#[test]
fn a_cut_that_misses_part_of_both_walls_still_fails() {
    for extent in [ExtrudeExtent::UpToNext, ExtrudeExtent::UpToNextBackward] {
        let errors: Vec<_> = cut(25.0, 25.0, extent)
            .build()
            .errors
            .into_iter()
            .map(|e| e.error)
            .collect();
        assert_eq!(
            errors,
            [WalkError::Profile(ProfileError::Extent(
                ExtentError::MissesBody
            ))]
        );
    }
}

#[test]
fn a_cut_whose_wall_is_gone_says_that_it_turned_and_keeps_the_new_side_with_looks_right() {
    let mut pd = cut(0.0, 40.0, ExtrudeExtent::UpToNextBackward);
    assert_volume(&pd, walls_volume(0.0, 40.0) - RIGHT_HOLE);
    assert_eq!(warnings(&pd), [TURNED]);

    let accept = pd.build().warnings.remove(0).accept;
    assert!(!accept.is_empty(), "the new side can be kept");
    accept.into_iter().for_each(|tx| pd.apply(tx));

    assert_volume(&pd, walls_volume(0.0, 40.0) - RIGHT_HOLE);
    assert_eq!(warnings(&pd), Vec::<String>::new());
}

#[test]
fn an_added_to_next_that_stores_its_side_stays_on_its_wall() {
    let rod = PI * 16.0 * 32.0;
    for right in [15.0, 25.0, 40.0] {
        let pd = to_next(
            walls(40.0, right),
            ExtrudeExtent::UpToNextBackward,
            ExtrudeMode::Add,
        );
        assert_volume(&pd, walls_volume(40.0, right) + rod);
        assert_eq!(warnings(&pd), Vec::<String>::new(), "right wall {right}");
    }
    let gone = to_next(
        walls(0.0, 40.0),
        ExtrudeExtent::UpToNextBackward,
        ExtrudeMode::Add,
    );
    assert_volume(&gone, walls_volume(0.0, 40.0) + PI * 16.0 * 28.0);
    assert_eq!(
        warnings(&gone),
        ["The profile meets no body on the side this was made for, so it now runs to the other side."]
    );
}

/// The base and the right wall `right` high with a round post of radius 10 at (-30, 0), 40 high
/// from XY, in place of the left wall.
fn post(right: f64) -> PersistentData {
    let mut pd = walls(0.0, right);
    let center = Uuid::from_u128(LEFT + 10);
    let round = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(-30.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(LEFT + 11),
            SketchEntity::Circle {
                center,
                radius: 10.0,
            },
        )],
        ..Sketch::default()
    };
    add(&mut pd, LEFT, ModelingOperation::Sketch(round));
    add(
        &mut pd,
        LEFT + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(LEFT),
            extent: ExtrudeExtent::Blind { depth: 40.0 },
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        }),
    );
    pd
}

#[test]
fn a_cut_through_a_round_post_stays_in_it_as_the_wall_grows() {
    let removed = |right: f64, extent: ExtrudeExtent| {
        let whole = post(right).build().shape.volume();
        let built = to_next(post(right), extent, ExtrudeMode::Subtract).build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        whole - built.shape.volume()
    };
    let through_post = removed(15.0, ExtrudeExtent::UpToNext);
    // A bit less than a rod as long as the post is wide, since the post is round.
    assert!(
        (PI * 16.0 * 19.0..PI * 16.0 * 20.0).contains(&through_post),
        "{through_post}"
    );
    for right in [25.0, 40.0] {
        let kept = removed(right, ExtrudeExtent::UpToNextBackward);
        assert!((kept - through_post).abs() < 1e-2, "{kept} at {right}");
    }
    let saved = removed(25.0, ExtrudeExtent::UpToNext);
    assert!((saved - through_post).abs() < 1e-2, "{saved}");
}

#[test]
fn the_copies_of_a_patterned_cut_stay_in_its_wall() {
    for (right, extent, turned) in [
        (15.0, ExtrudeExtent::UpToNext, false),
        (40.0, ExtrudeExtent::UpToNextBackward, false),
        (25.0, ExtrudeExtent::UpToNext, true),
    ] {
        let mut pd = cut(40.0, right, extent);
        add(
            &mut pd,
            PATTERN,
            ModelingOperation::Pattern(Pattern::Linear {
                source: PatternSource::Features(vec![Uuid::from_u128(TO_NEXT)]),
                direction: Axis::world(WorldAxis::Y),
                count: 2,
                spacing: 12.0,
                second: None,
            }),
        );
        assert_volume(&pd, walls_volume(40.0, right) - 2.0 * LEFT_HOLE);
        assert_eq!(!warnings(&pd).is_empty(), turned, "right wall {right}");
    }
}
