use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_solve::DragSolve;
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::curve_drag::CurveDrag;
use modeling_workspace::viewport::sketch_mode::{tool_click, Cursor, ToolState};
use uuid::Uuid;

/// Pixels per sketch unit, so 10 px is a tenth of a unit.
const PX_PER_WORLD: f64 = 100.0;

fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    }
}

/// `sketch` with each shape drawn by its clicks.
fn draw(shapes: &[(SketchTool, &[(f64, f64)])]) -> Sketch {
    let mut sketch = Sketch::default();
    for (tool, clicks) in shapes {
        let mut state = ToolState::default();
        for (x, y) in *clicks {
            for change in tool_click(*tool, &mut state, at(*x, *y), &sketch).changes {
                sketch.apply_change(change);
            }
        }
    }
    sketch
}

fn point_at(sketch: &Sketch, x: f64, y: f64) -> Uuid {
    sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(Point2D::new(x, y)) < 1e-9)
        .map(|(id, _)| *id)
        .expect("the sketch has a point there")
}

/// The line from the point at `a` to the point at `b`, in either direction.
fn line_between(sketch: &Sketch, a: (f64, f64), b: (f64, f64)) -> Uuid {
    let ends = [point_at(sketch, a.0, a.1), point_at(sketch, b.0, b.1)];
    sketch
        .entities
        .iter()
        .find(|(_, e)| {
            matches!(e, SketchEntity::Line { start, end } if ends.contains(start) && ends.contains(end))
        })
        .map(|(id, _)| *id)
        .expect("a line joins the points")
}

fn entity_of(sketch: &Sketch, matches: impl Fn(&SketchEntity) -> bool) -> Uuid {
    sketch
        .entities
        .iter()
        .find(|(_, e)| matches(e))
        .map(|(id, _)| *id)
        .expect("the sketch has the entity")
}

/// Grabs `curve` at `grab` and moves the cursor through `path`, returning the drag and its last solve.
fn drag(
    sketch: &Sketch,
    curve: Uuid,
    grab: (f64, f64),
    path: &[(f64, f64)],
) -> (CurveDrag, DragSolve) {
    let mut drag =
        CurveDrag::new(sketch, curve, Point2D::new(grab.0, grab.1)).expect("the curve drags");
    let mut last = None;
    for (x, y) in path {
        last = drag.update(sketch, at(*x, *y)).or(last);
    }
    (drag, last.expect("the drag solves"))
}

fn released(drag: &CurveDrag, sketch: &Sketch, solved: &DragSolve) -> Sketch {
    let mut sketch = sketch.clone();
    for change in drag.release_changes(&sketch.clone(), &solved.positions, &solved.radii) {
        sketch.apply_change(change);
    }
    sketch
}

fn moved(sketch: &Sketch, point: Uuid) -> Point2D {
    sketch.point_position(point).expect("the point is stored")
}

fn near(a: Point2D, x: f64, y: f64) -> bool {
    a.distance(Point2D::new(x, y)) < 1e-6
}

/// A rectangle from (0.5, 0.5) to (2.0, 1.5), away from the origin and the axes.
fn rectangle() -> Sketch {
    draw(&[(SketchTool::Rectangle, &[(0.5, 0.5), (2.0, 1.5)])])
}

#[test]
fn dragging_a_rectangle_side_moves_that_side_and_resizes_the_rectangle() {
    let sketch = rectangle();
    let right = line_between(&sketch, (2.0, 0.5), (2.0, 1.5));
    let corners =
        [(0.5, 0.5), (2.0, 0.5), (2.0, 1.5), (0.5, 1.5)].map(|(x, y)| point_at(&sketch, x, y));
    let (curve_drag, solved) = drag(&sketch, right, (2.0, 1.0), &[(2.2, 1.0), (2.5, 1.0)]);
    assert!(curve_drag.broken.is_empty(), "{:?}", curve_drag.broken);
    let after = released(&curve_drag, &sketch, &solved);
    assert!(near(moved(&after, corners[0]), 0.5, 0.5));
    assert!(near(moved(&after, corners[1]), 2.5, 0.5));
    assert!(near(moved(&after, corners[2]), 2.5, 1.5));
    assert!(near(moved(&after, corners[3]), 0.5, 1.5));
}

