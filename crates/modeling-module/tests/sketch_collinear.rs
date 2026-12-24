// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    ORIGIN, X_AXIS,
};
use modeling_module::operation::sketch_commit::{add_constraints, AddError, Adding};
use modeling_module::operation::sketch_solve::{apply_solution, sketch_definition, solve_sketch};
use modeling_module::operation::Operation;
use modeling_module::session_data::ConstraintKind;
use sketch_solver::SolveStatus;
use uuid::Uuid;

const A: Uuid = id(11);
const B: Uuid = id(12);

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// Line `A` between points 1 and 2 and line `B` between points 3 and 4, at the points of `at`.
fn lines(at: [(f64, f64); 4]) -> Sketch {
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    Sketch {
        points: (1..)
            .zip(at)
            .map(|(n, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(n), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: vec![(A, line(1, 2)), (B, line(3, 4))],
        ..Sketch::default()
    }
}

fn add(sketch: &mut Sketch, n: u128, constraint: SketchConstraint) {
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(n),
        constraint,
    });
}

fn collinear(sketch: &Sketch, a: Uuid, b: Uuid) -> Result<Adding, AddError> {
    let constraint = SketchConstraint::Collinear { a, b };
    add_constraints(
        sketch,
        ConstraintKind::Collinear,
        vec![constraint],
        None,
        false,
    )
}

/// `sketch` with its lines made Collinear, solved.
fn joined(mut sketch: Sketch) -> Sketch {
    let Ok(Adding::Constrains { changes, .. }) = collinear(&sketch, A, B) else {
        panic!("the lines take Collinear");
    };
    for change in changes {
        sketch.apply_change(change);
    }
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    apply_solution(&mut sketch, &solved);
    sketch
}

fn at(sketch: &Sketch, n: u128) -> Point2D {
    sketch.point_position(id(n)).expect("a stored point")
}

fn distance(a: Uuid, b: Uuid, value: f64, axis: DistanceAxis) -> SketchConstraint {
    SketchConstraint::Distance { a, b, value, axis }
}

/// `sketch` with `A` held at the origin and level, 10 long.
fn on_the_axis(mut sketch: Sketch) -> Sketch {
    let start = SketchConstraint::Coincident {
        a: id(1),
        b: ORIGIN,
    };
    add(&mut sketch, 21, start);
    add(&mut sketch, 22, SketchConstraint::Horizontal { line: A });
    let length = distance(id(1), id(2), 10.0, DistanceAxis::Aligned);
    add(&mut sketch, 23, length);
    sketch
}

fn assert_fully_defined(sketch: &Sketch) {
    let definition = sketch_definition(sketch);
    assert_eq!(definition.conflicts, Vec::<Uuid>::new());
    assert_eq!(definition.defined, [A, B]);
}

#[test]
fn collinear_lines_apart_line_up() {
    let sketch = joined(lines([(0.0, 0.0), (10.0, 0.0), (20.0, 3.0), (30.0, 7.0)]));
    let (a, b) = (at(&sketch, 1), at(&sketch, 2));
    for n in [3, 4] {
        let p = at(&sketch, n);
        let off = (b.x - a.x).mul_add(p.y - a.y, -((b.y - a.y) * (p.x - a.x)));
        assert!(off.abs() / a.distance(b) < 1e-7, "{p:?}");
    }
}

#[test]
fn collinear_on_two_horizontal_lines_defines_them_without_over_defining() {
    let mut sketch = on_the_axis(lines([(0.0, 0.0), (10.0, 0.0), (20.0, 3.0), (30.0, 3.0)]));
    add(&mut sketch, 24, SketchConstraint::Horizontal { line: B });
    let gap = distance(id(2), id(3), 10.0, DistanceAxis::Horizontal);
    add(&mut sketch, 25, gap);
    let length = distance(id(3), id(4), 10.0, DistanceAxis::Aligned);
    add(&mut sketch, 26, length);
    let sketch = joined(sketch);
    assert!(at(&sketch, 3).distance(Point2D::new(20.0, 0.0)) < 1e-7);
    assert_fully_defined(&sketch);
}

