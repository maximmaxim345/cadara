//! Offset copies of splines and ellipses: where they run, how they join and what is held on them.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::free_curve::{flattened, Chain};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    Y_AXIS,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sketch_solve::{apply_solution, solve_drag, solve_sketch};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::Operation;
use modeling_module::profile::build_profile;
use sketch_solver::SolveStatus;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

const CURVE: Uuid = Uuid::from_u128(0x5b);
const LINE: Uuid = Uuid::from_u128(0x5c);
const OFFSET: Uuid = Uuid::from_u128(0x5d);
/// How far a copy may lie off the distance, in millimeters.
const NEAR: f64 = 2e-5;

const BLOB: [(f64, f64); 6] = [
    (0.0, 0.0),
    (21.0, -4.0),
    (40.0, 6.0),
    (34.0, 27.0),
    (17.0, 22.0),
    (3.0, 25.0),
];
const WAVE: [(f64, f64); 5] = [
    (0.0, 0.0),
    (10.0, 8.0),
    (22.0, 5.0),
    (30.0, 12.0),
    (41.0, 0.0),
];

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn add_point(sketch: &mut Sketch, point: Uuid, (x, y): (f64, f64)) {
    let point_at = SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    sketch.apply_change(SketchChange::AddPoint {
        id: point,
        point: point_at,
    });
}

fn add(sketch: &mut Sketch, id: Uuid, entity: SketchEntity) {
    sketch.apply_change(SketchChange::AddEntity { id, entity });
}

/// A spline through `points`, numbered from 1.
fn spline(points: &[(f64, f64)], closed: bool) -> Sketch {
    let mut sketch = Sketch::default();
    let mut through = Vec::new();
    for (n, at) in (1..).zip(points) {
        add_point(&mut sketch, id(n), *at);
        through.push(SplinePoint::new(id(n)));
    }
    add(&mut sketch, CURVE, SketchEntity::Spline { through, closed });
    sketch
}

/// The wave and the line between its ends, which runs from its first point to its last.
fn closed_wave() -> Sketch {
    let mut sketch = spline(&WAVE, false);
    add(
        &mut sketch,
        LINE,
        SketchEntity::Line {
            start: id(1),
            end: id(5),
        },
    );
    sketch
}

/// An ellipse 40 by 20 around (5, 3), a little turned.
fn ellipse() -> Sketch {
    let mut sketch = Sketch::default();
    let (sin, cos) = 0.3f64.sin_cos();
    add_point(&mut sketch, id(1), (5.0, 3.0));
    add_point(
        &mut sketch,
        id(2),
        (20.0f64.mul_add(cos, 5.0), 20.0f64.mul_add(sin, 3.0)),
    );
    let entity = SketchEntity::Ellipse {
        center: id(1),
        major: id(2),
        minor: 10.0,
    };
    add(&mut sketch, CURVE, entity);
    sketch
}

fn offset(sketch: &mut Sketch, sources: &[Uuid], distance: f64) {
    let mut pattern = SketchPattern {
        sources: sources.to_vec(),
        kind: PatternKind::Offset {
            distance,
            right: Vec::new(),
        },
        mixed_ids: false,
    };
    pattern.resolve_offset_sides(sketch, None);
    let id = OFFSET;
    sketch.apply_change(SketchChange::SetPattern { id, pattern });
}

fn copy(source: Uuid) -> Uuid {
    copy_id(OFFSET, source, 1)
}

fn chain(sketch: &Sketch, id: Uuid) -> Chain {
    let entity = sketch.entity(id).expect("the curve is there");
    Chain::of(sketch, &entity).expect("it has a shape")
}

fn places(chain: &Chain) -> Vec<Point2D> {
    (0..=500)
        .map(|i| chain.at(chain.end() * f64::from(i) / 500.0))
        .collect()
}

