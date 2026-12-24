mod common;

use common::hand::{dragged, draw, draw_on, holds, point_at, position, Hand};
use iced::time::{Duration, Instant};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    ORIGIN, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_solve::{solve_sketch, DragSolve};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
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

thread_local! {
    /// Milliseconds since the first move of the test, a move taking one frame.
    static CLOCK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The test's time, `rest` milliseconds after its last move.
fn now(rest: u64) -> Instant {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *START.get_or_init(Instant::now) + Duration::from_millis(CLOCK.get() + rest)
}

/// Moves `drag` through `path` on `sketch` at a frame per move, returning the last solve.
fn drag(drag: &mut PointDrag, sketch: &Sketch, path: &[(f64, f64)]) -> DragSolve {
    let mut last = None;
    for (x, y) in path {
        let cursor = Cursor {
            pos: Point2D::new(*x, *y),
            px_per_world: PX_PER_WORLD,
        };
        CLOCK.set(CLOCK.get() + 16);
        last = drag.update(sketch, cursor, now(0)).or(last);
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

/// `sketch` after releasing `drag` with the cursor resting where it last moved.
fn released(drag: &PointDrag, sketch: &Sketch, solved: &DragSolve) -> Sketch {
    released_after(drag, sketch, solved, 300)
}

fn released_after(drag: &PointDrag, sketch: &Sketch, solved: &DragSolve, rest: u64) -> Sketch {
    let mut sketch = sketch.clone();
    for change in drag.release_changes(&sketch.clone(), &solved.positions, &solved.radii, now(rest))
    {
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
fn a_snap_let_go_past_its_hold_catches_again_on_a_jump_back_into_its_zone() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    drag(
        &mut point_drag,
        &sketch,
        &[(1.95, 0.6), (2.12, 0.6), (2.18, 0.6)],
    );
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
    drag(&mut point_drag, &sketch, &[(2.08, 0.6)]);
    assert_eq!(held(&point_drag).len(), 1);
}

#[test]
fn a_broken_constraint_stored_the_other_way_round_stays_broken_in_its_zone() {
    let corner = Point2D::new(-1.5, 3.0 * 0.75f64.sqrt());
    let off = |dx: f64, dy: f64| (corner.x + dx, corner.y + dy);
    let mut sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, corner.x, corner.y, false),
            point(3, 3.0 * 0.75f64.sqrt(), 1.5, true),
            point(4, corner.x - 3.0, corner.y, true),
        ],
        entities: vec![line(11, 1, 2), line(12, 1, 3), line(13, 2, 4)],
        constraints: vec![(
            id(23),
            SketchConstraint::Coincident {
                a: id(1),
                b: ORIGIN,
            },
        )],
        ..Sketch::default()
    };
    for (n, constraint, snapped) in [
        (
            21,
            SketchConstraint::Perpendicular {
                a: id(12),
                b: id(11),
            },
            11,
        ),
        (22, SketchConstraint::Horizontal { line: id(13) }, 13),
    ] {
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(n),
            constraint,
        });
        sketch.apply_change(SketchChange::SetAutomatic {
            id: id(n),
            snapped: Some(id(snapped)),
        });
    }
    let mut point_drag = PointDrag::new(id(2));
    drag(
        &mut point_drag,
        &sketch,
        &steps(&[off(0.0, 0.0), off(0.1336, -0.0744)]),
    );
    assert_eq!(point_drag.broken, [id(21)]);
    drag(&mut point_drag, &sketch, &[off(0.02, -0.01)]);
    assert_eq!(held(&point_drag), [], "{:?}", point_drag.held);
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
            snapped: Some(id(11)),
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
fn a_point_two_lengths_pin_never_flips_to_the_other_side_of_their_base() {
    let length = |n, a, b| {
        let constraint = SketchConstraint::Distance {
            a: id(a),
            b: id(b),
            value: 404.0_f64.sqrt(),
            axis: DistanceAxis::Aligned,
        };
        (id(n), constraint)
    };
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, true),
            point(2, 40.0, 0.0, true),
            point(3, 20.0, 2.0, false),
        ],
        entities: vec![line(11, 1, 3), line(12, 2, 3)],
        constraints: vec![length(21, 1, 3), length(22, 2, 3)],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(3));
    for below in [0.5, 5.0, 30.0, 3.0, 0.5] {
        let solved = drag(&mut point_drag, &sketch, &[(20.0, 2.0 - below)]);
        let end = at(&solved, 3);
        assert!(end.distance(Point2D::new(20.0, 2.0)) < 1e-6, "{end:?}");
        assert!((point_drag.gap_px / PX_PER_WORLD - below).abs() < 1e-6);
    }
}

#[test]
fn an_arc_of_fixed_chord_pulled_by_an_end_follows_with_its_other_end() {
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 1.0, false),
            point(2, 1.0, 0.0, false),
            point(3, -1.0, 0.0, false),
        ],
        entities: vec![(
            id(11),
            SketchEntity::Arc {
                center: id(1),
                start: id(3),
                end: id(2),
            },
        )],
        constraints: vec![(
            id(21),
            SketchConstraint::Distance {
                a: id(3),
                b: id(2),
                value: 2.0,
                axis: DistanceAxis::Aligned,
            },
        )],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(2));
    for x in [1.4, 1.9, 2.6] {
        let solved = drag(&mut point_drag, &sketch, &[(x, 0.35)]);
        let (end, start) = (at(&solved, 2), at(&solved, 3));
        assert!(end.distance(Point2D::new(x, 0.35)) < 1e-6, "{end:?}");
        assert!((end.distance(start) - 2.0).abs() < 1e-6, "{start:?}");
    }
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
        snapped: Some(id(1)),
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

/// A line 500 px long clear of the axes.
fn long_line() -> Sketch {
    let mut sketch = line_and_point();
    sketch.points[0].1.pos = Point2D::new(0.0, 1.0);
    sketch.points[1].1.pos = Point2D::new(5.0, 1.6);
    sketch
}

#[test]
fn a_long_line_catches_horizontal_once_the_cursor_is_near() {
    let sketch = long_line();
    let mut point_drag = PointDrag::new(id(2));
    drag(
        &mut point_drag,
        &sketch,
        &[(5.0, 1.4), (5.0, 1.22), (5.0, 1.08)],
    );
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Horizontal { line: id(11) }]
    );
}

#[test]
fn a_long_line_lets_go_of_horizontal_within_its_angle_and_catches_it_again() {
    let sketch = long_line();
    let mut point_drag = PointDrag::new(id(2));
    let horizontal = [SketchConstraint::Horizontal { line: id(11) }];
    drag(&mut point_drag, &sketch, &[(5.0, 1.4), (5.0, 1.05)]);
    assert_eq!(held(&point_drag), horizontal);
    drag(&mut point_drag, &sketch, &[(5.0, 1.15)]);
    assert!(held(&point_drag).is_empty());
    drag(&mut point_drag, &sketch, &[(5.0, 1.16), (5.0, 1.05)]);
    assert_eq!(held(&point_drag), horizontal);
}

#[test]
fn the_origin_wins_over_the_axis_the_point_rides() {
    let mut sketch = line_and_point();
    sketch.points[0].1.pos = Point2D::new(-1.0, -1.3);
    let mut point_drag = PointDrag::new(id(2));
    drag(
        &mut point_drag,
        &sketch,
        &[(0.5, 0.2), (0.5, 0.02), (0.25, 0.02), (0.08, 0.02)],
    );
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Coincident {
            a: id(2),
            b: ORIGIN
        }]
    );
}

#[test]
fn a_release_outside_the_catch_zone_stores_no_snap() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.95, 0.6), (2.12, 0.6)]);
    assert_eq!(held(&point_drag).len(), 1);
    let after = released(&point_drag, &sketch, &solved);
    assert!(after.constraints.is_empty(), "{:?}", after.constraints);
    assert!(after
        .point_position(id(2))
        .is_some_and(|p| p.distance(Point2D::new(2.12, 0.6)) < 1e-6));
}

