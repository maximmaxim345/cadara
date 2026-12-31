//! What a build does not work out, its step failing with a reason instead.

use modeling_module::operation::coil::{Coil, MAX_TURNS};
use modeling_module::operation::gear::{Gear, GearType};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::pattern::{
    Axis, Pattern, PatternSource, SecondDirection, WorldAxis, MAX_COUNT,
};
use modeling_module::operation::sketch::{
    ComputeRegionsError, Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::profile::{build_profile, MAX_CROSSINGS};
use modeling_module::step_error::{
    CoilError, GearError, HoleError, PatternError, SketchError, StepError, WalkError,
};
use sketch_solver::math;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::{add, cube};

const STEP: Uuid = Uuid::from_u128(500);

/// The error of `operation` after a unit cube of steps 1 and 2.
fn failure(operation: ModelingOperation) -> WalkError {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    add(&mut pd, STEP.as_u128(), operation);
    let errors = pd.build().errors;
    let [StepError { step, error, .. }] = errors.as_slice() else {
        panic!("one step fails: {errors:?}");
    };
    assert_eq!(*step, STEP);
    error.clone()
}

/// `count` triangles about one center, each crossing every other at six points.
fn star(count: u32) -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    for i in 0..count {
        let turn = TAU / 3.0 * f64::from(i) / f64::from(count);
        let corners: Vec<Uuid> = (0..3)
            .map(|corner| {
                let angle = TAU / 3.0 * f64::from(corner) + turn;
                let id = Uuid::from_u128(1000 + sketch.points.len() as u128);
                let pos = Point2D::new(10.0 * math::cos(angle), 10.0 * math::sin(angle));
                let fixed = false;
                sketch.points.push((id, SketchPoint { pos, fixed }));
                id
            })
            .collect();
        for corner in 0..3 {
            sketch.entities.push((
                Uuid::from_u128(100_000 + sketch.entities.len() as u128),
                SketchEntity::Line {
                    start: corners[corner],
                    end: corners[(corner + 1) % 3],
                },
            ));
        }
    }
    sketch
}

#[test]
fn a_sketch_with_too_many_crossings_fails_without_regions() {
    let count = 100;
    assert!(6 * count * (count - 1) / 2 > u32::try_from(MAX_CROSSINGS).unwrap());
    let sketch = star(count);
    assert!(build_profile(STEP, &sketch).regions.is_empty());
    assert_eq!(
        failure(ModelingOperation::Sketch(sketch)),
        SketchError::Regions(ComputeRegionsError::TooManyCrossings).into()
    );
}

#[test]
fn a_pattern_of_too_many_copies_fails() {
    let grid = |count, rows: Option<u32>| {
        failure(ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(2)]),
            direction: Axis::world(WorldAxis::X),
            count,
            spacing: 1.0,
            second: rows.map(|count| SecondDirection {
                direction: Axis::world(WorldAxis::Y),
                count,
                spacing: 1.0,
            }),
        }))
    };
    let linear = |count| grid(count, None);
    assert_eq!(linear(u32::MAX), PatternError::TooMany.into());
    assert_eq!(linear(MAX_COUNT + 1), PatternError::TooMany.into());
    assert_eq!(grid(2, Some(MAX_COUNT)), PatternError::TooManyInRows.into());
    assert_eq!(grid(u32::MAX, Some(u32::MAX)), PatternError::TooMany.into());
    assert_eq!(
        PatternError::TooMany.to_string(),
        "Enter a count of 10000 or less."
    );
}

#[test]
fn a_coil_of_too_many_turns_fails() {
    let turns = |revolutions| {
        failure(ModelingOperation::Coil(Coil {
            axis: Some(Axis::world(WorldAxis::Z)),
            revolutions,
            ..Coil::default()
        }))
    };
    assert_eq!(turns(MAX_TURNS + 1.0), CoilError::TooManyTurns.into());
    assert_eq!(turns(1e9), CoilError::TooManyTurns.into());
}

/// The outline of a gear lists each of its teeth, so this many would take tens of gigabytes.
#[test]
fn a_gear_of_too_many_teeth_fails() {
    for kind in [GearType::Outside, GearType::Ring, GearType::Rack] {
        for teeth in [Gear::MOST_BUILT_TEETH + 1, 1 << 31, u32::MAX] {
            let gear = Gear {
                kind,
                teeth,
                ..Gear::default()
            };
            assert!(gear.size() > f64::from(teeth));
            assert_eq!(
                failure(ModelingOperation::Gear(gear)),
                GearError::TooManyTeeth.into()
            );
        }
    }
    assert_eq!(
        GearError::TooManyTeeth.to_string(),
        "Enter 200 teeth or fewer."
    );
}

/// A tool other than the app may have saved more teeth than the field takes.
#[test]
fn a_gear_of_more_teeth_than_its_field_takes_builds() {
    let mut pd = PersistentData::default();
    let teeth = Gear::MOST_TEETH + 1;
    let gear = Gear {
        teeth,
        ..Gear::default()
    };
    add(&mut pd, STEP.as_u128(), ModelingOperation::Gear(gear));
    let built = pd.build();
    assert_eq!(built.errors, []);
    // Four faces a tooth, the top and the bottom.
    assert_eq!(built.shape.faces().count(), 4 * teeth as usize + 2);
}

/// The cells coincident curves are found by end far below what a number holds.
#[test]
fn a_triangle_larger_than_any_part_has_no_region() {
    let mut sketch = star(1);
    for (_, point) in &mut sketch.points {
        point.pos = Point2D::new(point.pos.x * 1e18, point.pos.y * 1e18);
    }
    assert!(build_profile(STEP, &sketch).regions.is_empty());
}

/// The kernel crashes on a bore and its tip where the square of their distance is no number.
#[test]
fn a_hole_as_far_out_as_a_number_goes_fails() {
    let hole = Hole {
        centers: vec![Point2D::new(f64::MAX, 0.0)],
        ..Hole::default()
    };
    assert!(hole.drill.is_some());
    assert_eq!(
        failure(ModelingOperation::Hole(hole)),
        HoleError::Kernel.into()
    );
}
