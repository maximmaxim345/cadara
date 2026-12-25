//! Points held on splines, projected curves and ellipses, and Tangents anywhere along them.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::free_curve::{Chain, Cubic, FixedCurve};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_solve::{
    apply_solution, solve_drag, solve_sketch, takes_freedom, DragSolve,
};
use modeling_module::operation::sketch_spline::{arm_changes, SplinePoint};
use modeling_module::operation::Operation;
use modeling_module::oval::OvalPart;
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

const CURVE: Uuid = Uuid::from_u128(0xc0);
const OTHER: Uuid = Uuid::from_u128(0xc1);
const HELD: Uuid = Uuid::from_u128(0xd0);
const NEAR: f64 = 1e-7;
const WAVE: [(f64, f64); 4] = [(0.0, 0.0), (12.0, 14.0), (28.0, 3.0), (40.0, 16.0)];
const RING: [(f64, f64); 5] = [
    (20.0, 0.0),
    (6.0, 17.0),
    (-15.0, 11.0),
    (-17.0, -9.0),
    (5.0, -18.0),
];

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn add_point(sketch: &mut Sketch, point: Uuid, (x, y): (f64, f64)) {
    let pos = Point2D::new(x, y);
    sketch
        .points
        .push((point, SketchPoint { pos, fixed: false }));
}

/// Adds a spline whose points count up from `first`.
fn add_spline(sketch: &mut Sketch, entity: Uuid, first: u128, points: &[(f64, f64)], closed: bool) {
    let mut through = vec![];
    for (n, at) in (first..).zip(points) {
        add_point(sketch, id(n), *at);
        through.push(SplinePoint::new(id(n)));
    }
    let spline = SketchEntity::Spline { through, closed };
    sketch.entities.push((entity, spline));
}

fn wave() -> Sketch {
    let mut sketch = Sketch::default();
    add_spline(&mut sketch, CURVE, 1, &WAVE, false);
    sketch
}

fn ring() -> Sketch {
    let mut sketch = Sketch::default();
    add_spline(&mut sketch, CURVE, 1, &RING, true);
    sketch
}

fn add_line(sketch: &mut Sketch, entity: Uuid, first: u128, a: (f64, f64), b: (f64, f64)) {
    add_point(sketch, id(first), a);
    add_point(sketch, id(first + 1), b);
    let line = SketchEntity::Line {
        start: id(first),
        end: id(first + 1),
    };
    sketch.entities.push((entity, line));
}

fn add_circle(sketch: &mut Sketch, entity: Uuid, center: u128, at: (f64, f64), radius: f64) {
    add_point(sketch, id(center), at);
    let center = id(center);
    sketch
        .entities
        .push((entity, SketchEntity::Circle { center, radius }));
}

fn add_ellipse(sketch: &mut Sketch, entity: Uuid, first: u128, at: (f64, f64)) {
    add_point(sketch, id(first), at);
    add_point(sketch, id(first + 1), (at.0 + 9.0, at.1 + 3.0));
    let ellipse = SketchEntity::Ellipse {
        center: id(first),
        major: id(first + 1),
        minor: 5.0,
    };
    sketch.entities.push((entity, ellipse));
}

fn hold(sketch: &mut Sketch, n: u128, constraint: SketchConstraint) {
    let change = SketchChange::AddConstraint {
        id: id(n),
        constraint,
    };
    assert_eq!(takes_freedom(sketch, &change), Some(true), "{change:?}");
    sketch.apply_change(change);
}

const fn on(point: Uuid, entity: Uuid) -> SketchConstraint {
    SketchConstraint::PointOnEntity { point, entity }
}

const fn tangent(a: Uuid, b: Uuid) -> SketchConstraint {
    SketchConstraint::Tangent {
        a,
        b,
        internal: false,
    }
}

fn solved(sketch: &Sketch) -> Sketch {
    let solution = solve_sketch(sketch, None);
    assert_eq!(solution.status, SolveStatus::Converged);
    let mut after = sketch.clone();
    apply_solution(&mut after, &solution);
    after
}

fn moved(sketch: &Sketch, solve: DragSolve) -> Sketch {
    let mut after = sketch.clone();
    for (id, pos) in solve.positions {
        after.apply_change(SketchChange::MovePoint { id, pos });
    }
    for (id, radius) in solve.radii {
        after.apply_change(SketchChange::SetCircleRadius { id, radius });
    }
    after
}