#[test]
fn dragging_a_free_line_moves_it_whole_and_keeps_its_drawn_direction() {
    let sketch = draw(&[(SketchTool::Line, &[(0.5, 0.5), (1.5, 0.5)])]);
    let line = line_between(&sketch, (0.5, 0.5), (1.5, 0.5));
    let (start, end) = (point_at(&sketch, 0.5, 0.5), point_at(&sketch, 1.5, 0.5));
    let (curve_drag, solved) = drag(&sketch, line, (1.0, 0.5), &[(1.1, 0.8), (1.3, 1.2)]);
    let after = released(&curve_drag, &sketch, &solved);
    assert!(near(moved(&after, start), 0.8, 1.2));
    assert!(near(moved(&after, end), 1.8, 1.2));
    assert_eq!(after.constraints, sketch.constraints);
}

#[test]
fn dragging_a_circle_rim_changes_its_radius_around_a_still_center() {
    let sketch = draw(&[(SketchTool::Circle, &[(1.0, 1.0), (1.5, 1.0)])]);
    let circle = entity_of(&sketch, |e| matches!(e, SketchEntity::Circle { .. }));
    let center = point_at(&sketch, 1.0, 1.0);
    let (curve_drag, solved) = drag(&sketch, circle, (1.0, 1.5), &[(1.0, 1.7), (1.0, 1.9)]);
    let after = released(&curve_drag, &sketch, &solved);
    assert!(near(moved(&after, center), 1.0, 1.0));
    assert!(
        matches!(after.entity(circle), Some(SketchEntity::Circle { radius, .. }) if (radius - 0.9).abs() < 1e-6)
    );
}

#[test]
fn dragging_an_arc_rim_changes_its_radius_and_keeps_its_ends_angles() {
    let point = |n: u128, x, y| {
        (
            Uuid::from_u128(n),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let arc = Uuid::from_u128(10);
    let sketch = Sketch {
        points: vec![point(1, 1.0, 1.0), point(2, 2.0, 1.0), point(3, 1.0, 2.0)],
        entities: vec![(
            arc,
            SketchEntity::Arc {
                center: Uuid::from_u128(1),
                start: Uuid::from_u128(2),
                end: Uuid::from_u128(3),
            },
        )],
        ..Sketch::default()
    };
    let rim = 1.0 + std::f64::consts::FRAC_1_SQRT_2;
    let (curve_drag, solved) = drag(
        &sketch,
        arc,
        (rim, rim),
        &[(rim + 0.2, rim + 0.2), (rim + 0.35, rim + 0.35)],
    );
    let after = released(&curve_drag, &sketch, &solved);
    assert!(near(moved(&after, Uuid::from_u128(1)), 1.0, 1.0));
    let radius = 1.0 + 0.35 * std::f64::consts::SQRT_2;
    assert!(
        near(moved(&after, Uuid::from_u128(2)), 1.0 + radius, 1.0),
        "{:?}",
        moved(&after, Uuid::from_u128(2))
    );
    assert!(near(moved(&after, Uuid::from_u128(3)), 1.0, 1.0 + radius));
}

#[test]
fn a_dimensioned_circle_moves_when_its_rim_is_dragged() {
    let mut sketch = draw(&[(SketchTool::Circle, &[(1.0, 1.0), (1.5, 1.0)])]);
    let circle = entity_of(&sketch, |e| matches!(e, SketchEntity::Circle { .. }));
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(99),
        constraint: SketchConstraint::Radius {
            entity: circle,
            value: 0.5,
        },
    });
    let center = point_at(&sketch, 1.0, 1.0);
    let (curve_drag, solved) = drag(&sketch, circle, (1.5, 1.0), &[(1.7, 1.0), (1.9, 1.0)]);
    let after = released(&curve_drag, &sketch, &solved);
    assert!(
        moved(&after, center).x > 1.35,
        "{:?}",
        moved(&after, center)
    );
}

