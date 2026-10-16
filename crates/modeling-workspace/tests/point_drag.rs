use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint, ORIGIN, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_solve::DragSolve;
use modeling_module::operation::Operation;
use modeling_workspace::viewport::point_drag::PointDrag;
use modeling_workspace::viewport::sketch_mode::Cursor;
use uuid::Uuid;

/// Pixels per sketch unit, so 10 px is a tenth of a unit.
const PX_PER_WORLD: f64 = 100.0;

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

/// A free slanted line from point 1 at (0, 0) to point 2 at (1, 0.6) and a free point 3 at (2, 0.6).
fn line_and_point() -> Sketch {
    Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, 1.0, 0.6, false),
            point(3, 2.0, 0.6, false),
        ],
        entities: vec![line(11, 1, 2)],
        ..Sketch::default()
    }
}

/// Moves `drag` through `path` on `sketch`, returning the last solve.
fn drag(drag: &mut PointDrag, sketch: &Sketch, path: &[(f64, f64)]) -> DragSolve {
    let mut last = None;
    for (x, y) in path {
        let cursor = Cursor {
            pos: Point2D::new(*x, *y),
            px_per_world: PX_PER_WORLD,
        };
        last = drag.update(sketch, cursor).or(last);
    }
    last.expect("the drag solves")
}

fn at(solved: &DragSolve, point: u128) -> Point2D {
    solved
        .positions
        .iter()
        .find(|(i, _)| *i == id(point))
        .map(|(_, p)| *p)
        .expect("the point is solved")
}

fn held(drag: &PointDrag) -> Vec<SketchConstraint> {
    drag.held.iter().map(|(_, c)| c.clone()).collect()
}

fn released(drag: &PointDrag, sketch: &Sketch, solved: &DragSolve) -> Sketch {
    let mut sketch = sketch.clone();
    for change in drag.release_changes(&sketch.clone(), &solved.positions) {
        sketch.apply_change(change);
    }
    sketch
}

#[test]
fn a_drag_onto_a_point_holds_it_and_adds_an_automatic_coincident() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.5, 0.62), (1.95, 0.61)]);
    let coincident = SketchConstraint::Coincident { a: id(2), b: id(3) };
    assert_eq!(held(&point_drag), std::slice::from_ref(&coincident));
    assert!(at(&solved, 2).distance(Point2D::new(2.0, 0.6)) < 1e-9);
    let after = released(&point_drag, &sketch, &solved);
    assert!(
        matches!(after.constraints.as_slice(), [(i, c)] if *c == coincident && after.is_automatic(*i)),
        "{:?}",
        after.constraints
    );
}

#[test]
fn pulling_a_snap_past_the_break_gap_lets_it_go() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.95, 0.6), (2.12, 0.6)]);
    assert_eq!(held(&point_drag).len(), 1);
    assert!(
        (point_drag.gap_px - 12.0).abs() < 1e-6,
        "{}",
        point_drag.gap_px
    );
    assert!(at(&solved, 2).distance(Point2D::new(2.0, 0.6)) < 1e-9);
    let solved = drag(&mut point_drag, &sketch, &[(2.18, 0.6)]);
    assert!(point_drag.held.is_empty());
    assert!(at(&solved, 2).distance(Point2D::new(2.18, 0.6)) < 1e-9);
    assert!(released(&point_drag, &sketch, &solved)
        .constraints
        .is_empty());
}

#[test]
fn a_broken_snap_holds_again_only_after_the_cursor_left_its_zone() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    drag(
        &mut point_drag,
        &sketch,
        &[(1.95, 0.6), (2.12, 0.6), (2.18, 0.6)],
    );
    drag(&mut point_drag, &sketch, &[(2.08, 0.6)]);
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
    drag(&mut point_drag, &sketch, &[(2.12, 0.6), (2.05, 0.6)]);
    assert_eq!(held(&point_drag).len(), 1);
}

#[test]
fn a_near_horizontal_drag_holds_horizontal_and_keeps_the_other_end() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.5, 0.3), (1.5, 0.07)]);
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Horizontal { line: id(11) }]
    );
    assert!(at(&solved, 1).distance(Point2D::default()) < 1e-9);
    assert!(at(&solved, 2).distance(Point2D::new(1.5, 0.0)) < 1e-9);
}