fn dragged(sketch: &Sketch, point: Uuid, to: (f64, f64)) -> Sketch {
    let from = at(sketch, point);
    let mut after = sketch.clone();
    for step in 1..=10 {
        let t = f64::from(step) / 10.0;
        let target = Point2D::new(from.x + t * (to.0 - from.x), from.y + t * (to.1 - from.y));
        let solve = solve_drag(sketch, point, target, &[], &[]).expect("the drag solves");
        after = moved(sketch, solve);
    }
    after
}

fn at(sketch: &Sketch, point: Uuid) -> Point2D {
    sketch.point_position(point).expect("stored")
}

/// Points close together along any curve but a line, with the direction there.
fn along(sketch: &Sketch, entity: Uuid) -> Vec<(Point2D, Point2D)> {
    let curve = sketch.entity(entity).expect("stored");
    let steps = (0..=40_000).map(|i| f64::from(i) / 40_000.0);
    if let Some(part) = OvalPart::of(sketch, &curve) {
        let turn = |t: f64| t * std::f64::consts::TAU;
        return steps
            .map(|t| (part.oval.at(turn(t)), part.oval.direction(turn(t))))
            .collect();
    }
    if let SketchEntity::Circle { center, radius } = curve {
        let c = at(sketch, center);
        return steps
            .map(|t| {
                let (sin, cos) = (t * std::f64::consts::TAU).sin_cos();
                let on = Point2D::new(c.x + radius * cos, c.y + radius * sin);
                (on, Point2D::new(-sin, cos))
            })
            .collect();
    }
    let chain = Chain::of(sketch, &curve).expect("it has a curve");
    steps
        .map(|t| (chain.at(t * chain.end()), chain.direction(t * chain.end())))
        .collect()
}

fn assert_on(sketch: &Sketch, point: Uuid, entity: Uuid) {
    let chain = Chain::of(sketch, &sketch.entity(entity).expect("stored")).expect("a curve");
    let (_, off) = chain.nearest(at(sketch, point));
    assert!(off < NEAR, "{off} off the curve");
}

/// Where `entity` runs along the line and touches it, checked without the solver's own search.
fn assert_touches_line(sketch: &Sketch, entity: Uuid, line: Uuid) {
    let Some(SketchEntity::Line { start, end }) = sketch.entity(line) else {
        panic!("no line");
    };
    let (a, b) = (at(sketch, start), at(sketch, end));
    let long = a.distance(b);
    let (x, y) = ((b.x - a.x) / long, (b.y - a.y) / long);
    let turn = |d: Point2D| x * d.y - y * d.x;
    let touch = along(sketch, entity)
        .windows(2)
        .filter(|pair| turn(pair[0].1) * turn(pair[1].1) <= 0.0)
        .map(|pair| (x * (pair[0].0.y - a.y) - y * (pair[0].0.x - a.x)).abs())
        .fold(f64::INFINITY, f64::min);
    assert!(touch < 1e-5, "{touch} off the line where they are parallel");
}

/// The gap between the two curves where they come closest to touching, and by how much they turn away from each other there.
fn meeting(sketch: &Sketch, a: Uuid, b: Uuid) -> (f64, f64) {
    let (a, b) = (along(sketch, a), along(sketch, b));
    let turn = |p: Point2D, q: Point2D| {
        let long = p.distance(Point2D::default()) * q.distance(Point2D::default());
        // Where one stands still it runs along nothing.
        if long < 1e-9 {
            return 1.0;
        }
        (p.x * q.y - p.y * q.x).abs() / long
    };
    let mut windows = [0..a.len(), 0..b.len()];
    let mut found = (f64::INFINITY, f64::INFINITY);
    for step in [40, 8, 1] {
        let [first, second] = windows.map(|w| w.step_by(step));
        let (i, j, gap, turned) = first
            .flat_map(|i| second.clone().map(move |j| (i, j)))
            .map(|(i, j)| (i, j, a[i].0.distance(b[j].0), turn(a[i].1, b[j].1)))
            .min_by(|x, y| (x.2 + x.3).total_cmp(&(y.2 + y.3)))
            .expect("both have places");
        found = (gap, turned);
        let near =
            |at: usize, count: usize| at.saturating_sub(15 * step)..(at + 15 * step).min(count);
        windows = [near(i, a.len()), near(j, b.len())];
    }
    found
}