#[test]
fn collinear_lines_that_already_touch_define_without_over_defining() {
    let touches = [
        SketchConstraint::Coincident { a: id(2), b: id(3) },
        SketchConstraint::PointOnEntity {
            point: id(3),
            entity: A,
        },
    ];
    for touch in touches {
        let mut sketch = on_the_axis(lines([(0.0, 0.0), (10.0, 0.0), (10.0, 0.0), (19.0, 4.0)]));
        let on_line = matches!(touch, SketchConstraint::PointOnEntity { .. });
        add(&mut sketch, 24, touch);
        if on_line {
            let gap = distance(id(1), id(3), 10.0, DistanceAxis::Horizontal);
            add(&mut sketch, 25, gap);
        }
        let length = distance(id(3), id(4), 10.0, DistanceAxis::Aligned);
        add(&mut sketch, 26, length);
        let sketch = joined(sketch);
        assert!(at(&sketch, 4).distance(Point2D::new(20.0, 0.0)) < 1e-6);
        assert_fully_defined(&sketch);
    }
}

#[test]
fn collinear_lines_that_meet_later_do_not_over_define() {
    let level = |line| SketchConstraint::Horizontal { line };
    let end = SketchConstraint::Coincident { a: id(2), b: id(3) };
    let start = SketchConstraint::Coincident { a: id(1), b: id(3) };
    let middle = SketchConstraint::Midpoint {
        point: id(3),
        line: A,
    };
    let parallel = SketchConstraint::Parallel { a: A, b: B };
    for (direction, meet) in [
        (level(B), end.clone()),
        (level(B), start),
        (level(B), middle),
        (parallel, end),
    ] {
        let mut sketch = on_the_axis(lines([(0.0, 0.0), (10.0, 0.0), (12.0, 3.0), (30.0, 3.0)]));
        add(&mut sketch, 24, direction);
        let mut sketch = joined(sketch);
        add(&mut sketch, 25, meet);
        let length = distance(id(3), id(4), 10.0, DistanceAxis::Aligned);
        add(&mut sketch, 26, length);
        let solved = solve_sketch(&sketch, None);
        assert_eq!(solved.status, SolveStatus::Converged);
        apply_solution(&mut sketch, &solved);
        assert!(at(&sketch, 4).y.abs() < 1e-7);
        assert_fully_defined(&sketch);
    }
}

#[test]
fn a_line_takes_collinear_with_an_axis() {
    let sketch = lines([(5.0, 1.0), (15.0, 2.0), (20.0, 3.0), (30.0, 4.0)]);
    let Ok(Adding::Constrains { changes, .. }) = collinear(&sketch, X_AXIS, B) else {
        panic!("the axis is a line");
    };
    let mut sketch = sketch;
    for change in changes {
        sketch.apply_change(change);
    }
    let solved = solve_sketch(&sketch, None);
    apply_solution(&mut sketch, &solved);
    assert!(at(&sketch, 3).y.abs() < 1e-8 && at(&sketch, 4).y.abs() < 1e-7);
}

#[test]
fn a_line_with_both_ends_on_the_other_is_already_collinear() {
    let mut sketch = lines([(0.0, 0.0), (10.0, 0.0), (20.0, 0.0), (30.0, 0.0)]);
    for (n, point) in [(21, id(3)), (22, id(4))] {
        add(
            &mut sketch,
            n,
            SketchConstraint::PointOnEntity { point, entity: A },
        );
    }
    assert_eq!(collinear(&sketch, A, B), Err(AddError::Already));
}

#[test]
fn collinear_either_way_round_is_the_same_constraint() {
    let sketch = joined(lines([(0.0, 0.0), (10.0, 0.0), (20.0, 3.0), (30.0, 4.0)]));
    assert!(sketch.has_equivalent(&SketchConstraint::Collinear { a: B, b: A }));
    assert_eq!(collinear(&sketch, B, A), Err(AddError::Already));
}

#[test]
fn collinear_on_perpendicular_lines_names_what_it_conflicts_with() {
    let mut sketch = lines([(0.0, 0.0), (10.0, 0.0), (20.0, 3.0), (20.0, 14.0)]);
    add(
        &mut sketch,
        21,
        SketchConstraint::Perpendicular { a: A, b: B },
    );
    assert_eq!(
        collinear(&sketch, A, B),
        Err(AddError::Conflicts(vec![id(21)]))
    );
}

#[test]
fn a_distance_off_a_collinear_line_names_the_collinear_not_where_they_touch() {
    let mut sketch = lines([(0.0, 0.0), (10.0, 0.0), (10.0, 0.0), (20.0, 0.0)]);
    add(
        &mut sketch,
        21,
        SketchConstraint::Coincident { a: id(2), b: id(3) },
    );
    add(&mut sketch, 22, SketchConstraint::Collinear { a: A, b: B });
    let off = SketchConstraint::PointLineDistance {
        point: id(4),
        line: A,
        value: 5.0,
    };
    let added = add_constraints(&sketch, ConstraintKind::Dimension, vec![off], None, true);
    assert_eq!(added, Err(AddError::Conflicts(vec![id(22)])));
}