/// A Horizontal 21 line from point 1 at (0, 0.5) to point 2 at (1, 0.5), automatic when
/// `automatic`, with point 1 fixed when `anchored`.
fn horizontal(automatic: bool, anchored: bool) -> Sketch {
    let mut sketch = Sketch {
        points: vec![point(1, 0.0, 0.5, anchored), point(2, 1.0, 0.5, false)],
        entities: vec![line(11, 1, 2)],
        constraints: vec![(id(21), SketchConstraint::Horizontal { line: id(11) })],
        ..Sketch::default()
    };
    if automatic {
        sketch.apply_change(SketchChange::SetAutomatic {
            id: id(21),
            automatic: true,
        });
    }
    sketch
}

#[test]
fn a_stored_automatic_direction_breaks_though_its_line_could_follow() {
    let sketch = horizontal(true, false);
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.0, 0.6), (1.0, 0.8)]);
    assert_eq!(point_drag.broken, [id(21)]);
    assert!(at(&solved, 2).distance(Point2D::new(1.0, 0.8)) < 1e-9);
    assert!(at(&solved, 1).distance(Point2D::new(0.0, 0.5)) < 1e-9);
    let after = released(&point_drag, &sketch, &solved);
    assert!(after.constraints.is_empty(), "{:?}", after.constraints);
}

#[test]
fn a_user_constraint_never_breaks() {
    let sketch = horizontal(false, true);
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.0, 0.8), (1.0, 1.1)]);
    assert!(point_drag.broken.is_empty());
    assert!(at(&solved, 2).distance(Point2D::new(1.0, 0.5)) < 1e-9);
    assert!((point_drag.gap_px - 60.0).abs() < 1e-6);
}

#[test]
fn a_snap_off_a_user_direction_is_not_held_when_the_line_is_held() {
    let mut sketch = horizontal(false, true);
    sketch.points.push(point(3, 1.0, 0.9, false));
    let mut point_drag = PointDrag::new(id(2));
    drag(&mut point_drag, &sketch, &[(1.0, 0.7), (1.0, 0.85)]);
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
}

#[test]
fn a_rectangle_corner_snaps_onto_a_point_and_resizes_it() {
    use modeling_module::session_data::SketchTool;
    use modeling_workspace::viewport::sketch_mode::{tool_click, ToolState};
    let mut sketch = Sketch {
        points: vec![point(3, 2.0, 1.5, false)],
        ..Sketch::default()
    };
    let mut state = ToolState::default();
    let at = |x, y| Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    };
    let _ = tool_click(SketchTool::Rectangle, &mut state, at(0.5, 0.5), &sketch);
    let corner = tool_click(SketchTool::Rectangle, &mut state, at(1.5, 1.2), &sketch);
    for change in corner.changes {
        sketch.apply_change(change);
    }
    let dragged = sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(Point2D::new(1.5, 1.2)) < 1e-9)
        .map(|(id, _)| *id)
        .expect("the rectangle has its second corner");
    let mut point_drag = PointDrag::new(dragged);
    let solved = drag(&mut point_drag, &sketch, &[(1.8, 1.4), (1.97, 1.52)]);
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Coincident {
            a: dragged,
            b: id(3)
        }]
    );
    assert!(solved
        .positions
        .iter()
        .any(|(i, p)| *i == dragged && p.distance(Point2D::new(2.0, 1.5)) < 1e-9));
}

#[test]
fn a_point_snap_displaces_a_held_direction() {
    let mut sketch = line_and_point();
    sketch.points[2].1.pos = Point2D::new(1.6, 0.09);
    let mut point_drag = PointDrag::new(id(2));
    drag(&mut point_drag, &sketch, &[(1.5, 0.3), (1.5, 0.07)]);
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Horizontal { line: id(11) }]
    );
    let solved = drag(&mut point_drag, &sketch, &[(1.6, 0.09)]);
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Coincident { a: id(2), b: id(3) }]
    );
    assert!(at(&solved, 2).distance(Point2D::new(1.6, 0.09)) < 1e-9);
}

#[test]
fn an_automatic_origin_coincidence_lets_go_of_a_pulled_end() {
    let mut sketch = line_and_point();
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(21),
        constraint: SketchConstraint::Coincident {
            a: id(1),
            b: ORIGIN,
        },
    });
    sketch.apply_change(SketchChange::SetAutomatic {
        id: id(21),
        automatic: true,
    });
    let mut point_drag = PointDrag::new(id(1));
    let solved = drag(&mut point_drag, &sketch, &[(0.07, 0.07), (0.14, 0.14)]);
    assert_eq!(point_drag.broken, [id(21)]);
    assert!(at(&solved, 1).distance(Point2D::new(0.14, 0.14)) < 1e-9);
}