#[test]
fn two_snaps_never_pull_the_point_past_their_zones() {
    let mm = |x: f64, y: f64| (x * 0.1024, y * 0.1024);
    let corner = |n, (x, y)| point(n, x, y, false);
    let sketch = Sketch {
        points: vec![
            corner(1, mm(-6.0, -8.0)),
            corner(2, mm(4.0, 8.0)),
            corner(3, mm(16.0, -4.0)),
            corner(4, mm(26.0, 10.0)),
        ],
        entities: vec![line(11, 1, 2), line(12, 2, 3), line(13, 3, 4)],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(3));
    let path = [mm(15.9, -2.0), mm(15.9, -0.3), mm(15.89, 0.08)];
    drag(&mut point_drag, &sketch, &path);
    assert!(
        point_drag.gap_px <= 6.0,
        "{} {:?}",
        point_drag.gap_px,
        point_drag.held
    );
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::PointOnEntity {
            point: id(3),
            entity: modeling_module::operation::sketch::X_AXIS,
        }]
    );
}

/// Steps of 4 px along `path`.
fn steps(path: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let step = 4.0 / PX_PER_WORLD;
    let mut points = vec![path[0]];
    for pair in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let n = ((x1 - x0).hypot(y1 - y0) / step).ceil().max(1.0);
        for i in 1..=n as usize {
            let t = i as f64 / n;
            points.push((t.mul_add(x1 - x0, x0), t.mul_add(y1 - y0, y0)));
        }
    }
    points
}

/// A 2.5 long line 12 ending at point 2 on the unit circle 11 around the origin, at 60 degrees, with an automatic Point on curve and Tangent.
fn tangent_on_circle() -> Sketch {
    let t = Point2D::new(0.5, 0.75f64.sqrt());
    let mut sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, t.x, t.y, false),
            point(
                3,
                2.5f64.mul_add(0.75f64.sqrt(), t.x),
                2.5f64.mul_add(-0.5, t.y),
                false,
            ),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            line(12, 3, 2),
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
        ],
        ..Sketch::default()
    };
    for (n, constraint, snapped) in [
        (
            23,
            SketchConstraint::PointOnEntity {
                point: id(2),
                entity: id(11),
            },
            id(2),
        ),
        (
            24,
            SketchConstraint::Tangent {
                a: id(11),
                b: id(12),
                internal: false,
            },
            id(12),
        ),
    ] {
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(n),
            constraint,
        });
        sketch.apply_change(SketchChange::SetAutomatic {
            id: id(n),
            snapped: Some(snapped),
        });
    }
    sketch
}

/// Whether `sketch` keeps a Tangent only with point 2 on the unit circle.
fn tangent_on_its_curve(sketch: &Sketch) -> bool {
    let end = sketch.point_position(id(2)).expect("the end is stored");
    !sketch
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Tangent { .. }))
        || (end.distance(Point2D::default()) - 1.0).abs() < 1e-6
}

#[test]
fn a_tangent_end_dragged_along_its_circle_lets_go_within_the_hold() {
    let sketch = tangent_on_circle();
    let rim: Vec<(f64, f64)> = (62..=120)
        .step_by(3)
        .map(|a| {
            (
                f64::from(a).to_radians().cos(),
                f64::from(a).to_radians().sin(),
            )
        })
        .collect();
    let mut point_drag = PointDrag::new(id(2));
    let mut solved = None;
    for step in steps(&rim) {
        solved = Some(drag(&mut point_drag, &sketch, &[step]));
        assert!(point_drag.gap_px <= 13.0 + 1e-6, "{}", point_drag.gap_px);
    }
    let after = released(&point_drag, &sketch, &solved.expect("the drag solves"));
    assert!(tangent_on_its_curve(&after), "{:?}", after.constraints);
}

#[test]
fn a_tangent_breaks_with_the_point_on_curve_it_rests_on() {
    let sketch = tangent_on_circle();
    let (x, y) = (0.5, 0.75f64.sqrt());
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(
        &mut point_drag,
        &sketch,
        &steps(&[
            (x, y),
            (0.3f64.mul_add(-0.75f64.sqrt(), x), 0.3f64.mul_add(0.5, y)),
        ]),
    );
    let after = released(&point_drag, &sketch, &solved);
    assert!(tangent_on_its_curve(&after), "{:?}", after.constraints);
}

#[test]
fn a_release_in_the_hold_margin_stores_no_snap_the_drag_never_showed() {
    let sketch = Sketch {
        points: vec![
            point(1, -2.0, 0.47, false),
            point(2, -0.5, 1.2, false),
            point(3, 1.0, 0.5, false),
        ],
        entities: vec![line(11, 1, 2)],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(
        &mut point_drag,
        &sketch,
        &steps(&[(-0.5, 1.2), (1.0, 0.8), (1.0, 0.53), (1.12, 0.48)]),
    );
    let coincident = [SketchConstraint::Coincident { a: id(2), b: id(3) }];
    assert_eq!(held(&point_drag), coincident);
    assert_eq!(point_drag.dropping, [point_drag.held[0].0]);
    let after = released(&point_drag, &sketch, &solved);
    assert!(after.constraints.is_empty(), "{:?}", after.constraints);
}

#[test]
fn an_arc_end_back_at_its_tangent_on_a_line_body_holds_the_tangent() {
    let sketch = Sketch {
        points: vec![
            point(1, 1.0, 1.5, true),
            point(2, 1.0, 0.5, false),
            point(3, 0.0, 1.5, false),
            point(4, -0.5, 0.5, true),
            point(5, 3.5, 0.5, true),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Arc {
                    center: id(1),
                    start: id(2),
                    end: id(3),
                },
            ),
            line(12, 4, 5),
        ],
        constraints: vec![(
            id(21),
            SketchConstraint::PointOnEntity {
                point: id(2),
                entity: id(12),
            },
        )],
        ..Sketch::default()
    };
    let mut point_drag = PointDrag::new(id(2));
    drag(&mut point_drag, &sketch, &[(1.3, 0.5), (1.05, 0.5)]);
    assert_eq!(
        held(&point_drag),
        [SketchConstraint::Tangent {
            a: id(12),
            b: id(11),
            internal: false
        }]
    );
}

/// A free 2 x 2 square with a circle 15 whose center 5 snapped onto its top line 13 at (0.6, 2).
fn circle_on_square() -> Sketch {
    let mut sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, 2.0, 0.0, false),
            point(3, 2.0, 2.0, false),
            point(4, 0.0, 2.0, false),
            point(5, 0.6, 2.0, false),
        ],
        entities: vec![
            line(11, 1, 2),
            line(12, 2, 3),
            line(13, 3, 4),
            line(14, 4, 1),
            (
                id(15),
                SketchEntity::Circle {
                    center: id(5),
                    radius: 0.3,
                },
            ),
        ],
        constraints: vec![
            (id(21), SketchConstraint::Horizontal { line: id(11) }),
            (id(22), SketchConstraint::Vertical { line: id(12) }),
            (id(23), SketchConstraint::Horizontal { line: id(13) }),
            (id(24), SketchConstraint::Vertical { line: id(14) }),
        ],
        ..Sketch::default()
    };
    for change in [
        SketchChange::AddConstraint {
            id: id(25),
            constraint: SketchConstraint::PointOnEntity {
                point: id(5),
                entity: id(13),
            },
        },
        SketchChange::SetAutomatic {
            id: id(25),
            snapped: Some(id(5)),
        },
    ] {
        sketch.apply_change(change);
    }
    sketch
}

/// Whether `solved` leaves the points `ids` where `sketch` stores them.
fn unmoved(sketch: &Sketch, solved: &DragSolve, ids: &[u128]) -> bool {
    ids.iter().all(|n| {
        let stored = sketch
            .points
            .iter()
            .find(|(i, _)| *i == id(*n))
            .map(|(_, p)| p.pos)
            .expect("the point is stored");
        solved
            .positions
            .iter()
            .find(|(i, _)| *i == id(*n))
            .is_none_or(|(_, p)| p.distance(stored) < 1e-9)
    })
}