fn assert_touch(sketch: &Sketch, a: Uuid, b: Uuid) {
    let (gap, turn) = meeting(sketch, a, b);
    assert!(gap < 5e-3 && turn < 5e-3, "{gap} apart, turned by {turn}");
}

#[test]
fn a_point_stays_on_a_spline_while_either_moves() {
    let mut sketch = wave();
    add_point(&mut sketch, HELD, (20.0, 12.0));
    hold(&mut sketch, 0x20, on(HELD, CURVE));
    let sketch = solved(&sketch);
    assert_on(&sketch, HELD, CURVE);

    let slid = dragged(&sketch, HELD, (33.0, 9.0));
    assert_on(&slid, HELD, CURVE);
    assert!(at(&slid, HELD).x > 25.0, "it slides along");
    let bent = dragged(&sketch, id(2), (10.0, 25.0));
    assert_on(&bent, HELD, CURVE);
    assert!(at(&bent, id(2)).distance(Point2D::new(10.0, 25.0)) < 1e-3);
}

#[test]
fn a_point_stays_on_a_spline_whose_arm_moves_along() {
    let mut sketch = wave();
    let mut next = 0x40;
    let (_, changes) = arm_changes(&sketch, CURVE, 1, Point2D::new(20.0, 17.0), || {
        next += 1;
        id(next)
    })
    .expect("it takes an arm");
    for change in changes {
        sketch.apply_change(change);
    }
    add_point(&mut sketch, HELD, (20.0, 12.0));
    hold(&mut sketch, 0x20, on(HELD, CURVE));
    let sketch = solved(&sketch);
    let before = sketch.arm_ends(CURVE, 1).expect("stored").0;
    let moved = dragged(&sketch, id(2), (9.0, 19.0));
    assert_on(&moved, HELD, CURVE);
    let after = moved.arm_ends(CURVE, 1).expect("stored").0;
    let reach = |arm: Point2D, sketch: &Sketch| {
        let point = at(sketch, id(2));
        (arm.x - point.x, arm.y - point.y)
    };
    let (was, is) = (reach(before, &sketch), reach(after, &moved));
    assert!(
        (was.0 - is.0).abs() < 1e-3 && (was.1 - is.1).abs() < 1e-3,
        "{was:?} became {is:?}"
    );
}

#[test]
fn a_point_stays_on_a_projected_curve() {
    let pieces = Chain::of_spline(&ring(), CURVE)
        .expect("a curve")
        .pieces()
        .to_vec();
    let mut sketch = Sketch::default();
    sketch.entities.push((
        CURVE,
        SketchEntity::Curve(Box::new(FixedCurve {
            ends: None,
            pieces,
            projected: true,
        })),
    ));
    add_point(&mut sketch, HELD, (3.0, 5.0));
    hold(&mut sketch, 0x20, on(HELD, CURVE));
    assert_on(&solved(&sketch), HELD, CURVE);
    add_line(&mut sketch, OTHER, 0x30, (-30.0, 22.0), (30.0, 20.0));
    hold(&mut sketch, 0x21, tangent(OTHER, CURVE));
    assert_touches_line(&solved(&sketch), CURVE, OTHER);
}

#[test]
fn a_line_touches_a_spline_anywhere_and_stays_so() {
    let mut sketch = ring();
    add_line(&mut sketch, OTHER, 0x30, (-30.0, 24.0), (25.0, 20.0));
    hold(&mut sketch, 0x20, tangent(OTHER, CURVE));
    let sketch = solved(&sketch);
    assert_touches_line(&sketch, CURVE, OTHER);
    assert_touches_line(&dragged(&sketch, id(2), (9.0, 26.0)), CURVE, OTHER);
    assert_touches_line(&dragged(&sketch, id(0x31), (25.0, 12.0)), CURVE, OTHER);
}

