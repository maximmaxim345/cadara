use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint, ORIGIN, X_AXIS,
    Y_AXIS,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_workspace::viewport::sketch_mode::{tool_click, tool_hover, Cursor, ToolState};
use uuid::Uuid;

/// Pixels per sketch unit, so snap radii are a tenth of a unit.
const PX_PER_WORLD: f64 = 100.0;

/// One line from (0, 0) to (1, 1), its points 1 and 2.
fn diagonal() -> Sketch {
    let point = |id, x, y| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 1.0, 1.0)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        ..Sketch::default()
    }
}

fn constraints(changes: &[SketchChange]) -> Vec<SketchConstraint> {
    changes
        .iter()
        .filter_map(|c| match c {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint.clone()),
            _ => None,
        })
        .collect()
}

fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    }
}

/// Where a Line click at `cursor` lands, after a first click at `from` if given.
fn line_lands(sketch: &Sketch, from: Option<Point2D>, cursor: Point2D) -> Point2D {
    let mut state = ToolState::default();
    if let Some(from) = from {
        let _ = tool_click(SketchTool::Line, &mut state, at(from.x, from.y), sketch);
    }
    tool_hover(SketchTool::Line, &mut state, at(cursor.x, cursor.y), sketch)
}

/// Draws a line from where `from` snaps to where `cursor` snaps, returning its changes.
fn draw_line(sketch: &Sketch, from: Point2D, cursor: Point2D) -> Vec<SketchChange> {
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, at(from.x, from.y), sketch);
    tool_click(SketchTool::Line, &mut state, at(cursor.x, cursor.y), sketch).changes
}

#[test]
fn a_line_leaving_a_line_nearly_square_snaps_perpendicular() {
    let sketch = diagonal();
    let corner = Point2D::new(1.0, 1.0);
    // Two degrees off the perpendicular (1, -1).
    let angle = (-45.0f64 + 2.0).to_radians();
    let cursor = Point2D::new(
        2.0f64.mul_add(angle.cos(), 1.0),
        2.0f64.mul_add(angle.sin(), 1.0),
    );
    let end = line_lands(&sketch, Some(corner), cursor);
    assert!(((end.x - 1.0) + (end.y - 1.0)).abs() < 1e-9, "{end:?}");
    let added = constraints(&draw_line(&sketch, corner, cursor));
    assert!(
        added.iter().any(|c| matches!(
            c,
            SketchConstraint::Perpendicular { b, .. } if *b == Uuid::from_u128(11)
        )),
        "{added:?}"
    );
}

#[test]
fn a_line_leaving_a_line_body_nearly_square_snaps_perpendicular() {
    let sketch = diagonal();
    let start = Point2D::new(0.3, 0.3);
    let angle = (-45.0f64 + 2.0).to_radians();
    let cursor = Point2D::new(
        1.5f64.mul_add(angle.cos(), start.x),
        1.5f64.mul_add(angle.sin(), start.y),
    );
    let added = constraints(&draw_line(&sketch, start, cursor));
    assert!(
        added.iter().any(|c| matches!(
            c,
            SketchConstraint::Perpendicular { b, .. } if *b == Uuid::from_u128(11)
        )),
        "{added:?}"
    );
}

#[test]
fn a_direction_closer_than_an_axis_wins_over_it() {
    let sketch = Sketch::default();
    let added = constraints(&draw_line(
        &sketch,
        Point2D::new(-2.0, 0.07),
        Point2D::new(1.0, 0.05),
    ));
    assert!(
        matches!(added.as_slice(), [SketchConstraint::Horizontal { .. }]),
        "{added:?}"
    );
}

#[test]
fn a_click_near_the_middle_of_a_line_lands_on_its_midpoint() {
    let sketch = diagonal();
    let start = Point2D::new(0.53, 0.48);
    assert_eq!(line_lands(&sketch, None, start), Point2D::new(0.5, 0.5));
    let added = constraints(&draw_line(&sketch, start, Point2D::new(3.0, 0.7)));
    assert!(
        added.iter().any(|c| matches!(
            c,
            SketchConstraint::Midpoint { line, .. } if *line == Uuid::from_u128(11)
        )),
        "{added:?}"
    );
}

