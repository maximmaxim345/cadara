//! Sheets the Contour flange step bends, laid flat at the length of their legs and bends.
#![cfg(not(target_arch = "wasm32"))]

use model_io::flat::unfold::Unfolded;
use model_io::path2::bounds;
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use module::DataSection;
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

const K: f64 = 0.44;
const WIDTH: f64 = 25.0;
const THICKNESS: f64 = 2.0;
const RADIUS: f64 = 3.0;

/// Lines joined through `points`, numbered from 200.
fn lines(points: &[(f64, f64)]) -> Sketch {
    let id = Uuid::from_u128;
    let count = points.len() as u128;
    Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (100..)
            .zip(points)
            .map(|(point, &(x, y))| {
                let pos = Point2D::new(x, y);
                (id(point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..count - 1)
            .map(|i| {
                let (start, end) = (id(100 + i), id(101 + i));
                (id(200 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    }
}

/// The sheet along lines through `points`, laid flat.
fn laid_flat(points: &[(f64, f64)], flipped: bool) -> Unfolded {
    laid_flat_along(lines(points), flipped)
}

/// The sheet to the left of the curves of `sketch`, or to their right when `flipped`, laid flat.
fn laid_flat_along(sketch: Sketch, flipped: bool) -> Unfolded {
    let id = Uuid::from_u128;
    let mut flange = ContourFlange {
        curve: CurveChain {
            sketch: id(1),
            curves: sketch.entities.iter().map(|(id, _)| *id).collect(),
        },
        width: WIDTH,
        thickness: THICKNESS,
        bend_radius: RADIUS,
        ..ContourFlange::default()
    };
    flange.put_right_of(|_| flipped);
    let mut part = PersistentData::default();
    for (step, operation) in [
        (1, ModelingOperation::Sketch(sketch)),
        (2, ModelingOperation::ContourFlange(flange)),
    ] {
        part.apply(ModelingTransaction::Create(Create {
            id: id(step),
            name: format!("Step {step}"),
            before: None,
            operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
    }
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Unfolded::of(&built.shape, None, K).expect("a bent sheet lies flat")
}

/// Checks the outline against `length` along the curve, and that nothing is doubted.
fn assert_flat(unfolded: &Unfolded, length: f64, bends: usize) {
    let [low, high] = bounds(&unfolded.flat.cut).unwrap();
    let mut size = [high[0] - low[0], high[1] - low[1]];
    size.sort_by(f64::total_cmp);
    let mut expected = [WIDTH, length];
    expected.sort_by(f64::total_cmp);
    assert!(
        (size[0] - expected[0]).abs() < 1e-6 && (size[1] - expected[1]).abs() < 1e-6,
        "{size:?} is not {expected:?}"
    );
    assert_eq!(unfolded.bends.len(), bends);
    assert!(unfolded.doubts.is_empty(), "{:?}", unfolded.doubts);
}

fn bend(angle: f64) -> f64 {
    K.mul_add(THICKNESS, RADIUS) * angle
}

#[test]
fn an_open_u_with_four_legs_lies_flat() {
    let points = [
        (0.0, 30.0),
        (0.0, 0.0),
        (50.0, 0.0),
        (50.0, 30.0),
        (40.0, 30.0),
    ];
    for (flipped, taken) in [(false, RADIUS + THICKNESS), (true, RADIUS)] {
        let unfolded = laid_flat(&points, flipped);
        let legs = 6.0f64.mul_add(-taken, 120.0);
        assert_flat(&unfolded, 3.0f64.mul_add(bend(FRAC_PI_2), legs), 3);
        for found in &unfolded.bends {
            assert!((found.radius - RADIUS).abs() < 1e-9 && (found.angle - FRAC_PI_2).abs() < 1e-9);
        }
    }
}

#[test]
fn a_step_whose_bends_meet_without_a_flat_lies_flat() {
    // One bend takes 5 of the line between them, the other one 3.
    let unfolded = laid_flat(&[(0.0, 0.0), (30.0, 0.0), (30.0, 8.0), (60.0, 8.0)], false);
    assert_flat(&unfolded, 2.0f64.mul_add(bend(FRAC_PI_2), 52.0), 2);
}

#[test]
fn corners_of_other_angles_lie_flat_on_both_sides() {
    for turn in [30.0f64, 45.0, 120.0, 150.0] {
        let turn = turn.to_radians();
        let points = [
            (-60.0, 0.0),
            (0.0, 0.0),
            (60.0 * turn.cos(), 60.0 * turn.sin()),
        ];
        for (flipped, on_curve) in [(false, RADIUS + THICKNESS), (true, RADIUS)] {
            let legs = (2.0 * on_curve).mul_add(-(turn / 2.0).tan(), 120.0);
            let unfolded = laid_flat(&points, flipped);
            assert_flat(&unfolded, legs + bend(turn), 1);
            assert!((unfolded.bends[0].angle - turn).abs() < 1e-9);
        }
    }
}

#[test]
fn a_drawn_arc_lies_flat_as_a_bend_of_its_own_radius() {
    let id = Uuid::from_u128;
    for (flipped, inside) in [(false, 10.0 - THICKNESS), (true, 10.0)] {
        // A quarter turn to the left between two lines of 40.
        let mut sketch = lines(&[(0.0, 0.0), (40.0, 0.0), (50.0, 10.0), (50.0, 50.0)]);
        let pos = Point2D::new(40.0, 10.0);
        sketch
            .points
            .push((id(150), SketchPoint { pos, fixed: false }));
        sketch.entities[1].1 = SketchEntity::Arc {
            center: id(150),
            start: id(101),
            end: id(102),
        };
        let unfolded = laid_flat_along(sketch, flipped);
        let arc = K.mul_add(THICKNESS, inside) * FRAC_PI_2;
        assert_flat(&unfolded, 80.0 + arc, 1);
        assert!((unfolded.bends[0].radius - inside).abs() < 1e-9);
    }
}