#[test]
fn a_circle_a_spline_and_an_ellipse_touch_a_spline() {
    let mut sketch = ring();
    add_circle(&mut sketch, OTHER, 0x30, (30.0, 15.0), 8.0);
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    let round = solved(&sketch);
    assert_touch(&round, CURVE, OTHER);
    assert_touch(&dragged(&round, id(0x30), (34.0, 8.0)), CURVE, OTHER);

    let mut sketch = ring();
    let moved: Vec<(f64, f64)> = WAVE.iter().map(|(x, y)| (x - 20.0, y + 18.0)).collect();
    add_spline(&mut sketch, OTHER, 0x30, &moved, false);
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    assert_touch(&solved(&sketch), CURVE, OTHER);

    let mut sketch = ring();
    add_ellipse(&mut sketch, OTHER, 0x30, (32.0, 6.0));
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    assert_touch(&solved(&sketch), CURVE, OTHER);
}

/// A spline that never runs steeper than a few degrees.
fn gentle() -> Sketch {
    let mut sketch = Sketch::default();
    let points = [(0.0, 0.0), (20.0, 1.0), (40.0, 0.0)];
    add_spline(&mut sketch, CURVE, 1, &points, false);
    sketch
}

fn fix(sketch: &mut Sketch, points: impl IntoIterator<Item = u128>) {
    for n in points {
        let point = sketch.points.iter_mut().find(|(p, _)| *p == id(n));
        point.expect("stored").1.fixed = true;
    }
}

#[test]
fn an_upright_line_turns_until_it_touches_a_gentle_spline() {
    let mut sketch = gentle();
    fix(&mut sketch, 1..=3);
    add_line(&mut sketch, OTHER, 0x30, (20.0, 10.0), (20.0, 30.0));
    hold(&mut sketch, 0x20, tangent(OTHER, CURVE));
    assert_touches_line(&solved(&sketch), CURVE, OTHER);
}

#[test]
fn a_line_held_upright_beside_a_gentle_spline_has_no_solution() {
    let mut sketch = gentle();
    fix(&mut sketch, 1..=3);
    add_line(&mut sketch, OTHER, 0x30, (20.0, 10.0), (20.0, 30.0));
    hold(
        &mut sketch,
        0x20,
        SketchConstraint::Vertical { line: OTHER },
    );
    let upright = sketch.clone();
    let held = SketchChange::AddConstraint {
        id: id(0x21),
        constraint: tangent(OTHER, CURVE),
    };
    sketch.apply_change(held.clone());
    let solution = solve_sketch(&sketch, None);
    assert_eq!(solution.status, SolveStatus::Inconsistent);
    assert_ne!(takes_freedom(&upright, &held), Some(true));
}

/// Pulls the free end of a line around the end of an open curve, which is where the line has to stop turning.
#[test]
fn a_line_dragged_past_the_end_of_a_spline_stays_tangent() {
    let mut sketch = wave();
    fix(&mut sketch, 1..=4);
    let chain = Chain::of_spline(&sketch, CURVE).expect("a curve");
    let near_end = 0.93 * chain.end();
    let (p, d) = (chain.at(near_end), chain.direction(near_end));
    let long = d.distance(Point2D::default());
    let (x, y) = (d.x / long, d.y / long);
    add_line(
        &mut sketch,
        OTHER,
        0x30,
        (p.x - 10.0 * x, p.y - 10.0 * y),
        (p.x + 20.0 * x, p.y + 20.0 * y),
    );
    hold(&mut sketch, 0x20, tangent(OTHER, CURVE));
    let sketch = solved(&sketch);
    for to in [(40.0, 60.0), (20.0, 60.0), (80.0, 0.0), (-20.0, 20.0)] {
        assert_touches_line(&dragged(&sketch, id(0x31), to), CURVE, OTHER);
    }
}

#[test]
fn an_arc_dragged_past_the_end_of_a_spline_stays_tangent() {
    let mut sketch = gentle();
    fix(&mut sketch, 1..=3);
    add_circle(&mut sketch, OTHER, 0x30, (30.0, 9.0), 8.0);
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    let sketch = solved(&sketch);
    for to in [(46.0, 8.0), (60.0, 3.0), (-15.0, 4.0)] {
        assert_touch(&dragged(&sketch, id(0x30), to), CURVE, OTHER);
    }
}

#[test]
fn two_open_splines_whose_touch_runs_to_an_end_stay_tangent() {
    let arch = [(10.0, 14.0), (22.0, 2.0), (34.0, 14.0)];
    let mut sketch = gentle();
    fix(&mut sketch, 1..=3);
    add_spline(&mut sketch, OTHER, 0x30, &arch, false);
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    let sketch = solved(&sketch);
    assert_touch(&sketch, CURVE, OTHER);
    for (point, to) in [
        (0x31, (52.0, 3.0)),
        (0x31, (-14.0, 6.0)),
        (0x30, (30.0, -10.0)),
        (0x32, (24.0, -12.0)),
    ] {
        assert_touch(&dragged(&sketch, id(point), to), CURVE, OTHER);
    }
}