#[test]
fn a_line_from_the_origin_along_the_x_axis_is_held_by_the_axis_alone() {
    let sketch = Sketch::default();
    let start = Point2D::new(0.03, -0.02);
    assert_eq!(line_lands(&sketch, None, start), Point2D::default());
    let changes = draw_line(&sketch, start, Point2D::new(2.0, 0.04));
    let added = constraints(&changes);
    assert!(added
        .iter()
        .any(|c| matches!(c, SketchConstraint::Coincident { b, .. } if *b == ORIGIN)));
    assert!(added
        .iter()
        .any(|c| matches!(c, SketchConstraint::PointOnEntity { entity, .. } if *entity == X_AXIS)));
    assert!(
        !added
            .iter()
            .any(|c| matches!(c, SketchConstraint::Horizontal { .. })),
        "{added:?}"
    );
    let mut drawn = sketch;
    for change in changes {
        drawn.apply_change(change);
    }
    assert!(
        drawn.entities.iter().all(|(_, e)| !matches!(
            e,
            SketchEntity::Line { start, .. } if *start == ORIGIN
        )),
        "lines reference stored points only"
    );
}

#[test]
fn an_arc_leaving_a_line_along_it_is_tangent() {
    let sketch = diagonal();
    let mut state = ToolState::default();
    // A quarter circle around (2, 0) continuing the line's direction at (1, 1).
    let _ = tool_click(SketchTool::Arc, &mut state, at(1.0, 1.0), &sketch);
    let _ = tool_click(SketchTool::Arc, &mut state, at(3.0, 1.0), &sketch);
    let changes = tool_click(SketchTool::Arc, &mut state, at(2.0, 2.0f64.sqrt()), &sketch).changes;
    let added = constraints(&changes);
    assert!(
        added.iter().any(|c| matches!(
            c,
            SketchConstraint::Tangent { a, .. } if *a == Uuid::from_u128(11)
        )),
        "{added:?}"
    );
}

#[test]
fn an_arc_ending_along_a_line_is_tangent() {
    let sketch = diagonal();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Arc, &mut state, at(3.0, 1.0), &sketch);
    let _ = tool_click(SketchTool::Arc, &mut state, at(1.0, 1.0), &sketch);
    let changes = tool_click(SketchTool::Arc, &mut state, at(2.0, 2.0f64.sqrt()), &sketch).changes;
    let added = constraints(&changes);
    assert!(
        added.iter().any(|c| matches!(
            c,
            SketchConstraint::Tangent { a, .. } if *a == Uuid::from_u128(11)
        )),
        "{added:?}"
    );
}

#[test]
fn a_circle_whose_rim_lands_on_a_line_end_passes_through_it() {
    let sketch = diagonal();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Circle, &mut state, at(2.0, 0.5), &sketch);
    let added =
        constraints(&tool_click(SketchTool::Circle, &mut state, at(1.03, 0.98), &sketch).changes);
    assert!(
        matches!(
            added.as_slice(),
            [SketchConstraint::PointOnEntity { point, .. }] if *point == Uuid::from_u128(2)
        ),
        "{added:?}"
    );
}

#[test]
fn a_line_continuing_along_the_x_axis_is_not_also_horizontal() {
    let mut sketch = Sketch::default();
    for change in draw_line(&sketch, Point2D::default(), Point2D::new(2.0, 0.0)) {
        sketch.apply_change(change);
    }
    for n in 0..40 {
        let k = f64::from(n);
        let cursor = Point2D::new(k.mul_add(0.0731, 2.3), (k * 0.37).sin() * 0.045);
        let added = constraints(&draw_line(&sketch, Point2D::new(2.0, 0.0), cursor));
        assert!(
            !added
                .iter()
                .any(|c| matches!(c, SketchConstraint::Horizontal { .. })),
            "{cursor:?} {added:?}"
        );
    }
}

