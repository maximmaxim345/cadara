use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint, ORIGIN, X_AXIS,
    Y_AXIS,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::sketch_mode::{draw_snap, tool_click, Snap, ToolState};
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

/// Draws a line from `from` to where `cursor` snaps, returning its changes.
fn draw_line(sketch: &Sketch, from: Snap, cursor: Point2D) -> Vec<SketchChange> {
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, from.clone(), sketch);
    let end = draw_snap(sketch, cursor, PX_PER_WORLD, Some(&from));
    tool_click(SketchTool::Line, &mut state, end, sketch).changes
}

#[test]
fn a_line_leaving_a_line_nearly_square_snaps_perpendicular() {
    let sketch = diagonal();
    let corner = Snap::Point(Uuid::from_u128(2), Point2D::new(1.0, 1.0));
    // Two degrees off the perpendicular (1, -1).
    let angle = (-45.0f64 + 2.0).to_radians();
    let cursor = Point2D::new(
        2.0f64.mul_add(angle.cos(), 1.0),
        2.0f64.mul_add(angle.sin(), 1.0),
    );
    let Snap::Free(end) = draw_snap(&sketch, cursor, PX_PER_WORLD, Some(&corner)) else {
        panic!("a free end expected");
    };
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
fn a_click_near_the_middle_of_a_line_lands_on_its_midpoint() {
    let sketch = diagonal();
    let snap = draw_snap(&sketch, Point2D::new(0.53, 0.48), PX_PER_WORLD, None);
    assert_eq!(
        snap,
        Snap::Midpoint(Uuid::from_u128(11), Point2D::new(0.5, 0.5))
    );
    let added = constraints(&draw_line(&sketch, snap, Point2D::new(3.0, 0.7)));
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
    let start = draw_snap(&sketch, Point2D::new(0.03, -0.02), PX_PER_WORLD, None);
    assert_eq!(start, Snap::Point(ORIGIN, Point2D::default()));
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
    let corner = Snap::Point(Uuid::from_u128(2), Point2D::new(1.0, 1.0));
    let mut state = ToolState::default();
    // A quarter circle around (2, 0) continuing the line's direction at (1, 1).
    let _ = tool_click(SketchTool::Arc, &mut state, corner, &sketch);
    let _ = tool_click(
        SketchTool::Arc,
        &mut state,
        Snap::Free(Point2D::new(3.0, 1.0)),
        &sketch,
    );
    let changes = tool_click(
        SketchTool::Arc,
        &mut state,
        Snap::Free(Point2D::new(2.0, 2.0f64.sqrt())),
        &sketch,
    )
    .changes;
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
fn a_line_continuing_along_the_x_axis_is_not_also_horizontal() {
    let mut sketch = Sketch::default();
    let origin = draw_snap(&sketch, Point2D::default(), PX_PER_WORLD, None);
    for change in draw_line(&sketch, origin, Point2D::new(2.0, 0.0)) {
        sketch.apply_change(change);
    }
    let (end, pos) = sketch
        .points
        .iter()
        .find(|(_, p)| (p.pos.x - 2.0).abs() < 1e-9)
        .map(|(id, p)| (*id, p.pos))
        .expect("the first line's far end");
    let added = constraints(&draw_line(
        &sketch,
        Snap::Point(end, pos),
        Point2D::new(4.0, 0.03),
    ));
    assert!(
        !added
            .iter()
            .any(|c| matches!(c, SketchConstraint::Horizontal { .. })),
        "{added:?}"
    );
}

#[test]
fn a_line_from_a_point_on_the_origin_down_the_y_axis_is_not_also_vertical() {
    let mut sketch = Sketch::default();
    let start = draw_snap(&sketch, Point2D::new(2.0, 0.0), PX_PER_WORLD, None);
    for change in draw_line(&sketch, start, Point2D::default()) {
        sketch.apply_change(change);
    }
    let (corner, pos) = sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.x.abs() < 1e-9 && p.pos.y.abs() < 1e-9)
        .map(|(id, p)| (*id, p.pos))
        .expect("the first line ends on the origin");
    let added = constraints(&draw_line(
        &sketch,
        Snap::Point(corner, pos),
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
