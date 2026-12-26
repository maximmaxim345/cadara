//! What the Contour flange dialog starts a new sheet with and how it takes another curve.

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::open_chain::OpenChain;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::session_data::SessionData;
use modeling_module::tool::contour_flange::{size_to_curve, start, take_curve, Sheet};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::StepTool;
use module::DataSection;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: Uuid = Uuid::from_u128(1);

/// Lines joined through `points`, numbered from 100.
fn lines(points: &[(f64, f64)]) -> Sketch {
    let point = |i: usize| Uuid::from_u128(200 + i as u128);
    Sketch {
        points: points
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                let pos = Point2D::new(x, y);
                (point(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..points.len() - 1)
            .map(|i| {
                let (start, end) = (point(i), point(i + 1));
                (line(i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    }
}

const fn line(i: usize) -> Uuid {
    Uuid::from_u128(100 + i as u128)
}

fn chain(lines: &[usize]) -> CurveChain {
    CurveChain {
        sketch: SKETCH,
        curves: lines.iter().map(|&i| line(i)).collect(),
    }
}

fn open(sketch: &Sketch, chain: &CurveChain) -> OpenChain {
    OpenChain::of(sketch, &chain.curves).expect("the lines are one open chain")
}

/// A part holding contour flanges of these thicknesses and bend radii, numbered from 10.
fn part_with(sheets: &[(f64, f64)]) -> PersistentData {
    let mut pd = PersistentData::default();
    for (i, &(thickness, bend_radius)) in (10..).zip(sheets) {
        let flange = ContourFlange {
            thickness,
            bend_radius,
            ..ContourFlange::default()
        };
        add(&mut pd, i, ModelingOperation::ContourFlange(flange));
    }
    pd
}

/// The thickness and bend radius a new flange before the step `before` of `part` starts with.
fn started(part: &PersistentData, before: Option<u128>) -> (f64, f64) {
    let session = SessionData::default();
    let last = StepTool::new(part, &session).last_sheet(before.map(Uuid::from_u128), &[]);
    let mut flange = ContourFlange::default();
    start(&mut flange, last);
    (flange.thickness, flange.bend_radius)
}

#[test]
fn a_new_flange_is_as_thick_and_as_round_as_the_newest_one() {
    let part = part_with(&[(1.0, 1.5), (3.0, 4.0)]);
    assert_eq!(started(&part, None), (3.0, 4.0));
}

#[test]
fn a_new_flange_before_another_takes_the_sheet_of_the_ones_before_it() {
    let part = part_with(&[(1.0, 1.5), (3.0, 4.0)]);
    assert_eq!(started(&part, Some(11)), (1.0, 1.5));
    let first = ContourFlange::default();
    assert_eq!(
        started(&part, Some(10)),
        (first.thickness, first.bend_radius)
    );
}

#[test]
fn a_suppressed_flange_says_nothing_about_the_sheet() {
    let mut part = part_with(&[(1.0, 1.5), (3.0, 4.0)]);
    part.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(11),
        suppressed: true,
    });
    assert_eq!(started(&part, None), (1.0, 1.5));
}

#[test]
fn a_new_flange_takes_the_values_the_expressions_of_the_newest_one_have_now() {
    let mut part = part_with(&[(2.0, 2.0)]);
    for value in ["2", "3"] {
        part.apply(ModelingTransaction::SetParameter(Parameter::new(
            "sheet", value,
        )));
        for (number, text) in [
            (Number::Thickness, "sheet"),
            (Number::BendRadius, "sheet * 2"),
        ] {
            part.apply(ModelingTransaction::SetExpression {
                step_id: Uuid::from_u128(10),
                input: Input::Number(number),
                expression: Some(Expression::new(text, Units::default())),
                settled: None,
            });
        }
    }
    part.apply(ModelingTransaction::SetParameter(Parameter::new(
        "sheet", "4",
    )));
    assert_eq!(started(&part, None), (4.0, 8.0));
}

#[test]
fn a_first_flange_is_half_as_wide_as_its_curve_and_thin_along_a_small_one() {
    for (length, width, thickness) in [(110.0, 50.0, 2.0), (8.0, 2.0, 0.2)] {
        let sketch = lines(&[(0.0, 0.0), (length, 0.0)]);
        let mut flange = ContourFlange::default();
        size_to_curve(
            &mut flange,
            &open(&sketch, &chain(&[0])),
            None,
            Rounding::Millimeters,
        );
        assert_eq!(
            (flange.width, flange.thickness, flange.bend_radius),
            (width, thickness, thickness)
        );
    }
}

#[test]
fn a_later_flange_keeps_the_sheet_of_the_part_along_a_small_curve() {
    let last = Some(Sheet {
        thickness: Some(3.0),
        bend_radius: 4.0,
    });
    let sketch = lines(&[(0.0, 0.0), (8.0, 0.0)]);
    let mut flange = ContourFlange::default();
    start(&mut flange, last);
    size_to_curve(
        &mut flange,
        &open(&sketch, &chain(&[0])),
        last,
        Rounding::Millimeters,
    );
    assert_eq!((flange.thickness, flange.bend_radius), (3.0, 4.0));
}

/// The flange along `curve` of `sketch` that comes after `before`.
fn taken(sketch: &Sketch, curve: CurveChain, before: &ContourFlange) -> ContourFlange {
    let mut flange = ContourFlange {
        curve,
        ..before.clone()
    };
    let chain = open(sketch, &flange.curve);
    take_curve(&mut flange, before, &chain);
    flange
}

/// Whether the sheet lies to the right of lines through `points`.
fn right_along(points: &[(f64, f64)]) -> bool {
    let all: Vec<usize> = (0..points.len() - 1).collect();
    taken(&lines(points), chain(&all), &ContourFlange::default()).lies_right()
}

#[test]
fn a_new_curve_gets_the_sheet_on_the_side_it_turns_to() {
    assert!(!right_along(&[(0.0, 30.0), (0.0, 0.0), (50.0, 0.0)]));
    assert!(right_along(&[(0.0, 0.0), (0.0, 30.0), (50.0, 30.0)]));
    assert!(!right_along(&[(0.0, 0.0), (50.0, 0.0)]));
}

/// A Z, which turns as far to one side as to the other.
const Z: [(f64, f64); 4] = [(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (60.0, 20.0)];

/// `sketch` with the line `i` drawn from its other end.
fn turned(mut sketch: Sketch, i: usize) -> Sketch {
    if let SketchEntity::Line { start, end } = &mut sketch.entities[i].1 {
        std::mem::swap(start, end);
    }
    sketch
}

#[test]
fn a_curve_with_a_line_drawn_anew_keeps_its_side_by_the_others() {
    let mut flipped = taken(&lines(&Z), chain(&[0, 1, 2]), &ContourFlange::default());
    flipped.flip();
    assert!(flipped.lies_right());
    // The first line was deleted and drawn again, once from each end.
    for backward in [false, true] {
        let mut sketch = lines(&Z);
        if backward {
            sketch = turned(sketch, 0);
        }
        let new = Uuid::from_u128(300);
        sketch.entities[0].0 = new;
        for curves in [[new, line(1), line(2)], [line(2), line(1), new]] {
            let curve = CurveChain {
                sketch: SKETCH,
                curves: curves.to_vec(),
            };
            let flange = taken(&sketch, curve, &flipped);
            assert_eq!(flange.right_of.contains(&new), !backward);
            assert!(flange.right_of.contains(&line(1)) && flange.right_of.contains(&line(2)));
        }
    }
}

#[test]
fn a_curve_that_grew_keeps_its_side_whichever_line_was_clicked() {
    let short = lines(&Z[1..]);
    let flange = taken(&short, chain(&[0, 1]), &ContourFlange::default());
    // The grown curve turns as far left as right, so on its own it would take the left.
    let mut long = lines(&[Z[1], Z[2], Z[3], (60.0, 50.0)]);
    long = turned(long, 2);
    for curves in [[0, 1, 2], [2, 1, 0]] {
        let grown = taken(&long, chain(&curves), &flange);
        assert_eq!(grown.right_of, [line(0), line(1)]);
    }
}

#[test]
fn another_curve_decides_the_side_again() {
    let sketch = lines(&[(0.0, 30.0), (0.0, 0.0), (50.0, 0.0)]);
    let elsewhere = ContourFlange {
        curve: CurveChain {
            sketch: Uuid::from_u128(2),
            ..chain(&[0])
        },
        right_of: vec![line(0)],
        ..ContourFlange::default()
    };
    assert!(!taken(&sketch, chain(&[0, 1]), &elsewhere).lies_right());
}

#[test]
fn flipping_twice_changes_nothing() {
    let sketch = turned(lines(&Z), 1);
    let flange = taken(&sketch, chain(&[0, 1, 2]), &ContourFlange::default());
    let mut flipped = flange.clone();
    flipped.flip();
    assert_ne!(flipped, flange);
    flipped.flip();
    assert_eq!(flipped, flange);
}