#[test]
fn a_line_from_a_point_on_the_origin_down_the_y_axis_is_not_also_vertical() {
    let mut sketch = Sketch::default();
    for change in draw_line(&sketch, Point2D::new(2.0, 0.0), Point2D::default()) {
        sketch.apply_change(change);
    }
    let added = constraints(&draw_line(
        &sketch,
        Point2D::default(),
        Point2D::new(0.03, -3.0),
    ));
    assert!(
        added.iter().any(
            |c| matches!(c, SketchConstraint::PointOnEntity { entity, .. } if *entity == Y_AXIS)
        ),
        "{added:?}"
    );
    assert!(
        !added
            .iter()
            .any(|c| matches!(c, SketchConstraint::Vertical { .. })),
        "{added:?}"
    );
}

fn kind(constraint: &SketchConstraint) -> ConstraintKind {
    match constraint {
        SketchConstraint::Coincident { .. } | SketchConstraint::PointOnEntity { .. } => {
            ConstraintKind::Coincident
        }
        SketchConstraint::Midpoint { .. } => ConstraintKind::Midpoint,
        SketchConstraint::Horizontal { .. } => ConstraintKind::Horizontal,
        SketchConstraint::Vertical { .. } => ConstraintKind::Vertical,
        SketchConstraint::Parallel { .. } => ConstraintKind::Parallel,
        SketchConstraint::Perpendicular { .. } => ConstraintKind::Perpendicular,
        SketchConstraint::Tangent { .. } => ConstraintKind::Tangent,
        other => panic!("not inferred: {other:?}"),
    }
}

/// Clicks `clicks` with `tool`, hovering before the last, and returns the
/// hover's glyph kinds and the kinds of the constraints the last click inferred.
fn hover_and_click(
    tool: SketchTool,
    sketch: &Sketch,
    clicks: &[Point2D],
) -> (Vec<ConstraintKind>, Vec<ConstraintKind>) {
    let mut state = ToolState::default();
    let (last, before) = clicks.split_last().expect("one click at least");
    for click in before {
        let _ = tool_click(tool, &mut state, at(click.x, click.y), sketch);
    }
    let _ = tool_hover(tool, &mut state, at(last.x, last.y), sketch);
    let hints = state.hints.iter().map(kind).collect();
    let out = tool_click(tool, &mut state, at(last.x, last.y), sketch);
    let committed = out
        .changes
        .iter()
        .filter_map(|c| match c {
            SketchChange::AddConstraint { id, constraint }
                if out.inferred.iter().any(|(i, _)| i == id) =>
            {
                Some(kind(constraint))
            }
            _ => None,
        })
        .collect();
    (hints, committed)
}

#[test]
fn hover_shows_exactly_the_constraints_the_click_infers() {
    let cases = [
        (
            SketchTool::Line,
            Sketch::default(),
            vec![Point2D::new(2.0, 0.5), Point2D::new(0.02, 0.03)],
        ),
        (
            SketchTool::Line,
            Sketch::default(),
            vec![Point2D::new(1.0, 0.5), Point2D::new(3.0, 0.53)],
        ),
        (
            SketchTool::Arc,
            diagonal(),
            vec![
                Point2D::new(1.0, 1.0),
                Point2D::new(3.0, 1.0),
                Point2D::new(2.0, 2.0f64.sqrt()),
            ],
        ),
    ];
    for (tool, sketch, clicks) in cases {
        let (hints, committed) = hover_and_click(tool, &sketch, &clicks);
        assert!(!hints.is_empty(), "{tool:?} {clicks:?}");
        assert_eq!(hints, committed, "{tool:?} {clicks:?}");
    }
}