/// A closed spline with a dent in its upper side, whose sides are far less steep than the ends of the curve.
fn dented() -> Sketch {
    let mut sketch = Sketch::default();
    let points = [
        (-30.0, 0.0),
        (-20.0, 12.0),
        (0.0, 4.0),
        (20.0, 12.0),
        (30.0, 0.0),
        (0.0, -15.0),
    ];
    add_spline(&mut sketch, CURVE, 1, &points, true);
    fix(&mut sketch, 1..=6);
    sketch
}

/// How steep the dent of [`dented`] gets, in degrees.
fn steepest(sketch: &Sketch) -> f64 {
    let chain = Chain::of_spline(sketch, CURVE).expect("a curve");
    // From the second point to the fourth, where the curve comes back up.
    (0..=2_000)
        .map(|i| chain.direction(1.0 + f64::from(i) / 1_000.0))
        .map(|d| d.y.atan2(d.x).to_degrees())
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn a_line_held_steeper_than_a_dent_has_no_solution() {
    const LEVEL: Uuid = Uuid::from_u128(0xc2);
    let mut sketch = dented();
    add_line(&mut sketch, LEVEL, 0x40, (0.0, -40.0), (10.0, -40.0));
    fix(&mut sketch, 0x40..=0x41);
    add_line(&mut sketch, OTHER, 0x30, (-10.0, 3.0), (10.0, 5.0));
    hold(&mut sketch, 0x20, tangent(OTHER, CURVE));
    let sketch = solved(&sketch);
    assert_touches_line(&sketch, CURVE, OTHER);
    let most = steepest(&sketch);
    let typed = |degrees: f64| {
        let mut sketch = sketch.clone();
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(0x21),
            constraint: SketchConstraint::Angle {
                a: LEVEL,
                b: OTHER,
                radians: degrees.to_radians(),
                reversed: false,
            },
        });
        sketch
    };
    for share in [-0.9, -0.4, 0.3, 0.7, 0.95] {
        assert_touches_line(&solved(&typed(share * most)), CURVE, OTHER);
    }
    for more in [2.0, 5.0, 10.0, 17.0, 25.0, 40.0] {
        for degrees in [most + more, -most - more] {
            let solution = solve_sketch(&typed(degrees), None);
            assert_eq!(solution.status, SolveStatus::Inconsistent, "{degrees}");
        }
    }
}

/// Where each of `targets` pulls `point` in one go, as a fast drag does. A pull that ends nowhere keeps the view as it is.
fn pulled(sketch: &Sketch, point: Uuid, targets: &[(f64, f64)]) -> Vec<Sketch> {
    let solves = targets
        .iter()
        .filter_map(|(x, y)| solve_drag(sketch, point, Point2D::new(*x, *y), &[], &[]));
    solves.map(|solve| moved(sketch, solve)).collect()
}

#[test]
fn a_line_pulled_steeper_than_a_dent_stays_tangent() {
    let mut sketch = dented();
    add_line(&mut sketch, OTHER, 0x30, (-10.0, 3.0), (10.0, 5.0));
    hold(&mut sketch, 0x20, tangent(OTHER, CURVE));
    let sketch = solved(&sketch);
    let targets = [
        (10.0, 15.0),
        (4.0, 30.0),
        (-9.0, 30.0),
        (-30.0, 10.0),
        (5.0, -30.0),
    ];
    let after = pulled(&sketch, id(0x31), &targets);
    assert!(after.len() > 2, "{} of the pulls end", after.len());
    for sketch in after {
        assert_touches_line(&sketch, CURVE, OTHER);
    }
}