#[test]
fn a_dragged_copy_snaps_and_moves_its_source() {
    let mut sketch = line_and_point();
    sketch.points[0].1.pos = Point2D::new(0.5, 0.0);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(30),
        pattern: SketchPattern {
            sources: vec![id(11)],
            kind: PatternKind::Mirror { axis: Y_AXIS },
        },
    });
    let copy = copy_id(id(30), id(2), 1);
    let mut point_drag = PointDrag::new(copy);
    let solved = drag(&mut point_drag, &sketch, &[(1.0, 0.6), (1.97, 0.6)]);
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Coincident { a: copy, b: id(3) }]
    );
    assert!(at(&solved, 2).distance(Point2D::new(-2.0, 0.6)) < 1e-6);
}

#[test]
fn an_arc_leaving_a_line_at_the_dragged_point_holds_tangent() {
    let sketch = Sketch {
        points: vec![
            point(1, 4.0, 4.9, false),
            point(2, 5.0, 5.0, false),
            point(3, 5.0, 6.0, false),
            point(4, 6.0, 6.0, false),
        ],
        entities: vec![
            line(11, 1, 2),
            (
                id(12),
                SketchEntity::Arc {
                    center: id(3),
                    start: id(2),
                    end: id(4),
                },
            ),
        ],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(2));
    drag(&mut point_drag, &sketch, &[(5.01, 5.0)]);
    assert!(
        held(&point_drag).contains(&SketchConstraint::Tangent {
            a: id(11),
            b: id(12),
            internal: false,
        }),
        "{:?}",
        point_drag.held
    );
}

#[test]
fn a_snap_the_point_cannot_get_close_to_is_not_held() {
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(3, 0.6, -0.8, false),
            point(4, 2.0, -2.0, false),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            line(12, 3, 4),
        ],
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
                    point: id(3),
                    entity: id(11),
                },
            ),
        ],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(3));
    let solved = drag(&mut point_drag, &sketch, &[(2.0, -0.5), (2.0, 0.02)]);
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
    assert!((at(&solved, 3).distance(Point2D::default()) - 1.0).abs() < 1e-6);
}

#[test]
fn a_broken_constraint_stored_the_other_way_round_stays_broken_in_its_zone() {
    let mut sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, -2.1213, 2.1213, false),
            point(3, 2.1213, 2.1213, true),
        ],
        entities: vec![line(11, 1, 2), line(12, 1, 3)],
        constraints: vec![(
            id(22),
            SketchConstraint::Coincident {
                a: id(1),
                b: ORIGIN,
            },
        )],
        ..Sketch::default()
    };
    for change in [
        SketchChange::AddConstraint {
            id: id(21),
            constraint: SketchConstraint::Perpendicular {
                a: id(12),
                b: id(11),
            },
        },
        SketchChange::SetAutomatic {
            id: id(21),
            automatic: true,
        },
    ] {
        sketch.apply_change(change);
    }
    let mut point_drag = PointDrag::new(id(2));
    drag(
        &mut point_drag,
        &sketch,
        &[(-2.0506, 2.192), (-2.0082, 2.2344)],
    );
    assert_eq!(point_drag.broken, [id(21)]);
    drag(&mut point_drag, &sketch, &[(-2.0364, 2.2062)]);
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
}

#[test]
fn a_rectangle_drawn_from_the_origin_lets_go_of_it_when_a_corner_is_pulled_sideways() {
    use modeling_module::session_data::SketchTool;
    use modeling_workspace::viewport::sketch_mode::{tool_click, ToolState};
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let at = |x, y| Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    };
    let _ = tool_click(SketchTool::Rectangle, &mut state, at(0.01, 0.01), &sketch);
    let corner = tool_click(SketchTool::Rectangle, &mut state, at(1.0, 1.2), &sketch);
    for change in corner.changes {
        sketch.apply_change(change);
    }
    let on_axis = sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(Point2D::new(0.0, 1.2)) < 1e-9)
        .map(|(id, _)| *id)
        .expect("the rectangle has a corner on the Y axis");
    let path: Vec<(f64, f64)> = (1..=10)
        .map(|i| (-0.03 * f64::from(i), 1.2 + 0.03 * f64::from(i)))
        .collect();
    let mut point_drag = PointDrag::new(on_axis);
    let solved = drag(&mut point_drag, &sketch, &path);
    assert_eq!(point_drag.broken.len(), 1, "{:?}", point_drag.held);
    assert!(solved
        .positions
        .iter()
        .any(|(i, p)| *i == on_axis && p.distance(Point2D::new(-0.3, 1.5)) < 1e-6));
}
