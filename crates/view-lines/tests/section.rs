//! The lines of solids cut open.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use occara::shape::Shape;
use std::f64::consts::{FRAC_PI_4, PI, TAU};
use view_lines::{
    section_lines, view_lines, Curve2, Direction, Frame, Hatch, Item, LineKind, Options, Placed,
    Section, Solid, ViewLine, Work,
};

const HATCH: Hatch = Hatch {
    turn: FRAC_PI_4,
    spacing: 0.1,
};

/// The lines of the solids of `shape` seen from the front, cut open at `y`.
fn cut(shape: &Shape, y: f64) -> Vec<ViewLine> {
    cut_from(shape, Direction::Front.frame(), -y)
}

fn cut_from(shape: &Shape, frame: Frame, depth: f64) -> Vec<ViewLine> {
    let solids = Solid::read_all(shape).unwrap();
    let hatches = vec![Some(HATCH); solids.len()];
    section_lines(&solids, frame, Section { depth, hatches })
}

fn contours(lines: &[ViewLine]) -> Vec<&ViewLine> {
    let is_cut = |line: &&ViewLine| matches!(line.from.item, Item::Cut(_));
    lines.iter().filter(is_cut).collect()
}

/// The area the hatching of `solid` covers.
fn hatched(lines: &[ViewLine], solid: u32) -> f64 {
    let own = (lines.iter())
        .filter(|line| !line.hidden && line.kind == LineKind::Hatch && line.from.solid == solid);
    own.map(|line| line.curve.length(0.01)).sum::<f64>() * HATCH.spacing
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() < by
}

fn length(lines: &[&ViewLine]) -> f64 {
    lines.iter().map(|line| line.curve.length(1e-5)).sum()
}

#[test]
fn a_drilled_block_shows_its_walls_and_what_lies_behind_them() {
    let block = common::block([-10.0, -10.0, 0.0], [20.0, 20.0, 20.0]);
    let block = block
        .subtract(&common::rod([0.0, 0.0, -1.0], 5.0, 22.0))
        .unwrap();
    let lines = cut(&block, 0.0);
    let outline = contours(&lines);
    // Two rectangles of 5 x 20 mm.
    assert_eq!(outline.len(), 8, "{outline:#?}");
    let round = length(&outline);
    assert!(near(round, 100.0, 1e-6), "{round} {outline:#?}");
    assert!((outline.iter()).all(|line| matches!(line.curve, Curve2::Line(_)) && !line.hidden));
    assert!(near(hatched(&lines, 0), 200.0, 0.5));
    // The rims of the hole behind the cut are lines from wall to wall.
    let behind = |line: &&ViewLine| !line.hidden && matches!(line.from.item, Item::Edge(_));
    let rims: Vec<_> = lines.iter().filter(behind).collect();
    assert!(near(length(&rims), 20.0, 1e-3), "{rims:#?}");
    // The hole hides nothing before the plane, so only the back edges of the block are dashed.
    let hidden: Vec<_> = lines.iter().filter(|line| line.hidden).collect();
    assert!(hidden.is_empty(), "{hidden:#?}");
}

#[test]
fn round_bodies_are_cut_along_exact_curves() {
    let rod = common::rod([0.0; 3], 10.0, 30.0);
    // Off the middle, where the triangles leave the round face the most.
    let off = 6.0;
    let lines = cut(&rod, off);
    let outline = contours(&lines);
    assert_eq!(outline.len(), 4);
    let round = length(&outline);
    assert!(
        near(round, 2.0 * (30.0 + 16.0), 1e-6),
        "{round} {outline:#?}"
    );

    let lines = cut_from(&rod, Direction::Top.frame(), 12.0);
    let [circle] = contours(&lines)[..] else {
        panic!("one circle, not {lines:#?}");
    };
    assert!(
        matches!(circle.curve, Curve2::Arc { radius, sweep, .. } if near(radius, 10.0, 1e-9) && near(sweep, TAU, 1e-9))
    );

    // Slanted by 45 degrees, clear of both ends.
    let slanted = Frame::new([1.0, 0.0, 0.0], [0.0, 1.0, 1.0]).unwrap();
    let depth = slanted.project([0.0, 0.0, 15.0])[2];
    let lines = cut_from(&rod, slanted, depth);
    let [ellipse] = contours(&lines)[..] else {
        panic!("one ellipse, not {lines:#?}");
    };
    let Curve2::Ellipse {
        major,
        ratio,
        sweep,
        ..
    } = ellipse.curve
    else {
        panic!("{ellipse:?}");
    };
    assert!(near(major[0] * major[0] + major[1] * major[1], 200.0, 1e-9));
    assert!(near(ratio, 0.5_f64.sqrt(), 1e-9) && near(sweep, TAU, 1e-9));
    assert!(near(hatched(&lines, 0), PI * 100.0 * 2.0_f64.sqrt(), 1.0));

    let lines = cut(&common::ball(10.0), 6.0);
    let outline = contours(&lines);
    let arcs = outline
        .iter()
        .all(|line| matches!(line.curve, Curve2::Arc { radius, .. } if near(radius, 8.0, 1e-9)));
    assert!(
        arcs && near(length(&outline), TAU * 8.0, 1e-3),
        "{outline:#?}"
    );
}

#[test]
fn faces_without_a_formula_are_cut_closely() {
    // Through the middle of the ring its cut is two circles.
    let lines = cut(&common::ring(20.0, 6.0), 0.0);
    let outline = contours(&lines);
    assert!(
        near(length(&outline), 2.0 * TAU * 6.0, 0.02),
        "{outline:#?}"
    );
    assert!(near(hatched(&lines, 0), 2.0 * PI * 36.0, 1.0));
    // A bottle has threads and lofts.
    let lines = cut(&common::bottle(), 0.0);
    assert!(hatched(&lines, 0) > 100.0);
}