#[test]
fn round_curves_pulled_out_of_a_dent_stay_tangent() {
    let targets = [
        (-9.0, 14.0),
        (14.0, 20.0),
        (45.0, 8.0),
        (0.0, 40.0),
        (-60.0, -5.0),
        (0.0, -30.0),
    ];
    for whole in [true, false] {
        let mut sketch = dented();
        if whole {
            add_circle(&mut sketch, OTHER, 0x30, (0.0, 8.0), 3.0);
        } else {
            let ring = [(-3.0, 8.0), (0.0, 5.0), (3.0, 8.0), (0.0, 10.0)];
            add_spline(&mut sketch, OTHER, 0x30, &ring, true);
        }
        hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
        let sketch = solved(&sketch);
        assert_touch(&sketch, CURVE, OTHER);
        let after = pulled(&sketch, id(0x30), &targets);
        assert!(after.len() > 2, "{} of the pulls end", after.len());
        for sketch in after {
            assert_touch(&sketch, CURVE, OTHER);
        }
    }
}

/// A projected curve may start with no speed, and so without a direction another could run along.
#[test]
fn a_curve_apart_from_one_that_starts_standing_still_is_not_tangent() {
    let start = Point2D::new(0.0, 0.0);
    let control = [
        start,
        start,
        Point2D::new(12.0, 9.0),
        Point2D::new(24.0, 0.0),
    ];
    let mut sketch = Sketch::default();
    for (n, at) in [(1, (0.0, 0.0)), (2, (24.0, 0.0))] {
        add_point(&mut sketch, id(n), at);
    }
    let pieces = vec![Cubic { control, span: 1.0 }];
    let still = FixedCurve {
        ends: Some([id(1), id(2)]),
        pieces,
        projected: true,
    };
    let still = SketchEntity::Curve(Box::new(still));
    sketch.entities.push((CURVE, still));
    let beside = [(-9.0, -8.0), (-6.0, 0.0), (-9.0, 8.0)];
    add_spline(&mut sketch, OTHER, 0x30, &beside, false);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0x20),
        constraint: tangent(CURVE, OTHER),
    });
    let solution = solve_sketch(&sketch, None);
    if solution.status == SolveStatus::Converged {
        apply_solution(&mut sketch, &solution);
        assert_touch(&sketch, CURVE, OTHER);
    }
}

/// Neither runs along the other anywhere, so the solve has to bend or turn one.
#[test]
fn two_crossing_splines_end_up_tangent() {
    let steep = [(17.0, -15.0), (21.0, 0.0), (24.0, 15.0)];
    let slanted = [(10.0, -15.0), (21.0, 0.0), (32.0, 15.0)];
    let above = [(12.0, 9.0), (18.0, 24.0), (21.0, 40.0)];
    for other in [steep, slanted, above] {
        let mut sketch = gentle();
        add_spline(&mut sketch, OTHER, 0x30, &other, false);
        hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
        assert_touch(&solved(&sketch), CURVE, OTHER);
    }
}

#[test]
fn a_tangent_along_a_spline_takes_one_freedom() {
    for (mut sketch, points) in [(wave(), 1..=4), (ring(), 1..=5)] {
        add_line(&mut sketch, OTHER, 0x30, (0.0, 20.0), (30.0, 22.0));
        let free = |sketch: &Sketch| match solve_sketch(sketch, None).state {
            Some(ConstraintState::UnderConstrained { dof }) => dof,
            state => panic!("{state:?}"),
        };
        let before = free(&sketch);
        hold(&mut sketch, 0x20, tangent(OTHER, CURVE));
        let sketch = solved(&sketch);
        assert_eq!(free(&sketch), before - 1);
        let state = |line_held: bool| {
            let mut sketch = sketch.clone();
            fix(&mut sketch, points.clone().chain([0x30]));
            if line_held {
                let (a, b) = (at(&sketch, id(0x30)), at(&sketch, id(0x31)));
                sketch.apply_change(SketchChange::AddConstraint {
                    id: id(0x21),
                    constraint: SketchConstraint::Distance {
                        a: id(0x30),
                        b: id(0x31),
                        value: a.distance(b),
                        axis: DistanceAxis::Aligned,
                    },
                });
            }
            solve_sketch(&sketch, None).state
        };
        let one_left = ConstraintState::UnderConstrained { dof: 1 };
        assert_eq!(state(false), Some(one_left));
        assert_eq!(state(true), Some(ConstraintState::FullyConstrained));
    }
}