#[test]
fn a_snapped_circle_slides_along_its_line_and_leaves_the_square_still() {
    let sketch = circle_on_square();
    let mut point_drag = PointDrag::new(id(5));
    let solved = drag(&mut point_drag, &sketch, &[(0.7, 2.02), (0.9, 2.05)]);
    assert!(unmoved(&sketch, &solved, &[1, 2, 3, 4]));
    assert!(at(&solved, 5).distance(Point2D::new(0.9, 2.0)) < 1e-6);
    let solved = drag(&mut point_drag, &sketch, &[(0.9, 2.2)]);
    assert_eq!(point_drag.broken, [id(25)]);
    assert!(unmoved(&sketch, &solved, &[1, 2, 3, 4]));
    assert!(at(&solved, 5).distance(Point2D::new(0.9, 2.2)) < 1e-6);
}

/// [`circle_on_square`] with a line end snapped onto the circle.
fn chain() -> Sketch {
    let mut sketch = circle_on_square();
    sketch
        .points
        .extend([point(6, 0.6, 3.0, false), point(7, 0.6, 2.3, false)]);
    sketch.entities.push(line(16, 6, 7));
    for change in [
        SketchChange::AddConstraint {
            id: id(26),
            constraint: SketchConstraint::PointOnEntity {
                point: id(7),
                entity: id(15),
            },
        },
        SketchChange::SetAutomatic {
            id: id(26),
            snapped: Some(id(7)),
        },
    ] {
        sketch.apply_change(change);
    }
    sketch
}

#[test]
fn a_line_end_on_the_circle_follows_down_the_chain_and_never_pulls_it_up() {
    let sketch = chain();
    let mut corner = PointDrag::new(id(3));
    let solved = drag(&mut corner, &sketch, &[(2.1, 2.2), (2.2, 2.5)]);
    assert!(corner.broken.is_empty());
    assert!(at(&solved, 7).distance(Point2D::new(0.6, 2.8)) < 1e-3);
    let mut end = PointDrag::new(id(7));
    let solved = drag(&mut end, &sketch, &[(0.7, 2.31), (0.8, 2.27)]);
    assert!(unmoved(&sketch, &solved, &[1, 2, 3, 4, 5]));
    assert!((at(&solved, 7).distance(Point2D::new(0.6, 2.0)) - 0.3).abs() < 1e-6);
}

#[test]
fn a_circle_dragged_with_a_line_end_on_it_keeps_its_radius_and_the_end_follows() {
    let sketch = chain();
    let mut center = PointDrag::new(id(5));
    let solved = drag(&mut center, &sketch, &[(0.7, 2.01), (1.0, 2.01)]);
    assert!(unmoved(&sketch, &solved, &[1, 2, 3, 4, 6]));
    assert!(solved
        .radii
        .iter()
        .all(|(i, r)| *i != id(15) || (r - 0.3).abs() < 1e-9));
    assert!((at(&solved, 7).distance(at(&solved, 5)) - 0.3).abs() < 1e-6);
}

#[test]
fn what_followed_an_attachment_that_breaks_goes_back_to_where_the_drag_found_it() {
    let mut sketch = circle_on_square();
    sketch.points.push(point(8, 0.2, 1.3, true));
    sketch.constraints.push((
        id(27),
        SketchConstraint::Distance {
            a: id(5),
            b: id(8),
            value: 0.65_f64.sqrt(),
            axis: modeling_module::operation::sketch::DistanceAxis::Aligned,
        },
    ));
    let mut point_drag = PointDrag::new(id(3));
    let solved = drag(&mut point_drag, &sketch, &[(2.0, 2.04), (2.0, 2.08)]);
    assert!(point_drag.broken.is_empty());
    assert!(!unmoved(&sketch, &solved, &[5]));
    let solved = drag(&mut point_drag, &sketch, &[(2.0, 2.3)]);
    assert_eq!(point_drag.broken, [id(25)]);
    assert!(unmoved(&sketch, &solved, &[5]));
    assert!(at(&solved, 3).distance(Point2D::new(2.0, 2.3)) < 1e-6);
}

#[test]
fn a_flick_through_a_snap_stores_nothing_and_a_rest_in_it_stores_it() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    let solved = drag(&mut point_drag, &sketch, &[(1.5, 0.62), (1.96, 0.61)]);
    assert_eq!(held(&point_drag).len(), 1);
    assert!(released_after(&point_drag, &sketch, &solved, 40)
        .constraints
        .is_empty());
    let solved = drag(&mut point_drag, &sketch, &[(1.97, 0.61); 8]);
    assert_eq!(
        released_after(&point_drag, &sketch, &solved, 0)
            .constraints
            .len(),
        1
    );
}

#[test]
fn a_snap_taken_again_settles_again_before_a_release_stores_it() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    drag(&mut point_drag, &sketch, &[(1.5, 0.62), (1.96, 0.61)]);
    drag(&mut point_drag, &sketch, &[(1.97, 0.61); 8]);
    drag(&mut point_drag, &sketch, &[(2.12, 0.6), (2.18, 0.6)]);
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
    let solved = drag(&mut point_drag, &sketch, &[(2.08, 0.6)]);
    assert_eq!(held(&point_drag).len(), 1);
    assert!(released_after(&point_drag, &sketch, &solved, 40)
        .constraints
        .is_empty());
    assert_eq!(
        released_after(&point_drag, &sketch, &solved, 130)
            .constraints
            .len(),
        1
    );
}

#[test]
fn a_snap_shows_as_dropped_until_it_settles() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    drag(&mut point_drag, &sketch, &[(1.5, 0.62), (1.96, 0.61)]);
    assert_eq!(point_drag.dropping.len(), 1);
    point_drag.settle(now(130));
    assert!(point_drag.dropping.is_empty());
    assert!(!point_drag.settling);
}

#[test]
fn a_corner_held_by_two_automatic_directions_breaks_them_and_leaves_its_far_ends() {
    let mut sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, false),
            point(2, 4.0, 0.0, false),
            point(3, 4.0, 0.8, false),
            point(4, 0.8, 0.8, false),
        ],
        entities: vec![line(11, 1, 2), line(12, 2, 3), line(13, 3, 4)],
        ..Sketch::default()
    };
    for (n, constraint, snapped) in [
        (
            21,
            SketchConstraint::Coincident {
                a: id(1),
                b: ORIGIN,
            },
            id(1),
        ),
        (
            22,
            SketchConstraint::PointOnEntity {
                point: id(2),
                entity: modeling_module::operation::sketch::X_AXIS,
            },
            id(2),
        ),
        (23, SketchConstraint::Vertical { line: id(12) }, id(12)),
        (24, SketchConstraint::Horizontal { line: id(13) }, id(13)),
    ] {
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(n),
            constraint,
        });
        sketch.apply_change(SketchChange::SetAutomatic {
            id: id(n),
            snapped: Some(snapped),
        });
    }
    let mut point_drag = PointDrag::new(id(3));
    let solved = drag(&mut point_drag, &sketch, &steps(&[(4.0, 0.8), (4.2, 0.6)]));
    assert!(unmoved(&sketch, &solved, &[1, 2, 4]), "{solved:?}");
    assert!(at(&solved, 3).distance(Point2D::new(4.2, 0.6)) < 1e-6);
}

#[test]
fn a_corner_dragged_slowly_off_two_automatic_directions_never_jumps_back() {
    let sketch = with_automatic(
        Sketch {
            points: vec![
                point(1, 0.0, 0.0, false),
                point(2, 2.0, 0.0, false),
                point(3, 2.0, 2.0, false),
                point(4, 0.0, 2.0, false),
            ],
            entities: vec![
                line(11, 1, 2),
                line(12, 2, 3),
                line(13, 3, 4),
                line(14, 4, 1),
            ],
            ..Sketch::default()
        },
        vec![
            (22, SketchConstraint::Vertical { line: id(12) }, 12),
            (23, SketchConstraint::Horizontal { line: id(13) }, 13),
            (24, SketchConstraint::Vertical { line: id(14) }, 14),
        ],
    );
    let mut point_drag = PointDrag::new(id(3));
    let mut last = Point2D::new(2.0, 2.0);
    for i in 2..=36 {
        let to = 2.0 + f64::from(i) * 0.0125;
        let solved = drag(&mut point_drag, &sketch, &[(to, to)]);
        let now = at(&solved, 3);
        assert!(
            now.x >= last.x - 1e-6 && now.y >= last.y - 1e-6,
            "move {i}: {last:?} to {now:?}"
        );
        last = now;
    }
    assert!(last.distance(Point2D::new(2.45, 2.45)) < 1e-6);
}

