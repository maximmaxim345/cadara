//! A groove turned flush with the band of a shaft, and steps built on what it leaves.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::inputs::NoProject;
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData, WalkCache};
use occara::shape::Compound;
use std::f64::consts::{PI, TAU};
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const HEIGHT: f64 = 10.0;
/// The radius of the shaft, and of the band around its middle whose wall is the groove's bottom.
const SHAFT: f64 = 9.5;
const BAND: f64 = 10.0;
const BAND_HEIGHT: f64 = 3.0;

fn circle(radius: f64) -> Sketch {
    let center = Uuid::from_u128(1);
    Sketch {
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(Uuid::from_u128(2), SketchEntity::Circle { center, radius })],
        ..Sketch::default()
    }
}

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        ..Extrude::default()
    })
}

/// A shaft around Z with a band around its middle, a block through both at each end of X, and a
/// groove around the band that cuts the blocks back to its wall.
fn grooved_shaft() -> PersistentData {
    let symmetric = |depth| ExtrudeExtent::Symmetric { depth };
    let mut pd = PersistentData::default();
    for (id, radius, height) in [(1, SHAFT, HEIGHT), (3, BAND, BAND_HEIGHT)] {
        add(&mut pd, id, ModelingOperation::Sketch(circle(radius)));
        add(
            &mut pd,
            id + 1,
            extrude(id, symmetric(height), ExtrudeMode::Add),
        );
    }
    for (id, from, to) in [(5, 7.0, 12.0), (7, -12.0, -7.0)] {
        let plane = SketchPlane::World(Plane::XY);
        let block = rect_sketch(plane, id * 100, (from, -3.0), (to, 3.0));
        add(&mut pd, id, ModelingOperation::Sketch(block));
        add(
            &mut pd,
            id + 1,
            extrude(id, symmetric(HEIGHT), ExtrudeMode::Add),
        );
    }
    turn_ring(&mut pd, 9, BAND, ExtrudeMode::Subtract);
    pd
}

/// Turns a ring as tall as the band, from `inner` to 13 mm from Z, as steps `id` and `id + 1`.
fn turn_ring(pd: &mut PersistentData, id: u128, inner: f64, mode: ExtrudeMode) {
    let half = BAND_HEIGHT / 2.0;
    let plane = SketchPlane::World(Plane::XZ);
    let profile = rect_sketch(plane, id * 100, (-13.0, -half), (-inner, half));
    add(pd, id, ModelingOperation::Sketch(profile));
    add(
        pd,
        id + 1,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(id),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: TAU,
            mode,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
    );
}

/// The area between a line `out` mm from the axis and the wall of `radius`, from `across.0` to
/// `across.1` mm along the line.
fn area_in_wall(radius: f64, out: f64, across: (f64, f64)) -> f64 {
    let under_arc = |y: f64| {
        let square = radius * radius;
        (y * (square - y * y).sqrt() + square * (y / radius).asin()) / 2.0
    };
    under_arc(across.1) - under_arc(across.0) - out * (across.1 - across.0)
}

fn grooved_volume() -> f64 {
    let beside_band = HEIGHT - BAND_HEIGHT;
    let block_outside = 6.0 * 5.0 - area_in_wall(SHAFT, 7.0, (-3.0, 3.0));
    PI * (BAND * BAND * BAND_HEIGHT + SHAFT * SHAFT * beside_band)
        + 2.0 * block_outside * beside_band
}

fn assert_sound(built: &BuiltModel, volume: f64, case: &str) {
    assert!(built.errors.is_empty(), "{case}: {:?}", built.errors);
    assert!(built.shape.is_valid(), "{case}");
    assert!(built.shape.meshes_whole(0.01), "{case}");
    let found = built.shape.volume();
    assert!(
        (found - volume).abs() < 1e-3,
        "{case}: {found} not {volume}"
    );
}

