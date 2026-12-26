//! A view from the other side shows the same lines, only others of them hidden.
//!
//! This needs no record and no kernel, so it also finds what a wrong record would hold on to. It
//! asks for a line beside each line and not for the same length in all: where two edges lie almost
//! on each other, one view can draw both and the other one of them.
//!
//! It can't see what both views lose, which lines are hidden, or what two lines of one view draw
//! twice when the opposite view does too.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::baselines;
use common::differences::{missing, Line};
use occara::geom::{Direction as Axis, Point, Transformation};
use occara::shape::Shape;
use view_lines::{view_lines, Direction, Solid};

/// How many millimeters of one view the opposite one may lack, from the ends of its lines.
const WITHIN: f64 = 0.1;
/// How much their lengths in all may differ, as a part of the whole and in millimeters.
const LENGTH: (f64, f64) = (0.03, 15.0);

/// How far a line may go back over itself. An outline ends up to two thousandths of a millimeter past
/// the place it turns at, since places closer than one count as one and the line leaves out as much.
const BACK: f64 = 2e-3;

/// The lines of `solids` from `from`, mirrored as the opposite view has them when `turned`.
fn lines(solids: &[Solid], from: Direction, turned: bool) -> Vec<Line> {
    // The view from below is upside down, all others go around the upright axis.
    let mirror = match (turned, from) {
        (false, _) => [1.0, 1.0],
        (true, Direction::Bottom) => [1.0, -1.0],
        (true, _) => [-1.0, 1.0],
    };
    view_lines(solids, from.frame())
        .iter()
        .map(|line| {
            let points = line.curve.points(0.001).into_iter();
            points
                .map(|[x, y]| [x * mirror[0], y * mirror[1]])
                .collect()
        })
        .collect()
}

fn length(lines: &[Line]) -> f64 {
    let segments = lines.iter().flat_map(|line| line.windows(2));
    segments
        .map(|p| libm::hypot(p[1][0] - p[0][0], p[1][1] - p[0][1]))
        .sum()
}

/// Whether `line` goes back over itself, which draws a stretch twice.
fn turns_back(line: &Line) -> bool {
    let step = |a: [f64; 2], b: [f64; 2]| [b[0] - a[0], b[1] - a[1]];
    let steps: Vec<_> = line
        .windows(2)
        .map(|p| step(p[0], p[1]))
        .map(|d| (d, libm::hypot(d[0], d[1])))
        .filter(|(_, size)| *size > 1e-3)
        .collect();
    steps.windows(2).any(|pair| {
        let [(a, l), (b, m)] = [pair[0], pair[1]];
        l.min(m) > BACK && a[0] * b[0] + a[1] * b[1] < -0.9 * l * m
    })
}

fn differences(name: &str, shape: &Shape) -> Vec<String> {
    let solids = Solid::read_all(shape).unwrap();
    [
        (Direction::Front, Direction::Back),
        (Direction::Left, Direction::Right),
        (Direction::Top, Direction::Bottom),
    ]
    .into_iter()
    .filter_map(|(from, back)| {
        let (here, there) = (lines(&solids, from, false), lines(&solids, back, true));
        let lacks = [missing(&here, &there), missing(&there, &here)];
        let long = [length(&here), length(&there)];
        let same = lacks.iter().all(|&lacks| lacks < WITHIN)
            && !here.iter().chain(&there).any(turns_back)
            && (long[0] - long[1]).abs() < (LENGTH.0 * long[0]).min(LENGTH.1);
        (!same).then(|| format!("{name} {from:?}: lacks {lacks:.3?} of {long:.3?}"))
    })
    .collect()
}

#[test]
fn opposite_views_of_the_shapes_draw_the_same_lines() {
    let mut off = Vec::new();
    for (name, shape) in common::all() {
        off.extend(differences(&name, &shape));
    }
    assert!(off.is_empty(), "{off:#?}");
}

#[test]
fn opposite_views_of_the_projects_draw_the_same_lines() {
    let mut off = Vec::new();
    for name in baselines::names() {
        for (title, shape) in baselines::models(name) {
            off.extend(differences(&format!("{name}/{title}"), &shape));
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// Two parts of an outline can overlap a little where they join. Seen at these angles, a line went back up to 0.008 mm there.
#[test]
fn parts_of_an_outline_that_overlap_join_without_a_step_back() {
    let (_, coil) = baselines::models("coil").remove(0);
    for (degrees, from) in [
        (54.75, Direction::Back),
        (58.0, Direction::Right),
        (62.5, Direction::Back),
    ] {
        let around = Point::origin().axis_with(&Axis::z());
        let turn = Transformation::rotation(&around, f64::to_radians(degrees));
        let turned = coil.transform_op(&turn).shape().unwrap();
        let lines = lines(&Solid::read_all(&turned).unwrap(), from, false);
        assert!(!lines.iter().any(turns_back), "{degrees} {from:?}");
    }
}