/// The signed area and the length of a closed curve.
fn measured(chain: &Chain) -> (f64, f64) {
    let points = flattened(chain.pieces(), 1e-7);
    let pairs = || points.iter().zip(points.iter().cycle().skip(1));
    let twice: f64 = pairs().map(|(a, b)| a.x * b.y - a.y * b.x).sum();
    (twice / 2.0, pairs().map(|(a, b)| a.distance(*b)).sum())
}

#[test]
fn a_closed_spline_grows_and_shrinks_by_the_distance() {
    let mut backward = BLOB;
    backward.reverse();
    for points in [BLOB, backward] {
        let source = spline(&points, true);
        let own = chain(&source, CURVE);
        let (area, length) = measured(&own);
        for distance in [3.0, -1.5] {
            let mut sketch = source.clone();
            offset(&mut sketch, &[CURVE], distance);
            assert_eq!(sketch.offset_too_large(OFFSET), None);
            let copied = chain(&sketch, copy(CURVE));
            assert!(copied.is_closed());
            for p in places(&copied) {
                let off = own.nearest(p).1 - f64::abs(distance);
                assert!(off.abs() < NEAR, "{off} off at {p:?}");
            }
            // A curve moved aside sweeps its length, and once a circle for the turn it makes.
            let expected = PI.mul_add(distance * distance, length.mul_add(distance, area.abs()));
            let moved = measured(&copied).0.abs();
            assert!((moved - expected).abs() < 1e-2, "{moved} is not {expected}");
        }
    }
}

#[test]
fn an_ellipse_grows_and_shrinks_by_the_distance() {
    for distance in [4.0, -4.0] {
        let mut sketch = ellipse();
        offset(&mut sketch, &[CURVE], distance);
        assert_eq!(sketch.offset_too_large(OFFSET), None);
        let copied = chain(&sketch, copy(CURVE));
        assert!(copied.is_closed());
        let (sin, cos) = 0.3f64.sin_cos();
        let source: Vec<Point2D> = (0..20_000)
            .map(|i| (TAU * f64::from(i) / 20_000.0).sin_cos())
            .map(|(t, s)| (20.0 * s, 10.0 * t))
            .map(|(x, y)| Point2D::new(x * cos - y * sin + 5.0, x * sin + y * cos + 3.0))
            .collect();
        for p in places(&copied) {
            let nearest = source.iter().map(|q| p.distance(*q));
            let off = nearest.fold(f64::INFINITY, f64::min) - 4.0;
            assert!(off.abs() < 1e-4, "{off} off at {p:?}");
        }
    }
}

#[test]
fn a_distance_past_the_tightest_bend_is_too_large() {
    // The ends of its long axis bend by a radius of 10² / 20.
    for (distance, too_large) in [(-4.9, None), (-5.1, Some(CURVE)), (80.0, None)] {
        let mut sketch = ellipse();
        offset(&mut sketch, &[CURVE], distance);
        assert_eq!(sketch.offset_too_large(OFFSET), too_large, "{distance}");
        assert!(sketch.entity(copy(CURVE)).is_some(), "the copy stays");
    }
}

#[test]
fn an_open_spline_moves_straight_aside_at_its_ends() {
    let mut sketch = spline(&WAVE, false);
    offset(&mut sketch, &[CURVE], 2.0);
    let (own, copied) = (chain(&sketch, CURVE), chain(&sketch, copy(CURVE)));
    for (param, end) in [(0.0, id(1)), (own.end(), id(5))] {
        let (at, way) = (own.at(param), own.direction(param));
        let speed = way.x.hypot(way.y);
        let moved = sketch.point_position(copy(end)).expect("the copy has ends");
        let expected = Point2D::new(at.x - 2.0 * way.y / speed, at.y + 2.0 * way.x / speed);
        assert!(moved.distance(expected) < 1e-9, "{moved:?}");
    }
    for p in places(&copied) {
        assert!((own.nearest(p).1 - 2.0).abs() < NEAR);
    }
}