#[test]
fn a_part_that_stands_whole_covers_the_cut_beside_it() {
    let pinned = common::pinned();
    let solids = Solid::read_all(&pinned).unwrap();
    let frame = Direction::Front.frame();
    let section = |hatches| Section {
        depth: -15.0,
        hatches,
    };
    let both = section_lines(&solids, frame, section(vec![Some(HATCH); 2]));
    assert!(near(hatched(&both, 0), 300.0, 1.0));
    assert!(near(hatched(&both, 1), 300.0, 1.0));
    let whole = section_lines(&solids, frame, section(vec![Some(HATCH), None]));
    assert!(near(hatched(&whole, 0), 300.0, 1.0));
    assert!(near(hatched(&whole, 1), 0.0, 1e-9));
    let pin = |line: &&ViewLine| line.from.solid == 1 && !line.hidden;
    let uncut = view_lines(&solids[1..], frame);
    let uncut: Vec<_> = uncut.iter().filter(|line| !line.hidden).collect();
    let shown: Vec<_> = whole.iter().filter(pin).collect();
    // The pin is as wide as the hole, so the walls of the hole share its sides.
    let [shown_long, uncut_long] = [&shown, &uncut].map(|lines| length(lines));
    assert!(
        shown_long >= uncut_long - 2.0 * 10.0 - 0.1,
        "{shown_long} {uncut_long} {shown:#?} {uncut:#?}"
    );
    // Behind a cut block a whole pin shows all of its front.
    let behind = section_lines(&solids, frame, section(vec![None, Some(HATCH)]));
    assert!(
        near(hatched(&behind, 1), 200.0, 1.0),
        "the block covers the rest"
    );
}

#[test]
fn a_whole_part_before_the_plane_goes_with_the_rest_there() {
    let two = common::together(&[
        common::block([0.0; 3], [10.0, 10.0, 10.0]),
        common::block([0.0, 30.0, 0.0], [10.0, 10.0, 10.0]),
    ]);
    let solids = Solid::read_all(&two).unwrap();
    let section = |y: f64| Section {
        depth: -y,
        hatches: vec![None, Some(HATCH)],
    };
    let frame = Direction::Front.frame();
    let lines = section_lines(&solids, frame, section(35.0));
    assert!(near(hatched(&lines, 1), 100.0, 1.0));
    assert!(lines.iter().all(|line| line.from.solid == 1), "{lines:#?}");
    // One the plane runs through stands whole before it.
    let lines = section_lines(&solids, frame, section(5.0));
    assert!(lines.iter().any(|line| line.from.solid == 0), "{lines:#?}");
}

#[test]
fn a_plane_along_a_face_or_past_the_model_cuts_nothing() {
    let block = common::block([0.0; 3], [20.0, 20.0, 20.0]);
    for y in [0.0, -5.0] {
        let lines = cut(&block, y);
        assert_eq!(
            lines,
            view_lines(&Solid::read_all(&block).unwrap(), Direction::Front.frame())
        );
    }
    // All of it lies before the plane.
    for y in [20.0, 30.0] {
        assert!(cut(&block, y).is_empty());
    }
    // A face that lies in the plane goes, and what stands behind it is cut there.
    let step = block
        .subtract(&common::block([-1.0, -1.0, 10.0], [22.0, 11.0, 11.0]))
        .unwrap();
    let lines = cut(&step, 10.0);
    let outline = contours(&lines);
    assert!(near(hatched(&lines, 0), 400.0, 1.0), "{outline:#?}");
    assert!(near(length(&outline), 80.0, 1e-6), "{outline:#?}");
}

#[test]
fn every_shape_is_cut_the_same_in_slices() {
    for (name, shape) in common::all() {
        let solids = Solid::read_all(&shape).unwrap();
        for frame in [Direction::Front, Direction::Right].map(Direction::frame) {
            let hatches = vec![
                Some(Hatch {
                    turn: 0.5,
                    spacing: 1.0
                });
                solids.len()
            ];
            let near: Vec<f64> = (view_lines(&solids, Direction::Top.frame()).iter())
                .flat_map(|line| line.curve.points(0.1))
                .map(|[x, y]| frame.project([x, y, 0.0])[2])
                .collect();
            let low = near.iter().copied().fold(f64::INFINITY, f64::min);
            let high = near.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let depth = low + (high - low) * 0.43;
            let section = Section { depth, hatches };
            let whole = section_lines(&solids, frame, section.clone());
            let placed = solids.iter().map(Placed::from);
            let mut work = Work::new(placed, frame, Options::default()).cut_open(section);
            let sliced = loop {
                if let Some(lines) = work.advance(|| true) {
                    break lines;
                }
            };
            assert_eq!(whole, sliced, "{name}");
            assert!(!contours(&whole).is_empty(), "{name} is cut");
        }
    }
}

#[test]
fn an_axis_goes_with_the_hole_before_the_plane_and_stays_in_it() {
    let plate = Solid::read_all(&common::plate()).unwrap();
    let axes = |y: f64| {
        let on = Options {
            axes: true,
            ..Options::default()
        };
        let section = Section {
            depth: -y,
            hatches: vec![Some(HATCH)],
        };
        let work = Work::new(plate.iter().map(Placed::from), Direction::Front.frame(), on);
        let lines = work.cut_open(section).advance(|| false).unwrap();
        lines
            .iter()
            .filter(|line| line.kind == LineKind::Axis)
            .count()
    };
    assert_eq!([5.0, 10.0, 40.0, 75.0].map(axes), [4, 4, 2, 0]);
}