/// What the two bodies of `built` share.
fn intersection(built: &BuiltModel) -> ModelingOperation {
    let [target, tool] = &built.bodies[..] else {
        panic!("{} bodies", built.bodies.len());
    };
    ModelingOperation::Combine(Combine {
        target: Some(target.id.clone()),
        tools: vec![tool.id.clone()],
        mode: CombineMode::Intersect,
        keep_tools: false,
        gap: 0.0,
    })
}

/// What the shaft shares with a slot starting 7 mm from the axis, reaching from `below` under the
/// middle to `above` over it.
fn shared_with_slot(across: (f64, f64), below: f64, above: f64) -> f64 {
    let within = |half: f64| below.min(half) + above.min(half);
    let in_band = within(BAND_HEIGHT / 2.0);
    area_in_wall(BAND, 7.0, across) * in_band
        + area_in_wall(SHAFT, 7.0, across) * (within(HEIGHT / 2.0) - in_band)
}

#[test]
fn a_groove_flush_with_a_wall_leaves_the_wall_whole() {
    let pd = grooved_shaft();
    assert_sound(&pd.build(), grooved_volume(), "groove");
    // The body the groove was cut from shares its faces, so building again must find them whole.
    let cache = WalkCache::default();
    let first = pd.build_cached(&NoProject, &cache.walk());
    let again = pd.build_cached(&NoProject, &cache.walk());
    assert_sound(&first, grooved_volume(), "first");
    assert_sound(&again, grooved_volume(), "again");
}

#[test]
fn a_slot_through_a_grooved_shaft_changes_only_what_it_shares_with_it() {
    let groove = grooved_volume();
    let cache = WalkCache::default();
    // One slot in the free wall and one along the side of a block.
    for (name, corners, across) in [
        ("free", ((-1.0, 7.0), (1.0, 14.0)), (-1.0, 1.0)),
        ("beside", ((7.0, 3.0), (14.0, 4.0)), (3.0, 4.0)),
    ] {
        for (extent, below, above) in [
            (ExtrudeExtent::Blind { depth: 1.0 }, 0.0, 1.0),
            (ExtrudeExtent::Blind { depth: 4.5 }, 0.0, 4.5),
            (ExtrudeExtent::Blind { depth: -4.5 }, 4.5, 0.0),
            (ExtrudeExtent::Blind { depth: -7.0 }, 7.0, 0.0),
            (ExtrudeExtent::Symmetric { depth: 3.0 }, 1.5, 1.5),
            (ExtrudeExtent::Symmetric { depth: 4.0 }, 2.0, 2.0),
            (ExtrudeExtent::Symmetric { depth: HEIGHT }, 5.0, 5.0),
        ] {
            let tool = 7.0 * (across.1 - across.0) * (below + above);
            let shared = shared_with_slot(across, below, above);
            for (mode, volume) in [
                (ExtrudeMode::Add, groove + tool - shared),
                (ExtrudeMode::Subtract, groove - shared),
                (ExtrudeMode::NewBody, groove + tool),
            ] {
                let mut pd = grooved_shaft();
                let slot = rect_sketch(SketchPlane::World(Plane::XY), 1100, corners.0, corners.1);
                add(&mut pd, 11, ModelingOperation::Sketch(slot));
                add(&mut pd, 12, extrude(11, extent.clone(), mode));
                let case = format!("{name} {extent:?} {mode:?}");
                assert_sound(&pd.build(), volume, &case);
                let resumed = pd.build_cached(&NoProject, &cache.walk());
                assert_sound(&resumed, volume, &format!("{case} resumed"));
                if mode == ExtrudeMode::NewBody {
                    add(&mut pd, 13, intersection(&resumed));
                    assert_sound(&pd.build(), shared, &format!("{case} intersected"));
                }
            }
        }
    }
}