/// The copies of the wave and its line close a loop at sharp corners, the curve cut short inside and run on straight outside.
#[test]
fn corners_of_a_spline_and_a_line_stay_sharp() {
    for distance in [2.0, -1.0] {
        let mut sketch = closed_wave();
        offset(&mut sketch, &[CURVE, LINE], distance);
        assert_eq!(sketch.offset_too_large(OFFSET), None);
        let (own, copied) = (chain(&sketch, CURVE), chain(&sketch, copy(CURVE)));
        for (param, end) in [(0.0, id(1)), (copied.end(), id(5))] {
            let corner = sketch.point_position(copy(end)).expect("the copy has ends");
            assert!(copied.at(param).distance(corner) < 1e-9);
            assert!((corner.y + distance).abs() < 1e-9, "on the line's copy");
        }
        let (from, to) = (own.direction(0.0), own.direction(own.end()));
        for p in places(&copied) {
            let aside = |at: Point2D, way: Point2D| {
                ((p.x - at.x) * way.y - (p.y - at.y) * way.x).abs() / way.x.hypot(way.y)
            };
            let off = [
                own.nearest(p).1,
                aside(own.at(0.0), from),
                aside(own.at(own.end()), to),
            ];
            let on = off.iter().any(|d| (d - distance.abs()).abs() < NEAR);
            assert!(on, "{off:?} at {p:?}");
        }
        let profile = build_profile(Uuid::nil(), &sketch);
        assert_eq!(profile.regions.len(), 2, "the inside and the wall");
    }
}

#[test]
fn a_spline_ending_where_it_starts_keeps_its_corner() {
    let mut sketch = spline(&[(0.0, 0.0), (14.0, 9.0), (0.0, 22.0), (-14.0, 9.0)], false);
    add_point(&mut sketch, id(5), (0.0, 0.0));
    let mut through: Vec<_> = (1..=5).map(|n| SplinePoint::new(id(n))).collect();
    through.dedup();
    sketch.apply_change(SketchChange::SetEntity {
        id: CURVE,
        entity: SketchEntity::Spline {
            through,
            closed: false,
        },
    });
    offset(&mut sketch, &[CURVE], 2.0);
    let ends = [id(1), id(5)].map(|end| sketch.point_position(copy(end)).expect("an end"));
    assert!(ends[0].distance(ends[1]) < 1e-9, "{ends:?}");
    assert!(ends[0].y < -2.0, "outside, past the corner: {ends:?}");
}

#[test]
fn the_copy_follows_a_dragged_point() {
    let mut sketch = closed_wave();
    offset(&mut sketch, &[CURVE, LINE], 2.0);
    let dragged = solve_drag(&sketch, id(3), Point2D::new(24.0, 9.0), &[], &[]);
    for (id, pos) in dragged.expect("the drag settles").positions {
        sketch.apply_change(SketchChange::MovePoint { id, pos });
    }
    let (own, copied) = (chain(&sketch, CURVE), chain(&sketch, copy(CURVE)));
    assert!(own.nearest(Point2D::new(24.0, 9.0)).1 < 1e-3);
    let middle = copied.at(copied.end() / 2.0);
    assert!((own.nearest(middle).1 - 2.0).abs() < NEAR);
}

#[test]
fn what_holds_a_copy_moves_its_source() {
    let mut sketch = closed_wave();
    offset(&mut sketch, &[CURVE, LINE], 2.0);
    // Between the two corners of the copy.
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0x70),
        constraint: SketchConstraint::Distance {
            a: copy(id(1)),
            b: copy(id(5)),
            axis: DistanceAxis::Aligned,
            value: 60.0,
        },
    });
    add_point(&mut sketch, id(0x71), (20.0, 14.0));
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0x72),
        constraint: SketchConstraint::PointOnEntity {
            point: id(0x71),
            entity: copy(CURVE),
        },
    });
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    apply_solution(&mut sketch, &solved);
    let at = |id: Uuid| sketch.point_position(id).expect("the point is there");
    assert!((at(copy(id(1))).distance(at(copy(id(5)))) - 60.0).abs() < 1e-6);
    let held = at(id(0x71));
    assert!(chain(&sketch, copy(CURVE)).nearest(held).1 < 1e-5);
    assert!((chain(&sketch, CURVE).nearest(held).1 - 2.0).abs() < 1e-5);
}