#[test]
fn a_dimensioned_arc_moves_by_the_cursors_travel_when_its_rim_is_dragged() {
    let point = |n: u128, x, y| {
        (
            Uuid::from_u128(n),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let arc = Uuid::from_u128(10);
    let sketch = Sketch {
        points: vec![point(1, 1.0, 1.0), point(2, 2.0, 1.0), point(3, 1.0, 2.0)],
        entities: vec![(
            arc,
            SketchEntity::Arc {
                center: Uuid::from_u128(1),
                start: Uuid::from_u128(2),
                end: Uuid::from_u128(3),
            },
        )],
        constraints: vec![(
            Uuid::from_u128(99),
            SketchConstraint::Radius {
                entity: arc,
                value: 1.0,
            },
        )],
        ..Sketch::default()
    };
    let rim = 1.0 + std::f64::consts::FRAC_1_SQRT_2;
    let (curve_drag, solved) = drag(
        &sketch,
        arc,
        (rim, rim),
        &[(rim + 0.1, rim - 0.05), (rim + 0.3, rim - 0.1)],
    );
    let after = released(&curve_drag, &sketch, &solved);
    for (n, x, y) in [(1, 1.3, 0.9), (2, 2.3, 0.9), (3, 1.3, 1.9)] {
        let at = moved(&after, Uuid::from_u128(n));
        assert!(near(at, x, y), "point {n} at {at:?}");
    }
}

#[test]
fn a_side_through_the_origin_corner_holds_then_lets_go_of_the_origin() {
    let sketch = draw(&[(SketchTool::Rectangle, &[(0.01, 0.01), (1.0, 1.2)])]);
    let left = line_between(&sketch, (0.0, 0.0), (0.0, 1.2));
    let origin_corner = point_at(&sketch, 0.0, 0.0);
    let (held, solved) = drag(&sketch, left, (0.0, 0.6), &[(-0.05, 0.6), (-0.1, 0.6)]);
    assert!(held.broken.is_empty(), "{:?}", held.broken);
    assert!(held.holding.is_some());
    assert!(solved
        .positions
        .iter()
        .all(|(i, p)| *i != origin_corner || near(*p, 0.0, 0.0)));
    let (broke, solved) = drag(
        &sketch,
        left,
        (0.0, 0.6),
        &[(-0.05, 0.6), (-0.1, 0.6), (-0.2, 0.6)],
    );
    assert_eq!(broke.broken.len(), 1, "{:?}", broke.broken);
    let after = released(&broke, &sketch, &solved);
    assert!(near(moved(&after, origin_corner), -0.2, 0.0));
}

/// A free line from (0.5, 0.5) to (1.5, 0.5) and a circle whose center snapped onto its midpoint.
fn line_with_circle_on_it() -> (Sketch, Uuid, Uuid) {
    let sketch = draw(&[
        (SketchTool::Line, &[(0.5, 0.5), (1.5, 0.5)]),
        (SketchTool::Circle, &[(1.0, 0.5), (1.0, 0.8)]),
    ]);
    let line = line_between(&sketch, (0.5, 0.5), (1.5, 0.5));
    let center = point_at(&sketch, 1.0, 0.5);
    assert!(
        sketch.constraints.iter().any(|(id, c)| *c
            == SketchConstraint::Midpoint {
                point: center,
                line
            }
            && sketch.snapped(*id) == Some(center)),
        "{:?}",
        sketch.constraints
    );
    (sketch, line, center)
}

#[test]
fn a_neighbour_with_an_automatic_horizontal_breaks_it_instead_of_following() {
    let sketch = draw(&[(SketchTool::Line, &[(0.5, 0.5), (1.5, 0.5), (2.0, 1.5)])]);
    let (a, b) = (point_at(&sketch, 0.5, 0.5), point_at(&sketch, 1.5, 0.5));
    let ab = line_between(&sketch, (0.5, 0.5), (1.5, 0.5));
    assert!(
        sketch
            .constraints
            .iter()
            .any(|(id, c)| *c == SketchConstraint::Horizontal { line: ab }
                && sketch.is_automatic(*id))
    );
    let bc = line_between(&sketch, (1.5, 0.5), (2.0, 1.5));
    let path: Vec<(f64, f64)> = (1..=10)
        .map(|i| (1.75, 0.05f64.mul_add(f64::from(i), 1.0)))
        .collect();
    let (curve_drag, solved) = drag(&sketch, bc, (1.75, 1.0), &path);
    assert_eq!(curve_drag.broken.len(), 1, "{:?}", curve_drag.broken);
    let after = released(&curve_drag, &sketch, &solved);
    assert!(near(moved(&after, a), 0.5, 0.5), "{:?}", moved(&after, a));
    assert!(near(moved(&after, b), 1.5, 1.0), "{:?}", moved(&after, b));
}

#[test]
fn a_line_drag_carries_a_circle_that_snapped_onto_it() {
    let (sketch, line, center) = line_with_circle_on_it();
    let (curve_drag, solved) = drag(&sketch, line, (0.7, 0.5), &[(0.7, 0.3), (0.7, 0.2)]);
    assert!(curve_drag.broken.is_empty(), "{:?}", curve_drag.broken);
    let after = released(&curve_drag, &sketch, &solved);
    assert!(
        near(moved(&after, center), 1.0, 0.2),
        "{:?}",
        moved(&after, center)
    );
}

#[test]
fn a_free_line_drag_leaves_behind_and_lets_go_of_what_snapped_onto_it() {
    let (sketch, line, center) = line_with_circle_on_it();
    let mut curve_drag =
        CurveDrag::new(&sketch, line, Point2D::new(0.7, 0.5)).expect("the line drags");
    curve_drag.free = true;
    let solved = curve_drag
        .update(&sketch, at(0.7, 0.2))
        .expect("the drag solves");
    let after = released(&curve_drag, &sketch, &solved);
    assert!(near(moved(&after, center), 1.0, 0.5));
    assert!(after
        .constraints
        .iter()
        .all(|(_, c)| !c.refs().contains(&center)));
}

#[test]
fn projected_and_copied_curves_never_drag() {
    let fixed = |n: u128, x| {
        (
            Uuid::from_u128(n),
            SketchPoint {
                pos: Point2D::new(x, 0.5),
                fixed: true,
            },
        )
    };
    let projected = Sketch {
        points: vec![fixed(1, 0.0), fixed(2, 1.0)],
        entities: vec![(
            Uuid::from_u128(10),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        ..Sketch::default()
    };
    assert!(CurveDrag::new(&projected, Uuid::from_u128(10), Point2D::new(0.5, 0.5)).is_none());

    let mut patterned = draw(&[(SketchTool::Line, &[(0.5, 0.5), (1.5, 0.5)])]);
    let source = line_between(&patterned, (0.5, 0.5), (1.5, 0.5));
    let pattern = Uuid::from_u128(50);
    patterned.apply_change(SketchChange::SetPattern {
        id: pattern,
        pattern: SketchPattern {
            sources: vec![source],
            kind: PatternKind::Mirror {
                axis: modeling_module::operation::sketch::X_AXIS,
            },
        },
    });
    assert!(CurveDrag::new(
        &patterned,
        copy_id(pattern, source, 1),
        Point2D::new(1.0, -0.5)
    )
    .is_none());
    assert!(CurveDrag::new(&patterned, source, Point2D::new(1.0, 0.5)).is_some());
}