#[test]
fn a_free_drag_leaves_what_snapped_behind_and_lets_go_of_it_only_where_it_moved() {
    let sketch = circle_on_square();
    let mut along = PointDrag::new(id(3));
    along.free = true;
    let solved = drag(&mut along, &sketch, &[(2.1, 2.003), (2.3, 2.0025)]);
    assert_eq!(released(&along, &sketch, &solved).constraints.len(), 5);
    let mut up = PointDrag::new(id(3));
    up.free = true;
    let solved = drag(&mut up, &sketch, &[(2.1, 2.2), (2.2, 2.5)]);
    assert!(unmoved(&sketch, &solved, &[5]));
    assert!(at(&solved, 3).distance(Point2D::new(2.2, 2.5)) < 1e-6);
    let after = released(&up, &sketch, &solved);
    assert!(after.constraints.iter().all(|(i, _)| *i != id(25)));
}

#[test]
fn a_free_drag_lets_go_of_the_origin_at_once() {
    let mut sketch = line_and_point();
    for change in [
        SketchChange::AddConstraint {
            id: id(21),
            constraint: SketchConstraint::Coincident {
                a: id(1),
                b: ORIGIN,
            },
        },
        SketchChange::SetAutomatic {
            id: id(21),
            snapped: Some(id(1)),
        },
    ] {
        sketch.apply_change(change);
    }
    let mut point_drag = PointDrag::new(id(1));
    point_drag.free = true;
    let solved = drag(&mut point_drag, &sketch, &[(0.02, 0.01), (0.05, 0.03)]);
    assert!(at(&solved, 1).distance(Point2D::new(0.05, 0.03)) < 1e-6);
    let after = released(&point_drag, &sketch, &solved);
    assert!(after.constraints.iter().all(|(i, _)| *i != id(21)));
}

#[test]
fn a_free_drag_pulls_a_snapped_point_off_at_once() {
    let sketch = line_and_point();
    let mut point_drag = PointDrag::new(id(2));
    point_drag.free = true;
    let solved = drag(&mut point_drag, &sketch, &[(1.5, 0.62), (1.97, 0.61)]);
    assert!(point_drag.held.is_empty());
    assert!(at(&solved, 2).distance(Point2D::new(1.97, 0.61)) < 1e-9);
}

/// Applies `constraints` to `sketch`, each automatic with the reference that snapped.
fn with_automatic(mut sketch: Sketch, constraints: Vec<(u128, SketchConstraint, u128)>) -> Sketch {
    for (n, constraint, snapped) in constraints {
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(n),
            constraint,
        });
        sketch.apply_change(SketchChange::SetAutomatic {
            id: id(n),
            snapped: Some(id(snapped)),
        });
    }
    sketch
}

#[test]
fn an_automatic_perpendicular_pulled_sideways_breaks_and_leaves_the_other_line_still() {
    let sketch = with_automatic(
        Sketch {
            points: vec![
                point(1, 0.0, 0.0, false),
                point(2, 2.0, 0.4, false),
                point(3, 1.6, 2.4, false),
            ],
            entities: vec![line(11, 1, 2), line(12, 2, 3)],
            ..Sketch::default()
        },
        vec![(
            21,
            SketchConstraint::Perpendicular {
                a: id(12),
                b: id(11),
            },
            12,
        )],
    );
    let mut point_drag = PointDrag::new(id(3));
    let solved = drag(&mut point_drag, &sketch, &steps(&[(1.6, 2.4), (1.2, 2.2)]));
    assert_eq!(point_drag.broken, [id(21)]);
    assert!(unmoved(&sketch, &solved, &[1, 2]), "{solved:?}");
    assert!(at(&solved, 3).distance(Point2D::new(1.2, 2.2)) < 1e-6);
}

#[test]
fn a_circle_carrying_a_horizontal_line_end_leaves_its_far_end_still() {
    let sketch = with_automatic(
        Sketch {
            points: vec![
                point(5, 5.0, 5.0, false),
                point(6, 8.0, 5.0, false),
                point(7, 6.0, 5.0, false),
            ],
            entities: vec![
                (
                    id(15),
                    SketchEntity::Circle {
                        center: id(5),
                        radius: 1.0,
                    },
                ),
                line(16, 6, 7),
            ],
            ..Sketch::default()
        },
        vec![
            (
                21,
                SketchConstraint::PointOnEntity {
                    point: id(7),
                    entity: id(15),
                },
                7,
            ),
            (22, SketchConstraint::Horizontal { line: id(16) }, 16),
        ],
    );
    let mut center = PointDrag::new(id(5));
    let solved = drag(&mut center, &sketch, &steps(&[(5.0, 5.0), (5.5, 5.5)]));
    assert!(center.broken.is_empty());
    assert!(unmoved(&sketch, &solved, &[6]), "{solved:?}");
    assert!((at(&solved, 7).y - 5.0).abs() < 1e-6);
    assert!((at(&solved, 7).distance(at(&solved, 5)) - 1.0).abs() < 1e-6);
    let solved = drag(&mut center, &sketch, &steps(&[(5.5, 5.5), (5.5, 6.5)]));
    assert_eq!(center.broken, [id(22)]);
    assert!(unmoved(&sketch, &solved, &[6]), "{solved:?}");
    assert!((at(&solved, 7).distance(at(&solved, 5)) - 1.0).abs() < 1e-6);
}

/// A polyline from point 1 up to point 3 with automatic Horizontal and Vertical, and an
/// arc 13 around point 4 leaving its last line at point 3 with an automatic Tangent.
fn line_and_tangent_arc() -> Sketch {
    with_automatic(
        Sketch {
            points: vec![
                point(1, 0.0, 1.0, false),
                point(2, 0.0, 0.0, false),
                point(3, 1.0, 0.0, false),
                point(4, 1.0, 0.8, false),
                point(5, 1.8, 0.8, false),
            ],
            entities: vec![
                line(11, 1, 2),
                line(12, 2, 3),
                (
                    id(13),
                    SketchEntity::Arc {
                        center: id(4),
                        start: id(3),
                        end: id(5),
                    },
                ),
            ],
            ..Sketch::default()
        },
        vec![
            (21, SketchConstraint::Vertical { line: id(11) }, 11),
            (22, SketchConstraint::Horizontal { line: id(12) }, 12),
            (
                23,
                SketchConstraint::Tangent {
                    a: id(12),
                    b: id(13),
                    internal: false,
                },
                13,
            ),
        ],
    )
}

#[test]
fn a_tangent_arc_end_dragged_reshapes_the_arc_and_leaves_the_lines_still() {
    let sketch = line_and_tangent_arc();
    let mut point_drag = PointDrag::new(id(5));
    let solved = drag(&mut point_drag, &sketch, &steps(&[(1.8, 0.8), (2.0, 0.5)]));
    assert!(point_drag.broken.is_empty(), "{:?}", point_drag.broken);
    assert!(unmoved(&sketch, &solved, &[1, 2, 3]), "{solved:?}");
    assert!(at(&solved, 5).distance(Point2D::new(2.0, 0.5)) < 1e-6);
}

#[test]
fn a_joint_turned_off_its_tangent_breaks_it_and_leaves_the_arc_end_still() {
    let sketch = line_and_tangent_arc();
    let mut point_drag = PointDrag::new(id(3));
    let solved = drag(&mut point_drag, &sketch, &steps(&[(1.0, 0.0), (1.1, -0.3)]));
    assert!(
        point_drag.broken.contains(&id(23)),
        "{:?}",
        point_drag.broken
    );
    assert!(unmoved(&sketch, &solved, &[1, 2, 5]), "{solved:?}");
    assert!(at(&solved, 3).distance(Point2D::new(1.1, -0.3)) < 1e-6);
}