#[test]
fn a_line_between_fixed_points_slightly_off_level_is_not_horizontal() {
    let fixed = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: true,
    };
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), fixed(1.0, 1.0)),
            (Uuid::from_u128(2), fixed(3.0, 1.05)),
        ],
        ..Sketch::default()
    };
    let (hints, committed) = hover_and_click(
        SketchTool::Line,
        &sketch,
        &[Point2D::new(1.0, 1.0), Point2D::new(3.0, 1.05)],
    );
    assert_eq!(hints, vec![ConstraintKind::Coincident]);
    assert_eq!(
        committed,
        vec![ConstraintKind::Coincident, ConstraintKind::Coincident]
    );
}

#[test]
fn a_circle_centered_on_the_origin_next_to_a_point_on_the_axis_is_coincident_with_it() {
    let mut sketch = diagonal();
    sketch.points[0].1.pos = Point2D::new(0.08, 0.0);
    sketch.constraints.push((
        Uuid::from_u128(21),
        SketchConstraint::PointOnEntity {
            point: Uuid::from_u128(1),
            entity: X_AXIS,
        },
    ));
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Circle, &mut state, at(0.01, 0.0), &sketch);
    let added =
        constraints(&tool_click(SketchTool::Circle, &mut state, at(1.2, 1.3), &sketch).changes);
    assert!(
        matches!(added.as_slice(), [SketchConstraint::Coincident { b, .. }] if *b == ORIGIN),
        "{added:?}"
    );
}

#[test]
fn a_dragged_end_follows_the_cursor_off_its_own_point_and_line() {
    use modeling_workspace::viewport::inference::{drag_inference, Classified, ModelSnaps};
    let sketch = diagonal();
    let mut classified = Classified::default();
    for cursor in [Point2D::new(1.05, 1.02), Point2D::new(0.7, 0.72)] {
        let inference = drag_inference(
            &sketch,
            Uuid::from_u128(2),
            at(cursor.x, cursor.y),
            &[],
            &[],
            &ModelSnaps::default(),
            &mut classified,
        );
        assert_eq!(inference.pos, cursor);
        assert!(inference.constraints.is_empty(), "{inference:?}");
    }
}

#[test]
fn a_dragged_point_never_snaps_to_its_own_pattern_copy() {
    use modeling_module::operation::sketch_pattern::{mixed_copy_id, PatternKind, SketchPattern};
    use modeling_workspace::viewport::inference::{drag_inference, Classified, ModelSnaps};
    let mut sketch = diagonal();
    sketch.points[0].1.pos = Point2D::new(0.1, 0.5);
    sketch.apply_change(SketchChange::SetPattern {
        id: Uuid::from_u128(30),
        pattern: SketchPattern::new(
            vec![Uuid::from_u128(11)],
            PatternKind::Mirror { axis: Y_AXIS },
        ),
    });
    let copy = mixed_copy_id(Uuid::from_u128(30), Uuid::from_u128(1), 1);
    let mut classified = Classified::default();
    for (dragged, x) in [(Uuid::from_u128(1), -0.1), (copy, 0.1)] {
        let inference = drag_inference(
            &sketch,
            dragged,
            at(x, 0.5),
            &[],
            &[],
            &ModelSnaps::default(),
            &mut classified,
        );
        assert_eq!(inference.pos, Point2D::new(x, 0.5), "{dragged}");
        assert!(inference.constraints.is_empty(), "{inference:?}");
    }
}

#[test]
fn a_drag_refused_by_the_nearest_point_snaps_to_the_next_one() {
    use modeling_workspace::viewport::inference::{drag_inference, Classified, ModelSnaps};
    let point = |id, x, y, fixed| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed,
            },
        )
    };
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 1.0, true),
            point(2, 1.0, 1.0, false),
            point(3, 2.0, 1.04, true),
            point(4, 2.07, 1.0, false),
        ],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        constraints: vec![(
            Uuid::from_u128(21),
            SketchConstraint::Horizontal {
                line: Uuid::from_u128(11),
            },
        )],
        ..Sketch::default()
    };
    let inference = drag_inference(
        &sketch,
        Uuid::from_u128(2),
        at(2.0, 1.03),
        &[],
        &[],
        &ModelSnaps::default(),
        &mut Classified::default(),
    );
    assert_eq!(inference.pos, Point2D::new(2.07, 1.0), "{inference:?}");
}

