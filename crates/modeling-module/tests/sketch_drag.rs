use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_solve::{solve_curve_drag, solve_drag, DragSolver};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn point(n: u128, x: f64, y: f64, fixed: bool) -> (Uuid, SketchPoint) {
    (
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed,
        },
    )
}

fn line(n: u128, start: u128, end: u128) -> (Uuid, SketchEntity) {
    (
        id(n),
        SketchEntity::Line {
            start: id(start),
            end: id(end),
        },
    )
}

/// A free line from point 1 at (0, 0) to point 2 at (1, 0.5) and a free point 3 at (2, 0).
fn line_and_point() -> Sketch {
    Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, 1.0, 0.5, false),
            point(3, 2.0, 0.0, false),
        ],
        entities: vec![line(11, 1, 2)],
        ..Sketch::default()
    }
}

fn position(positions: &[(Uuid, Point2D)], point: u128) -> Point2D {
    positions
        .iter()
        .find(|(i, _)| *i == id(point))
        .map(|(_, p)| *p)
        .expect("the point is solved")
}

#[test]
fn an_out_of_reach_drag_slides_along_its_freedom() {
    let sketch = Sketch {
        points: vec![point(1, 0.0, 0.0, false), point(2, 1.0, 0.0, false)],
        entities: vec![(
            id(11),
            SketchEntity::Circle {
                center: id(1),
                radius: 1.0,
            },
        )],
        constraints: vec![
            (
                id(21),
                SketchConstraint::Coincident {
                    a: id(1),
                    b: ORIGIN,
                },
            ),
            (
                id(22),
                SketchConstraint::Radius {
                    entity: id(11),
                    value: 1.0,
                },
            ),
            (
                id(23),
                SketchConstraint::PointOnEntity {
                    point: id(2),
                    entity: id(11),
                },
            ),
        ],
        ..Sketch::default()
    };
    let solved =
        solve_drag(&sketch, id(2), Point2D::new(0.0, 3.0), &[], &[]).expect("the drag slides");
    let end = position(&solved.positions, 2);
    assert!(end.distance(Point2D::new(0.0, 1.0)) < 1e-6, "{end:?}");
    assert!((solved.gap - 2.0).abs() < 1e-6, "{}", solved.gap);
}

#[test]
fn a_held_snap_never_pulls_its_target_along() {
    let held = [(id(31), SketchConstraint::Coincident { a: id(2), b: id(3) })];
    let target = Point2D::new(2.1, 0.05);
    let solved = solve_drag(&line_and_point(), id(2), target, &held, &[]).expect("the snap holds");
    let end = position(&solved.positions, 2);
    assert!(end.distance(Point2D::new(2.0, 0.0)) < 1e-9, "{end:?}");
    assert!((solved.gap - target.distance(Point2D::new(2.0, 0.0))).abs() < 1e-9);
}

#[test]
fn a_frozen_end_stays_while_a_held_direction_turns_the_line() {
    let held = [(id(31), SketchConstraint::Horizontal { line: id(11) })];
    let solved = solve_drag(
        &line_and_point(),
        id(2),
        Point2D::new(1.0, 0.04),
        &held,
        &[id(1)],
    )
    .expect("the line turns");
    assert!(position(&solved.positions, 1).distance(Point2D::default()) < 1e-9);
    let end = position(&solved.positions, 2);
    assert!(end.distance(Point2D::new(1.0, 0.0)) < 1e-6, "{end:?}");
}

#[test]
fn contradicting_constraints_still_fail() {
    let mut sketch = line_and_point();
    sketch.points[0].1.fixed = true;
    sketch.points[2].1.fixed = true;
    sketch.constraints.push((
        id(21),
        SketchConstraint::Distance {
            a: id(1),
            b: id(2),
            value: 1.0,
            axis: DistanceAxis::Aligned,
        },
    ));
    let held = [(id(31), SketchConstraint::Coincident { a: id(2), b: id(3) })];
    assert_eq!(
        solve_drag(&sketch, id(2), Point2D::new(2.0, 0.0), &held, &[]),
        None
    );
}

#[test]
fn a_point_its_constraints_hold_still_is_pinned() {
    use modeling_module::operation::sketch_solve::drag_pinned;
    let held = [(id(31), SketchConstraint::Horizontal { line: id(11) })];
    assert!(!drag_pinned(&line_and_point(), id(2), &held, &[id(1)]));
    let pinned = [
        held[0].clone(),
        (id(32), SketchConstraint::Coincident { a: id(2), b: id(3) }),
    ];
    assert!(drag_pinned(&line_and_point(), id(2), &pinned, &[id(1)]));
}

/// A drag's tentative constraints and frozen geometry.
type Case = (Vec<(Uuid, SketchConstraint)>, Vec<Uuid>);

/// A line onto whose end a second line snapped, tangent to an arc, with a circle on the side.
fn attached_lines_and_arc() -> Sketch {
    let mut sketch = line_and_point();
    sketch.points.extend([
        point(4, 1.0, 0.5, false),
        point(5, 1.5, 2.0, false),
        point(6, 0.5, 1.5, false),
        point(7, 1.7, 1.4, false),
        point(8, -3.0, 1.0, false),
    ]);
    sketch.entities.extend([
        line(12, 4, 5),
        (
            id(13),
            SketchEntity::Arc {
                center: id(6),
                start: id(2),
                end: id(7),
            },
        ),
        (
            id(14),
            SketchEntity::Circle {
                center: id(8),
                radius: 0.7,
            },
        ),
    ]);
    sketch.constraints.extend([
        (id(21), SketchConstraint::Coincident { a: id(4), b: id(2) }),
        (
            id(22),
            SketchConstraint::Tangent {
                a: id(11),
                b: id(13),
                internal: false,
            },
        ),
        (
            id(23),
            SketchConstraint::Radius {
                entity: id(13),
                value: 1.2,
            },
        ),
    ]);
    sketch.automatic.push((id(21), id(4)));
    sketch
}

#[test]
fn moves_sharing_a_solver_land_where_fresh_solves_do() {
    let sketch = attached_lines_and_arc();
    let mut longer = sketch.clone();
    longer.points[0].1.pos = Point2D::new(-1.0, 0.0);
    let cases: Vec<Case> = vec![
        (vec![], vec![]),
        (vec![], vec![id(7)]),
        (vec![], vec![id(1), id(7)]),
        (vec![], vec![id(1)]),
        (
            vec![(id(31), SketchConstraint::Horizontal { line: id(11) })],
            vec![id(1)],
        ),
        (
            vec![(id(32), SketchConstraint::Coincident { a: id(2), b: id(3) })],
            vec![id(3)],
        ),
    ];
    let solver = DragSolver::default();
    let mut solved = 0;
    for (held, frozen) in &cases {
        for sketch in [&sketch, &longer] {
            for step in 0..6_i32 {
                let along = f64::from(step) / 4.0;
                let target = Point2D::new(1.0 + along, 0.5 - 1.6 * along);
                let fresh = solve_drag(sketch, id(2), target, held, frozen);
                let shared = solver.solve_drag(sketch, id(2), target, held, frozen);
                assert_eq!(fresh, shared, "step {step}, {held:?}, {frozen:?}");
                solved += usize::from(shared.is_some());
                let (pulls, guides) = ([(id(8), target)], [(id(3), target)]);
                assert_eq!(
                    solve_curve_drag(sketch, &pulls, &guides, frozen),
                    solver.solve_curve_drag(sketch, &pulls, &guides, frozen),
                    "step {step}, {frozen:?}"
                );
            }
        }
    }
    assert!(solved > 60, "only {solved} drags solved");
}