/// A rectangle drawn off the origin from (0.5, -1) to (2, 0.5), with its bottom corners.
fn rectangle_off_origin() -> (Sketch, Uuid, Uuid) {
    use modeling_module::session_data::SketchTool;
    use modeling_workspace::viewport::sketch_mode::{tool_click, ToolState};
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let at = |x, y| Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    };
    let _ = tool_click(SketchTool::Rectangle, &mut state, at(0.5, -1.0), &sketch);
    let corner = tool_click(SketchTool::Rectangle, &mut state, at(2.0, 0.5), &sketch);
    for change in corner.changes {
        sketch.apply_change(change);
    }
    let corner = |x, y| {
        sketch
            .points
            .iter()
            .find(|(_, p)| p.pos.distance(Point2D::new(x, y)) < 1e-9)
            .map(|(id, _)| *id)
            .expect("the rectangle has this corner")
    };
    let (left, right) = (corner(0.5, -1.0), corner(2.0, -1.0));
    (sketch, left, right)
}

/// The rectangle with its bottom left corner dragged onto the mirror image of the bottom right one in the Y axis.
fn symmetric_rectangle() -> (Sketch, Uuid, Uuid) {
    let (sketch, left, right) = rectangle_off_origin();
    let mut point_drag = PointDrag::new(left);
    let solved = drag(&mut point_drag, &sketch, &[(-1.0, -1.0), (-1.97, -1.01)]);
    assert!(at_id(&solved, left).distance(Point2D::new(-2.0, -1.0)) < 1e-9);
    (released(&point_drag, &sketch, &solved), left, right)
}

fn at_id(solved: &DragSolve, point: Uuid) -> Point2D {
    solved
        .positions
        .iter()
        .find(|(i, _)| *i == point)
        .map(|(_, p)| *p)
        .expect("the point is solved")
}

#[test]
fn a_corner_snapped_symmetric_to_its_neighbour_follows_it_mirrored() {
    let (sketch, left, right) = symmetric_rectangle();
    let symmetric = SketchConstraint::Symmetric {
        a: left,
        b: right,
        axis: Y_AXIS,
    };
    assert!(
        sketch
            .constraints
            .iter()
            .any(|(i, c)| *c == symmetric && sketch.snapped(*i) == Some(left)),
        "{:?}",
        sketch.constraints
    );
    let mut point_drag = PointDrag::new(right);
    let solved = drag(&mut point_drag, &sketch, &[(2.5, -1.1), (3.0, -1.2)]);
    assert!(point_drag.broken.is_empty(), "{:?}", point_drag.broken);
    assert!(at_id(&solved, left).distance(Point2D::new(-3.0, -1.2)) < 1e-6);
}

#[test]
fn a_symmetric_corner_pulled_off_its_mirror_image_breaks_it_and_leaves_its_neighbour() {
    let (sketch, left, right) = symmetric_rectangle();
    let mut point_drag = PointDrag::new(left);
    let solved = drag(&mut point_drag, &sketch, &[(-2.05, -1.0), (-2.2, -1.0)]);
    assert_eq!(point_drag.broken.len(), 1, "{:?}", point_drag.broken);
    assert!(at_id(&solved, left).distance(Point2D::new(-2.2, -1.0)) < 1e-6);
    assert!(at_id(&solved, right).distance(Point2D::new(2.0, -1.0)) < 1e-6);
}

/// A rectangle from (0, 0) to (1.2, 1.0) and a two point circle drawn through those corners.
fn circle_through_two_corners() -> Sketch {
    use modeling_module::session_data::SketchTool;
    use modeling_workspace::viewport::sketch_mode::{tool_click, ToolState};
    let mut sketch = Sketch::default();
    let at = |x, y| Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    };
    for (tool, clicks) in [
        (SketchTool::Rectangle, [(0.0, 0.0), (1.2, 1.0)]),
        (SketchTool::TwoPointCircle, [(0.0, 0.0), (1.2, 1.0)]),
    ] {
        let mut state = ToolState::default();
        for (x, y) in clicks {
            for change in tool_click(tool, &mut state, at(x, y), &sketch).changes {
                sketch.apply_change(change);
            }
        }
    }
    sketch
}

fn corner(sketch: &Sketch, x: f64, y: f64) -> Uuid {
    sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(Point2D::new(x, y)) < 1e-9)
        .map(|(id, _)| *id)
        .expect("the rectangle has this corner")
}

#[test]
fn a_circle_drawn_through_two_corners_resizes_to_follow_a_dragged_corner() {
    let sketch = circle_through_two_corners();
    let (start, far) = (corner(&sketch, 0.0, 0.0), corner(&sketch, 1.2, 1.0));
    let (circle, center) = sketch
        .entities
        .iter()
        .find_map(|(id, e)| match e {
            SketchEntity::Circle { center, .. } => Some((*id, *center)),
            _ => None,
        })
        .expect("the circle is drawn");
    let mut point_drag = PointDrag::new(far);
    let path: Vec<(f64, f64)> = (1..=30)
        .map(|i| f64::from(i) * 0.005)
        .map(|t| (1.2 + t, 1.0 + t))
        .collect();
    let solved = drag(&mut point_drag, &sketch, &path);
    assert!(point_drag.broken.is_empty(), "{:?}", point_drag.broken);
    let radius = solved
        .radii
        .iter()
        .find(|(i, _)| *i == circle)
        .map(|(_, r)| *r)
        .expect("the circle resizes");
    let center = at_id(&solved, center);
    assert!(at_id(&solved, far).distance(Point2D::new(1.35, 1.15)) < 1e-6);
    assert!(at_id(&solved, start).distance(Point2D::new(0.0, 0.0)) < 1e-9);
    for corner in [start, far] {
        assert!((at_id(&solved, corner).distance(center) - radius).abs() < 1e-6);
    }
    let released = released(&point_drag, &sketch, &solved);
    let settled = solve_sketch(&released, None);
    let far = settled
        .positions
        .iter()
        .find(|(i, _)| *i == far)
        .map(|(_, p)| *p)
        .expect("the corner is solved");
    assert!(far.distance(Point2D::new(1.35, 1.15)) < 1e-6, "{far:?}");
}

#[test]
fn a_corner_never_snaps_back_onto_a_circle_through_it_that_cannot_follow() {
    let mut sketch = circle_through_two_corners();
    let circle = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Circle { .. }))
        .map(|(id, _)| *id)
        .expect("the circle is drawn");
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(99),
        constraint: SketchConstraint::Radius {
            entity: circle,
            value: 1.2_f64.hypot(1.0) / 2.0,
        },
    });
    let far = corner(&sketch, 1.2, 1.0);
    let mut point_drag = PointDrag::new(far);
    for i in 1..=15 {
        let t = f64::from(i) * 0.005;
        let cursor = Point2D::new(1.2 + t, 1.0 + t);
        let solved = drag(&mut point_drag, &sketch, &[(cursor.x, cursor.y)]);
        assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
        assert!(at_id(&solved, far).distance(cursor) < 1e-6, "move {i}");
    }
}

/// A free triangle with corners (1, 1), (3, 1) and (2, 2.5) and a 3-point circle drawn through them.
fn circle_through_triangle() -> Sketch {
    use modeling_module::session_data::SketchTool;
    use modeling_workspace::viewport::sketch_mode::{tool_click, ToolState};
    let corners = [(1.0, 1.0), (3.0, 1.0), (2.0, 2.5)];
    let mut sketch = Sketch::default();
    let at = |(x, y)| Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    };
    for (tool, clicks) in [
        (SketchTool::Line, [&corners[..], &corners[..1]].concat()),
        (SketchTool::ThreePointCircle, corners.to_vec()),
    ] {
        let mut state = ToolState::default();
        for click in clicks {
            for change in tool_click(tool, &mut state, at(click), &sketch).changes {
                sketch.apply_change(change);
            }
        }
    }
    sketch
}