/// The kernel leaves out most of the body or faces the view can't draw where walls lie this near to each
/// other, and its own checks pass some of that.
#[test]
fn a_ring_a_hair_off_a_wall_builds_right_or_fails() {
    let symmetric = ExtrudeExtent::Symmetric { depth: HEIGHT };
    let mut shaft = PersistentData::default();
    add(&mut shaft, 1, ModelingOperation::Sketch(circle(BAND)));
    add(
        &mut shaft,
        2,
        extrude(1, symmetric.clone(), ExtrudeMode::Add),
    );
    let block = rect_sketch(SketchPlane::World(Plane::XY), 300, (7.0, -3.0), (12.0, 3.0));
    add(&mut shaft, 3, ModelingOperation::Sketch(block));
    add(&mut shaft, 4, extrude(3, symmetric, ExtrudeMode::Add));
    let block_outside = 30.0 - area_in_wall(BAND, 7.0, (-3.0, 3.0));
    let body = (PI * BAND * BAND + block_outside) * HEIGHT;
    let ring = PI * (13.0 * 13.0 - BAND * BAND) * BAND_HEIGHT;
    let shared = block_outside * BAND_HEIGHT;
    let mut built_right = 0;
    for gap in [-1e-5, -1e-6, -3e-7, 3e-7, 1e-6, 1e-5] {
        for (mode, volume) in [
            (ExtrudeMode::Subtract, body - shared),
            (ExtrudeMode::Add, body + ring - shared),
        ] {
            let mut pd = shaft.clone();
            turn_ring(&mut pd, 5, BAND + gap, mode);
            let built = pd.build();
            let case = format!("{gap} {mode:?}");
            let expected = if built.errors.is_empty() {
                built_right += 1;
                volume
            } else {
                let error = built.errors[0].error.to_string();
                let expected = [
                    "The revolve could not be combined with the body. Try a slightly different size or position.",
                    "This can't be joined where it touches the body only along a line. Move it into the body or away from it.",
                ];
                assert!(expected.contains(&error.as_str()), "{case}: {error}");
                body
            };
            let found = built.shape.volume();
            assert!(
                (found - expected).abs() < 0.01,
                "{case}: {found} not {expected}"
            );
            assert!(built.shape.meshes_whole(0.01), "{case}");
        }
    }
    assert!(built_right >= 10, "{built_right} of 12");
}

/// Tells the reader to end when dropped, so a step that panics fails the test instead of hanging it.
struct Finish<'a>(&'a AtomicBool);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Merging faces writes into the edges the merge keeps, and other threads read those of a model once it is
/// built, so the steps after it have to merge on copies.
#[test]
fn steps_built_on_a_model_other_threads_read_leave_it_as_it_was() {
    let cache = WalkCache::default();
    let shown = grooved_shaft()
        .build_cached(&NoProject, &cache.walk())
        .shape;
    // Copying it for the next walk adds it to a compound, which clears one flag of it.
    Compound::builder().add(&shown).build();
    let saved = shown.write_binary().unwrap();
    let done = AtomicBool::new(false);
    let mut errors = Vec::new();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                assert!(shown.deep_copy().unwrap().meshes_whole(0.1));
            }
        });
        let _finish = Finish(&done);
        // The first slot ends flush with the block's top.
        for (id, depth) in [(11, HEIGHT / 2.0), (21, -4.5), (31, HEIGHT)] {
            let mut pd = grooved_shaft();
            let plane = SketchPlane::World(Plane::XY);
            let slot = rect_sketch(plane, id * 100, (7.0, 3.0), (14.0, 4.0));
            add(&mut pd, id, ModelingOperation::Sketch(slot));
            let extent = ExtrudeExtent::Blind { depth };
            add(&mut pd, id + 1, extrude(id, extent, ExtrudeMode::Add));
            errors.extend(pd.build_cached(&NoProject, &cache.walk()).errors);
        }
    });
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        shown.write_binary().unwrap() == saved,
        "a later step wrote into the model"
    );
}