#[test]
fn a_circle_and_an_ellipse_touch_an_ellipse() {
    let mut sketch = Sketch::default();
    add_ellipse(&mut sketch, CURVE, 1, (0.0, 0.0));
    add_circle(&mut sketch, OTHER, 0x30, (4.0, 14.0), 6.0);
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    assert_touch(&solved(&sketch), CURVE, OTHER);

    let mut sketch = Sketch::default();
    add_ellipse(&mut sketch, CURVE, 1, (0.0, 0.0));
    add_ellipse(&mut sketch, OTHER, 0x30, (3.0, 12.0));
    hold(&mut sketch, 0x20, tangent(CURVE, OTHER));
    assert_touch(&solved(&sketch), CURVE, OTHER);
}

#[test]
fn a_cut_hands_what_is_held_to_the_part_it_lies_on() {
    let mut sketch = ring();
    let hold_near = |sketch: &mut Sketch, n: u128, near: (f64, f64)| {
        add_point(sketch, id(n), near);
        hold(sketch, n + 1, on(id(n), CURVE));
    };
    // Opened first, so a second cut leaves two parts.
    for (n, x) in [(0x50, 12.0), (0x60, -2.0)] {
        add_line(&mut sketch, id(n), n + 1, (x, -40.0), (x, 40.0));
    }
    let mut next = 0x1000;
    let mut cut = |sketch: &mut Sketch, near: Point2D| {
        let changes = trim_changes(sketch, CURVE, near, || {
            next += 1;
            id(next)
        })
        .expect("it cuts");
        for change in changes {
            sketch.apply_change(change);
        }
    };
    cut(&mut sketch, Point2D::new(20.0, 0.0));
    sketch.entities.retain(|(id, _)| *id == CURVE);
    sketch.constraints.clear();
    let chain = Chain::of_spline(&sketch, CURVE).expect("open now");
    assert!(!chain.is_closed());
    let places = [0.3, 0.5, 0.7].map(|t| chain.at(t * chain.end()));
    for (n, p) in [0x70, 0x72, 0x74].into_iter().zip(places) {
        hold_near(&mut sketch, n, (p.x, p.y));
    }
    let (from, along) = (places[2], chain.direction(0.7 * chain.end()));
    add_line(
        &mut sketch,
        OTHER,
        0x80,
        (from.x - along.x, from.y - along.y),
        (from.x + along.x, from.y + along.y),
    );
    hold(&mut sketch, 0x90, tangent(OTHER, CURVE));
    for (n, t) in [(0xa0, 0.42), (0xb0, 0.6)] {
        let (p, d) = (chain.at(t * chain.end()), chain.direction(t * chain.end()));
        let long = d.distance(Point2D::default());
        let (x, y) = (-d.y / long, d.x / long);
        add_line(
            &mut sketch,
            id(n),
            n + 1,
            (p.x - 3.0 * x, p.y - 3.0 * y),
            (p.x + 3.0 * x, p.y + 3.0 * y),
        );
    }
    cut(&mut sketch, places[1]);
    let second = sketch
        .entities
        .iter()
        .find(|(id, e)| *id != CURVE && matches!(e, SketchEntity::Spline { .. }))
        .map(|(id, _)| *id)
        .expect("two parts are left");
    let of = |n: u128| {
        let found = sketch.constraints.iter().find(|(c, _)| *c == id(n));
        found.map(|(_, c)| c.clone())
    };
    assert_eq!(of(0x71), Some(on(id(0x70), CURVE)));
    assert_eq!(of(0x73), None);
    assert_eq!(of(0x75), Some(on(id(0x74), second)));
    assert_eq!(of(0x90), Some(tangent(OTHER, second)));
}

#[test]
fn both_parts_of_a_cut_fixed_spline_stay_fixed() {
    let mut sketch = wave();
    let fix = |geometry| SketchConstraint::Fix { geometry };
    hold(&mut sketch, 0x40, fix(CURVE));
    for (n, x) in [(0x50, 16.0), (0x60, 24.0)] {
        add_line(&mut sketch, id(n), n + 1, (x, -40.0), (x, 40.0));
    }
    let chain = Chain::of_spline(&sketch, CURVE).expect("it has a shape");
    let mut next = 0x1000;
    let changes = trim_changes(&sketch, CURVE, chain.at(0.5 * chain.end()), || {
        next += 1;
        id(next)
    });
    for change in changes.expect("the lines cut it") {
        sketch.apply_change(change);
    }
    let parts: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Spline { .. }))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(parts.len(), 2);
    for part in parts {
        assert!(sketch.has_equivalent(&fix(part)), "{part} is free");
    }
}