/// Drags the center of [`circle_through_triangle`] by `(dx, dy)` in 40 steps and checks the triangle moved along on the circle.
fn drag_circle_through_triangle(dx: f64, dy: f64) {
    let sketch = circle_through_triangle();
    let (circle, center, radius) = sketch
        .entities
        .iter()
        .find_map(|(id, e)| match e {
            SketchEntity::Circle { center, radius } => Some((*id, *center, *radius)),
            _ => None,
        })
        .expect("the circle is drawn");
    let rims = sketch
        .constraints
        .iter()
        .filter(|(id, c)| {
            sketch.is_automatic(*id)
                && matches!(c, SketchConstraint::PointOnEntity { entity, .. } if *entity == circle)
        })
        .count();
    assert_eq!(rims, 3, "{:?}", sketch.constraints);
    let corners = [(1.0, 1.0), (3.0, 1.0), (2.0, 2.5)];
    let corner_ids: Vec<Uuid> = corners
        .iter()
        .map(|(x, y)| corner(&sketch, *x, *y))
        .collect();
    let from = sketch.point_position(center).expect("the center is stored");
    let path: Vec<(f64, f64)> = (1..=40)
        .map(|i| f64::from(i) / 40.0)
        .map(|t| (dx.mul_add(t, from.x), dy.mul_add(t, from.y)))
        .collect();
    let mut point_drag = PointDrag::new(center);
    let solved = drag(&mut point_drag, &sketch, &path);
    assert!(point_drag.broken.is_empty(), "{:?}", point_drag.broken);
    assert!(point_drag.held.is_empty(), "{:?}", point_drag.held);
    let moved = Point2D::new(from.x + dx, from.y + dy);
    assert!(at_id(&solved, center).distance(moved) < 1e-6);
    for (n, (x, y)) in corner_ids.iter().zip(corners) {
        let expected = Point2D::new(x + dx, y + dy);
        assert!(at_id(&solved, *n).distance(expected) < 1e-6, "{n}");
    }
    let settled = solve_sketch(&released(&point_drag, &sketch, &solved), None);
    let settled_at = |point: Uuid| {
        settled
            .positions
            .iter()
            .find(|(i, _)| *i == point)
            .map(|(_, p)| *p)
            .expect("the point is solved")
    };
    for n in &corner_ids {
        assert!((settled_at(*n).distance(settled_at(center)) - radius).abs() < 1e-6);
    }
}

#[test]
fn a_circle_its_rim_snaps_pin_carries_the_triangle_when_its_center_is_dragged() {
    drag_circle_through_triangle(0.4, -0.2);
}

#[test]
fn a_carried_triangle_never_snaps_the_center_dragged_across_where_its_side_was() {
    drag_circle_through_triangle(0.0, -0.5);
}

#[test]
fn a_corner_released_onto_a_free_point_pulls_off_it_again() {
    let sketch = line_and_point();
    let mut onto = PointDrag::new(id(2));
    let solved = drag(&mut onto, &sketch, &[(1.5, 0.62), (2.0, 0.6)]);
    let sketch = released(&onto, &sketch, &solved);
    let mut off = PointDrag::new(id(2));
    let solved = drag(&mut off, &sketch, &[(2.0, 0.7), (2.0, 0.9)]);
    assert_eq!(off.broken.len(), 1, "{:?}", sketch.constraints);
    assert!(at(&solved, 2).distance(Point2D::new(2.0, 0.9)) < 1e-9);
    assert!(unmoved(&sketch, &solved, &[3]));
}

/// A free square from (20, 15) to (35, 30) mm and a circle of radius 3 mm around (8, 25), drawn with their tools.
fn square_and_circle() -> Sketch {
    draw(&[
        (SketchTool::Rectangle, &[(20.0, 15.0), (35.0, 30.0)]),
        (SketchTool::Circle, &[(8.0, 25.0), (11.0, 25.0)]),
    ])
}

/// The corners of [`square_and_circle`].
const SQUARE: [(f64, f64); 4] = [(20.0, 15.0), (35.0, 30.0), (35.0, 15.0), (20.0, 30.0)];

fn points_at(sketch: &Sketch, at: &[(f64, f64)]) -> Vec<Uuid> {
    at.iter().map(|p| point_at(sketch, *p)).collect()
}

fn line_from(sketch: &Sketch, a: (f64, f64), b: (f64, f64)) -> Uuid {
    let ends = [point_at(sketch, a), point_at(sketch, b)];
    sketch
        .entities
        .iter()
        .find(|(_, e)| {
            matches!(e, SketchEntity::Line { start, end } if ends.contains(start) && ends.contains(end))
        })
        .map(|(id, _)| *id)
        .expect("a line joins the points")
}

fn circle_around(sketch: &Sketch, center: Uuid) -> (Uuid, f64) {
    sketch
        .entities
        .iter()
        .find_map(|(id, e)| match e {
            SketchEntity::Circle { center: c, radius } if *c == center => Some((*id, *radius)),
            _ => None,
        })
        .expect("a circle sits around the point")
}

fn near(at: Point2D, (x, y): (f64, f64), tolerance: f64) -> bool {
    at.distance(Point2D::new(x, y)) <= tolerance
}

/// Whether `points` sit in `after` within 0.1 mm of where `before` has them.
fn still(before: &Sketch, after: &Sketch, points: &[Uuid]) -> bool {
    points
        .iter()
        .all(|p| position(after, *p).distance(position(before, *p)) <= 0.1)
}

/// The constraints of `sketch` naming `point`.
fn naming(sketch: &Sketch, point: Uuid) -> Vec<SketchConstraint> {
    sketch
        .constraints
        .iter()
        .filter(|(_, c)| c.refs().contains(&point))
        .map(|(_, c)| c.clone())
        .collect()
}

fn stored_automatic(sketch: &Sketch, constraint: &SketchConstraint) -> bool {
    sketch
        .constraints
        .iter()
        .any(|(i, c)| c == constraint && sketch.is_automatic(*i))
}

/// [`square_and_circle`] with the center dragged onto the left edge at `at`, and that edge.
fn circle_on_left_edge(at: (f64, f64)) -> (Sketch, Uuid) {
    let sketch = square_and_circle();
    let edge = line_from(&sketch, (20.0, 30.0), (20.0, 15.0));
    (dragged(&sketch, (8.0, 25.0), at), edge)
}

#[test]
fn a_center_dragged_onto_an_edge_midpoint_holds_it_within_its_zone_and_stores_it() {
    let sketch = square_and_circle();
    let center = point_at(&sketch, (8.0, 25.0));
    let midpoint = SketchConstraint::Midpoint {
        point: center,
        line: line_from(&sketch, (20.0, 30.0), (20.0, 15.0)),
    };
    let hand = Hand::drag(&sketch, (8.0, 25.0), (20.0, 22.5));
    let first = hand.first_held_px(&midpoint);
    assert!(first.is_some_and(|px| px <= 12.0), "{first:?}");
    let (after, _) = hand.release(&sketch);
    assert!(
        stored_automatic(&after, &midpoint),
        "{:?}",
        after.constraints
    );
    assert!(near(position(&after, center), (20.0, 22.5), 0.25));
    assert!(still(&sketch, &after, &points_at(&sketch, &SQUARE)));
}

#[test]
fn a_center_pulled_off_an_edge_midpoint_lets_go_of_it_and_leaves_the_square() {
    let (attached, edge) = circle_on_left_edge((20.0, 22.5));
    let center = point_at(&attached, (20.0, 22.5));
    assert_eq!(
        naming(&attached, center),
        [SketchConstraint::Midpoint {
            point: center,
            line: edge
        }]
    );
    let after = dragged(&attached, (20.0, 22.5), (4.0, 22.5));
    assert!(near(position(&after, center), (4.0, 22.5), 0.3));
    assert!(still(&attached, &after, &points_at(&attached, &SQUARE)));
    assert_eq!(naming(&after, center), []);
}

#[test]
fn a_square_corner_dragged_carries_the_circle_on_its_edge_midpoint() {
    let (attached, edge) = circle_on_left_edge((20.0, 22.5));
    let center = point_at(&attached, (20.0, 22.5));
    let midpoint = SketchConstraint::Midpoint {
        point: center,
        line: edge,
    };
    assert!(naming(&attached, center).contains(&midpoint));
    let [bottom, top] = [(20.0, 15.0), (20.0, 30.0)].map(|p| point_at(&attached, p));
    let after = dragged(&attached, (20.0, 30.0), (24.0, 34.0));
    assert!(near(position(&after, top), (24.0, 34.0), 0.3));
    let (b, t) = (position(&after, bottom), position(&after, top));
    let middle = ((b.x + t.x) / 2.0, (b.y + t.y) / 2.0);
    assert!(near(position(&after, center), middle, 0.1), "{middle:?}");
    assert!(naming(&after, center).contains(&midpoint));
}