/// The constraints of `changes` marked automatic.
fn automatic(changes: &[SketchChange]) -> Vec<SketchConstraint> {
    let mut sketch = Sketch::default();
    for change in changes {
        sketch.apply_change(change.clone());
    }
    sketch
        .constraints
        .iter()
        .filter(|(id, _)| sketch.is_automatic(*id))
        .map(|(_, c)| c.clone())
        .collect()
}

#[test]
fn a_line_drawn_from_the_origin_holds_it_automatically() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, at(0.01, 0.0), &sketch);
    let changes = tool_click(SketchTool::Line, &mut state, at(1.0, 0.5), &sketch).changes;
    assert!(
        matches!(automatic(&changes).as_slice(), [SketchConstraint::Coincident { b, .. }] if *b == ORIGIN),
        "{changes:?}"
    );
}

#[test]
fn a_rectangle_holds_its_sides_by_user_constraints() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Rectangle, &mut state, at(0.5, 0.5), &sketch);
    let changes = tool_click(SketchTool::Rectangle, &mut state, at(1.5, 1.2), &sketch).changes;
    assert_eq!(constraints(&changes).len(), 4);
    assert!(automatic(&changes).is_empty(), "{changes:?}");
}

#[test]
fn a_circle_drawn_through_a_point_is_the_side_that_snapped() {
    let mut sketch = diagonal();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Circle, &mut state, at(2.0, 0.5), &sketch);
    for change in tool_click(SketchTool::Circle, &mut state, at(1.03, 0.98), &sketch).changes {
        sketch.apply_change(change);
    }
    let circle = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Circle { .. }))
        .map(|(id, _)| *id);
    let (on, _) = sketch
        .constraints
        .last()
        .expect("the rim passes through the point");
    assert_eq!(sketch.snapped(*on), circle);
}

#[test]
fn a_free_line_lands_at_the_cursor_and_infers_nothing() {
    let sketch = diagonal();
    let mut state = ToolState::default();
    state.free = true;
    let _ = tool_click(SketchTool::Line, &mut state, at(1.02, 0.99), &sketch);
    let changes = tool_click(SketchTool::Line, &mut state, at(2.0, 1.01), &sketch).changes;
    assert!(constraints(&changes).is_empty(), "{changes:?}");
    assert_eq!(
        changes
            .iter()
            .filter(|c| matches!(c, SketchChange::AddPoint { .. }))
            .count(),
        2
    );
}

#[test]
fn a_dragged_center_never_snaps_onto_a_point_on_its_own_rim() {
    use modeling_workspace::viewport::inference::{drag_inference, Classified, ModelSnaps};
    let point = |id, x, y| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let sketch = Sketch {
        points: vec![point(1, 1.0, 1.0), point(2, 1.2, 1.0)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius: 0.2,
            },
        )],
        constraints: vec![(
            Uuid::from_u128(21),
            SketchConstraint::PointOnEntity {
                point: Uuid::from_u128(2),
                entity: Uuid::from_u128(11),
            },
        )],
        ..Sketch::default()
    };
    let inference = drag_inference(
        &sketch,
        Uuid::from_u128(1),
        at(1.17, 1.02),
        &[],
        &[],
        &ModelSnaps::default(),
        &mut Classified::default(),
    );
    assert!(inference.constraints.is_empty(), "{inference:?}");
}

#[test]
fn a_circle_on_the_origin_takes_a_rim_closer_than_the_point_snap() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Circle, &mut state, at(0.0, 0.0), &sketch);
    let changes = tool_click(SketchTool::Circle, &mut state, at(0.06, 0.0), &sketch).changes;
    assert!(
        changes.iter().any(|change| matches!(
            change,
            SketchChange::AddEntity { entity: SketchEntity::Circle { radius, .. }, .. }
                if (radius - 0.06).abs() < 1e-9
        )),
        "{changes:?}"
    );
}