#[test]
fn what_holds_a_copy_of_a_line_on_a_copy_moves_the_source() {
    let mut sketch = spline(&WAVE, false);
    offset(&mut sketch, &[CURVE], 3.0);
    add_point(&mut sketch, id(6), (60.0, 10.0));
    let (start, end) = (copy(id(5)), id(6));
    add(&mut sketch, LINE, SketchEntity::Line { start, end });
    let row = PatternRow {
        direction: Y_AXIS,
        spacing: -30.0,
        count: 2,
    };
    let kind = PatternKind::Linear {
        first: row,
        second: None,
    };
    let pattern = SketchPattern::new(vec![LINE], kind);
    let below = id(0x5e);
    let end = pattern.copy_id(below, start, 1);
    sketch.apply_change(SketchChange::SetPattern { id: below, pattern });
    sketch.apply_change(SketchChange::SettleCopies);
    let at = |sketch: &Sketch, id: Uuid| sketch.point_position(id).expect("the point is there");
    let from = at(&sketch, end);
    let (x, y) = (from.x + 4.0, from.y - 3.0);
    sketch.points.push((
        id(0x71),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: true,
        },
    ));
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0x72),
        constraint: SketchConstraint::Coincident {
            a: end,
            b: id(0x71),
        },
    });
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    apply_solution(&mut sketch, &solved);
    assert!(at(&sketch, end).distance(Point2D::new(x, y)) < 1e-6);
    let (own, copied) = (chain(&sketch, CURVE), chain(&sketch, copy(CURVE)));
    for p in places(&copied) {
        assert!((own.nearest(p).1 - 3.0).abs() < 1e-3);
    }
}

#[test]
fn a_cut_source_keeps_its_copy_on_the_same_side() {
    let mut sketch = spline(&BLOB, true);
    offset(&mut sketch, &[CURVE], 3.0);
    let before = chain(&sketch, copy(CURVE));
    add_point(&mut sketch, id(0x20), (12.0, -50.0));
    add_point(&mut sketch, id(0x21), (12.0, 50.0));
    let line = SketchEntity::Line {
        start: id(0x20),
        end: id(0x21),
    };
    add(&mut sketch, LINE, line);
    let mut next = 0x100;
    let changes = trim_changes(&sketch, CURVE, Point2D::new(0.0, 0.0), || {
        next += 1;
        id(next)
    });
    for change in changes.expect("the line cuts the spline") {
        sketch.apply_change(change);
    }
    let after = chain(&sketch, copy(CURVE));
    assert!(!after.is_closed());
    for p in places(&after) {
        assert!(before.nearest(p).1 < 2.0 * NEAR);
    }
}

#[test]
fn a_cut_copy_keeps_the_names_of_its_parts_while_the_distance_changes() {
    let keys = |distance: f64| {
        let mut sketch = spline(&BLOB, true);
        add_point(&mut sketch, id(0x20), (18.0, 12.0));
        let circle = SketchEntity::Circle {
            center: id(0x20),
            radius: 17.0,
        };
        add(&mut sketch, LINE, circle);
        offset(&mut sketch, &[CURVE], distance);
        let profile = build_profile(Uuid::nil(), &sketch);
        let own = profile.fragments.iter().map(|f| f.key);
        let mut own: Vec<String> = own.map(|key| format!("{key:?}")).collect();
        own.sort();
        own
    };
    let (thin, thick) = (keys(1.0), keys(1.4));
    assert!(thin.len() > 6, "the circle cuts the copy: {thin:?}");
    assert_eq!(thin, thick);
}