#[test]
fn a_center_dragged_across_an_edge_into_the_square_stores_nothing() {
    let sketch = square_and_circle();
    let center = point_at(&sketch, (8.0, 25.0));
    let after = dragged(&sketch, (8.0, 25.0), (28.0, 22.0));
    assert!(near(position(&after, center), (28.0, 22.0), 0.3));
    assert_eq!(naming(&after, center), []);
    assert!(still(&sketch, &after, &points_at(&sketch, &SQUARE)));
}

#[test]
fn a_line_end_pulled_off_a_circle_on_an_edge_leaves_the_circle_and_the_square() {
    let (attached, _) = circle_on_left_edge((20.0, 19.0));
    let sketch = draw_on(
        attached,
        &[(SketchTool::Line, &[(8.0, 12.0), (17.0, 19.0)])],
    );
    let end = point_at(&sketch, (17.0, 19.0));
    let center = point_at(&sketch, (20.0, 19.0));
    let (circle, _) = circle_around(&sketch, center);
    assert!(
        naming(&sketch, end).contains(&SketchConstraint::PointOnEntity {
            point: end,
            entity: circle
        }),
        "{:?}",
        sketch.constraints
    );
    let after = dragged(&sketch, (17.0, 19.0), (12.0, 16.0));
    assert!(near(position(&after, end), (12.0, 16.0), 0.3));
    let others = points_at(
        &sketch,
        &[SQUARE.as_slice(), &[(20.0, 19.0), (8.0, 12.0)]].concat(),
    );
    assert!(still(&sketch, &after, &others));
    assert_eq!(naming(&after, end), []);
}

/// Two free lines, A from (5, 8) to (25, 14) mm and B from (10, 25) to (14, 32), drawn with the Line tool.
fn two_lines() -> Sketch {
    draw(&[
        (SketchTool::Line, &[(5.0, 8.0), (25.0, 14.0)]),
        (SketchTool::Line, &[(10.0, 25.0), (14.0, 32.0)]),
    ])
}

#[test]
fn a_line_end_dragged_onto_a_free_lines_body_stores_only_point_on_curve_and_leaves_the_line() {
    let sketch = two_lines();
    let end = point_at(&sketch, (14.0, 32.0));
    let on_a = SketchConstraint::PointOnEntity {
        point: end,
        entity: line_from(&sketch, (5.0, 8.0), (25.0, 14.0)),
    };
    let after = dragged(&sketch, (14.0, 32.0), (13.0, 10.4));
    assert_eq!(naming(&after, end), std::slice::from_ref(&on_a));
    assert!(stored_automatic(&after, &on_a));
    assert!(near(position(&after, end), (13.0, 10.4), 0.25));
    let others = points_at(&sketch, &[(5.0, 8.0), (25.0, 14.0), (10.0, 25.0)]);
    assert!(still(&sketch, &after, &others));
    assert!(holds(&after));
}

#[test]
fn a_line_end_dragged_carries_a_line_end_on_its_body_and_leaves_both_starts() {
    let sketch = two_lines();
    let [start_a, end_a, start_b, end_b] =
        [(5.0, 8.0), (25.0, 14.0), (10.0, 25.0), (14.0, 32.0)].map(|p| point_at(&sketch, p));
    let on_a = SketchConstraint::PointOnEntity {
        point: end_b,
        entity: line_from(&sketch, (5.0, 8.0), (25.0, 14.0)),
    };
    let attached = dragged(&sketch, (14.0, 32.0), (13.0, 10.4));
    assert!(naming(&attached, end_b).contains(&on_a));
    let after = dragged(&attached, (25.0, 14.0), (25.0, 20.0));
    assert!(near(position(&after, end_a), (25.0, 20.0), 0.3));
    assert!(naming(&after, end_b).contains(&on_a));
    assert!(holds(&after));
    assert!(!still(&attached, &after, &[end_b]));
    assert!(still(&attached, &after, &[start_a, start_b]));
}

#[test]
fn a_line_end_dragged_onto_a_free_circle_rim_stores_point_on_curve_and_leaves_the_circle() {
    let sketch = draw(&[
        (SketchTool::Circle, &[(30.0, 12.0), (34.0, 12.0)]),
        (SketchTool::Line, &[(42.0, 28.0), (45.0, 22.0)]),
    ]);
    let [center, start, end] =
        [(30.0, 12.0), (42.0, 28.0), (45.0, 22.0)].map(|p| point_at(&sketch, p));
    let (circle, radius) = circle_around(&sketch, center);
    let after = dragged(&sketch, (45.0, 22.0), (33.46, 14.0));
    assert!(stored_automatic(
        &after,
        &SketchConstraint::PointOnEntity {
            point: end,
            entity: circle
        }
    ));
    assert!((position(&after, end).distance(position(&after, center)) - 4.0).abs() < 0.05);
    assert!(still(&sketch, &after, &[center, start]));
    assert!((circle_around(&after, center).1 - radius).abs() < 0.01);
}

#[test]
fn a_slot_circle_dragged_carries_the_line_on_its_rim_and_leaves_the_other_circle() {
    let sketch = draw(&[
        (SketchTool::Circle, &[(10.0, 10.0), (14.0, 10.0)]),
        (SketchTool::Circle, &[(30.0, 10.0), (34.0, 10.0)]),
        (SketchTool::Line, &[(10.0, 14.0), (30.0, 14.0)]),
    ]);
    let [a, b, on_a, on_b] =
        [(10.0, 10.0), (30.0, 10.0), (10.0, 14.0), (30.0, 14.0)].map(|p| point_at(&sketch, p));
    let after = dragged(&sketch, (30.0, 10.0), (32.0, 4.0));
    assert!(near(position(&after, b), (32.0, 4.0), 0.3));
    assert!(still(&sketch, &after, &[a]));
    for (center, end) in [(a, on_a), (b, on_b)] {
        let radius = circle_around(&after, center).1;
        assert!((radius - 4.0).abs() < 0.01, "{radius}");
        let off = position(&after, end).distance(position(&after, center)) - radius;
        assert!(off.abs() < 0.05, "{off}");
    }
    assert!(holds(&after));
}

/// Line A from (5, 10) to (25, 14) mm and line B from its end to `end`, drawn with the Line tool.
fn corner_to(end: (f64, f64)) -> Sketch {
    draw(&[
        (SketchTool::Line, &[(5.0, 10.0), (25.0, 14.0)]),
        (SketchTool::Line, &[(25.0, 14.0), end]),
    ])
}

fn any_automatic(sketch: &Sketch, kind: fn(&SketchConstraint) -> bool) -> bool {
    sketch
        .constraints
        .iter()
        .any(|(i, c)| kind(c) && sketch.is_automatic(*i))
}

fn is_perpendicular(c: &SketchConstraint) -> bool {
    matches!(c, SketchConstraint::Perpendicular { .. })
}

fn is_parallel(c: &SketchConstraint) -> bool {
    matches!(c, SketchConstraint::Parallel { .. })
}

#[test]
fn a_line_end_dragged_square_to_the_line_it_starts_on_stores_perpendicular() {
    let sketch = corner_to((30.0, 30.0));
    let a = points_at(&sketch, &[(5.0, 10.0), (25.0, 14.0)]);
    let end = point_at(&sketch, (30.0, 30.0));
    let after = dragged(&sketch, (30.0, 30.0), (22.06, 28.71));
    assert!(
        any_automatic(&after, is_perpendicular),
        "{:?}",
        after.constraints
    );
    assert!(near(position(&after, end), (22.06, 28.71), 0.5));
    assert!(still(&sketch, &after, &a));
    assert!(holds(&after));
}

#[test]
fn a_line_end_dragged_along_the_line_it_starts_on_stores_parallel() {
    let sketch = corner_to((35.0, 24.0));
    let a = points_at(&sketch, &[(5.0, 10.0), (25.0, 14.0)]);
    let end = point_at(&sketch, (35.0, 24.0));
    let after = dragged(&sketch, (35.0, 24.0), (40.0, 17.0));
    assert!(
        any_automatic(&after, is_parallel),
        "{:?}",
        after.constraints
    );
    assert!(near(position(&after, end), (40.0, 17.0), 0.5));
    assert!(still(&sketch, &after, &a));
    assert!(holds(&after));
}

#[test]
fn an_automatic_parallel_pulled_sideways_breaks_and_leaves_the_other_line_still() {
    let sketch = corner_to((40.0, 17.0));
    assert!(
        any_automatic(&sketch, is_parallel),
        "{:?}",
        sketch.constraints
    );
    let a = points_at(&sketch, &[(5.0, 10.0), (25.0, 14.0)]);
    let end = point_at(&sketch, (40.0, 17.0));
    let after = dragged(&sketch, (40.0, 17.0), (40.0, 26.0));
    assert!(near(position(&after, end), (40.0, 26.0), 0.3));
    assert!(still(&sketch, &after, &a));
    assert!(!after.constraints.iter().any(|(_, c)| is_parallel(c)));
}

#[test]
fn a_rectangle_corner_pulled_off_the_origin_lets_go_of_it_and_keeps_the_opposite_corner() {
    let sketch = draw(&[(SketchTool::Rectangle, &[(0.0, 0.0), (30.0, 20.0)])]);
    let [corner, opposite] = [(0.0, 0.0), (30.0, 20.0)].map(|p| point_at(&sketch, p));
    assert!(sketch
        .constraints
        .iter()
        .any(|(i, c)| c.refs().contains(&ORIGIN) && sketch.is_automatic(*i)));
    let after = dragged(&sketch, (0.0, 0.0), (-5.0, -4.0));
    assert!(near(position(&after, corner), (-5.0, -4.0), 0.3));
    assert!(still(&sketch, &after, &[opposite]));
    assert_eq!(naming(&after, ORIGIN), []);
    assert!(holds(&after));
}

#[test]
fn a_center_dragged_onto_an_edge_away_from_its_midpoint_stores_only_point_on_curve() {
    let (attached, edge) = circle_on_left_edge((20.0, 19.0));
    let center = point_at(&attached, (20.0, 19.0));
    assert_eq!(
        naming(&attached, center),
        [SketchConstraint::PointOnEntity {
            point: center,
            entity: edge
        }]
    );
    assert!(near(position(&attached, center), (20.0, 19.0), 0.25));
    for corner in SQUARE {
        assert!(near(
            position(&attached, point_at(&attached, corner)),
            corner,
            0.1
        ));
    }
}

#[test]
fn a_center_pulled_off_an_edge_lets_go_of_it_and_leaves_the_square() {
    let (attached, edge) = circle_on_left_edge((20.0, 19.0));
    let center = point_at(&attached, (20.0, 19.0));
    let on_edge = SketchConstraint::PointOnEntity {
        point: center,
        entity: edge,
    };
    assert!(naming(&attached, center).contains(&on_edge));
    let after = dragged(&attached, (20.0, 19.0), (4.0, 19.0));
    assert!(near(position(&after, center), (4.0, 19.0), 0.3));
    assert!(still(&attached, &after, &points_at(&attached, &SQUARE)));
    assert_eq!(naming(&after, center), []);
}

#[test]
fn a_center_slid_along_its_edge_keeps_the_attachment_through_the_release() {
    let (attached, edge) = circle_on_left_edge((20.0, 19.0));
    let center = point_at(&attached, (20.0, 19.0));
    let on_edge = SketchConstraint::PointOnEntity {
        point: center,
        entity: edge,
    };
    assert!(naming(&attached, center).contains(&on_edge));
    let after = dragged(&attached, (20.0, 19.0), (20.0, 26.0));
    assert!(near(position(&after, center), (20.0, 26.0), 0.3));
    assert!(naming(&after, center).contains(&on_edge));
    assert!(still(&attached, &after, &points_at(&attached, &SQUARE)));
}

#[test]
fn a_square_corner_dragged_carries_the_chain_on_its_edge_and_keeps_its_attachments() {
    let (attached, edge) = circle_on_left_edge((20.0, 19.0));
    let sketch = draw_on(
        attached,
        &[(SketchTool::Line, &[(8.0, 12.0), (17.0, 19.0)])],
    );
    let [bottom, top, center, end] =
        [(20.0, 15.0), (20.0, 30.0), (20.0, 19.0), (17.0, 19.0)].map(|p| point_at(&sketch, p));
    let (circle, radius) = circle_around(&sketch, center);
    let attachments = [
        SketchConstraint::PointOnEntity {
            point: center,
            entity: edge,
        },
        SketchConstraint::PointOnEntity {
            point: end,
            entity: circle,
        },
    ];
    let after = dragged(&sketch, (20.0, 30.0), (24.0, 33.0));
    assert!(near(position(&after, top), (24.0, 33.0), 0.3));
    let (b, t, c) = (
        position(&after, bottom),
        position(&after, top),
        position(&after, center),
    );
    let edge_x = (b.x + t.x) / 2.0;
    assert!(
        (c.x - edge_x).abs() < 0.1 && (edge_x - 24.0).abs() < 0.3,
        "{c:?}"
    );
    assert!(b.y - 0.1 <= c.y && c.y <= t.y + 0.1, "{c:?}");
    assert!((circle_around(&after, center).1 - radius).abs() < 0.01);
    assert!((position(&after, end).distance(c) - radius).abs() < 0.05);
    for attachment in &attachments {
        assert!(
            after.constraints.iter().any(|(_, c)| c == attachment),
            "{:?}",
            after.constraints
        );
    }
    assert!(holds(&after));
}

#[test]
fn a_line_end_pulled_off_a_free_lines_body_lets_go_of_it_and_leaves_the_line() {
    let sketch = two_lines();
    let others = points_at(&sketch, &[(5.0, 8.0), (25.0, 14.0), (10.0, 25.0)]);
    let end = point_at(&sketch, (14.0, 32.0));
    let attached = dragged(&sketch, (14.0, 32.0), (13.0, 10.4));
    assert!(!naming(&attached, end).is_empty());
    let after = dragged(&attached, (13.0, 10.4), (4.0, 22.0));
    assert!(near(position(&after, end), (4.0, 22.0), 0.3));
    assert!(still(&attached, &after, &others));
    assert_eq!(naming(&after, end), []);
}

#[test]
fn an_automatic_perpendicular_drawn_and_pulled_sideways_is_gone_after_the_release() {
    let sketch = corner_to((22.06, 28.71));
    assert!(
        any_automatic(&sketch, is_perpendicular),
        "{:?}",
        sketch.constraints
    );
    let a = points_at(&sketch, &[(5.0, 10.0), (25.0, 14.0)]);
    let end = point_at(&sketch, (22.06, 28.71));
    let after = dragged(&sketch, (22.06, 28.71), (18.0, 26.0));
    assert!(near(position(&after, end), (18.0, 26.0), 0.3));
    assert!(still(&sketch, &after, &a));
    assert!(!after.constraints.iter().any(|(_, c)| is_perpendicular(c)));
}

#[test]
fn a_drawn_bracket_corner_dragged_moves_alone_and_its_stored_constraints_still_hold() {
    let corners = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 8.0),
        (8.0, 8.0),
        (8.0, 30.0),
        (0.0, 30.0),
    ];
    let sketch = draw(&[(
        SketchTool::Line,
        &[corners.as_slice(), &corners[..1]].concat(),
    )]);
    let points = points_at(&sketch, &corners);
    let after = dragged(&sketch, (40.0, 8.0), (42.0, 6.0));
    assert!(near(position(&after, points[2]), (42.0, 6.0), 0.25));
    let others: Vec<Uuid> = [0, 1, 3, 4, 5].map(|i| points[i]).to_vec();
    assert!(still(&sketch, &after, &others));
    assert!(holds(&after), "{:?}", after.constraints);
}

#[test]
fn an_end_of_a_fixed_line_never_drags() {
    let mut sketch = line_and_point();
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(60),
        constraint: SketchConstraint::Fix { geometry: id(11) },
    });
    let mut drag = PointDrag::new(id(2));
    let cursor = Cursor {
        pos: Point2D::new(1.4, 0.9),
        px_per_world: PX_PER_WORLD,
    };
    assert_eq!(drag.update(&sketch, cursor, now(0)), None);
}
