//! How far off level or upright a line drawn by hand still snaps Horizontal or Vertical.

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::sketch_mode::{tool_click, tool_hover, Cursor, ToolState};
use uuid::Uuid;

/// Where the lines start, far from the axes and the mirror images in them.
const START: Point2D = Point2D {
    x: 1000.0,
    y: 700.0,
};

/// A cursor on a view that shows one unit per pixel.
const fn at(pos: Point2D) -> Cursor {
    Cursor {
        pos,
        px_per_world: 1.0,
    }
}

/// `length` pixels from `from`, `degrees` off the X direction.
fn toward(from: Point2D, length: f64, degrees: f64) -> Point2D {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Point2D::new(length.mul_add(cos, from.x), length.mul_add(sin, from.y))
}

fn pen(touch: bool) -> ToolState {
    let mut state = ToolState::default();
    state.touch = touch;
    state
}

fn store(sketch: &mut Sketch, changes: &[SketchChange]) {
    for change in changes {
        sketch.apply_change(change.clone());
    }
}

/// The directions the click adds, which the signs before it already show.
fn directions(state: &mut ToolState, cursor: Point2D, sketch: &Sketch) -> Vec<SketchConstraint> {
    tool_hover(SketchTool::Line, state, at(cursor), sketch);
    let shown = of_lines(&state.hints);
    let added: Vec<SketchConstraint> = tool_click(SketchTool::Line, state, at(cursor), sketch)
        .changes
        .into_iter()
        .filter_map(|change| match change {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint),
            _ => None,
        })
        .collect();
    let added = of_lines(&added);
    assert_eq!(shown, added);
    added
}

fn of_lines(constraints: &[SketchConstraint]) -> Vec<SketchConstraint> {
    constraints
        .iter()
        .filter(|c| {
            matches!(
                c,
                SketchConstraint::Horizontal { .. }
                    | SketchConstraint::Vertical { .. }
                    | SketchConstraint::Parallel { .. }
                    | SketchConstraint::Perpendicular { .. }
            )
        })
        .cloned()
        .collect()
}

/// The directions a line of `length` pixels at `degrees` takes on an empty sketch.
fn line(touch: bool, length: f64, degrees: f64) -> Vec<SketchConstraint> {
    let sketch = Sketch::default();
    let mut state = pen(touch);
    let _ = tool_click(SketchTool::Line, &mut state, at(START), &sketch);
    directions(&mut state, toward(START, length, degrees), &sketch)
}

fn is_level(directions: &[SketchConstraint]) -> bool {
    matches!(directions, [SketchConstraint::Horizontal { .. }])
}

#[test]
fn a_long_line_snaps_level_within_three_degrees_and_five_with_a_finger() {
    for (touch, reach) in [(false, 3.0), (true, 5.0)] {
        for off in [reach - 0.1, 0.1 - reach] {
            assert!(is_level(&line(touch, 300.0, off)), "{touch} {off}");
            assert!(
                matches!(
                    line(touch, 300.0, 90.0 + off).as_slice(),
                    [SketchConstraint::Vertical { .. }]
                ),
                "{touch} {off}"
            );
        }
        for off in [reach + 0.1, 90.0 - reach - 0.1] {
            assert_eq!(line(touch, 300.0, off), [], "{touch} {off}");
        }
    }
}

#[test]
fn a_short_line_snaps_level_within_six_pixels_up_to_ten_degrees() {
    for touch in [false, true] {
        // 50 px long, 5.9 and 6.2 px off.
        assert!(is_level(&line(touch, 50.0, 6.8)), "{touch}");
        assert_eq!(line(touch, 50.0, 7.1), [], "{touch}");
        assert!(is_level(&line(touch, 20.0, 9.9)), "{touch}");
        assert_eq!(line(touch, 20.0, 10.1), [], "{touch}");
    }
}

#[test]
fn a_line_with_a_typed_length_snaps_level_as_far_and_keeps_its_length() {
    let sketch = Sketch::default();
    let mut state = pen(true);
    let _ = tool_click(SketchTool::Line, &mut state, at(START), &sketch);
    state.typed[0] = Some(200.0);
    assert!(is_level(&directions(
        &mut state,
        toward(START, 80.0, 4.5),
        &sketch
    )));
    let end = state.pending[0].pos;
    assert!((end.x - 1200.0).abs() < 1e-9 && (end.y - 700.0).abs() < 1e-9);
}

#[test]
fn a_line_drawn_without_snapping_never_snaps_level() {
    let sketch = Sketch::default();
    let mut state = pen(true);
    state.free = true;
    let _ = tool_click(SketchTool::Line, &mut state, at(START), &sketch);
    assert_eq!(
        directions(&mut state, toward(START, 50.0, 2.0), &sketch),
        []
    );
}

#[test]
fn four_lines_drawn_by_hand_close_to_a_level_and_upright_rectangle() {
    let mut sketch = Sketch::default();
    let mut state = pen(false);
    // Every corner up to 5 px off, sides of 60 px.
    let mut kinds = vec![];
    for corner in [
        (0.0, 0.0),
        (60.0, 5.0),
        (56.0, 62.0),
        (4.0, 58.0),
        (3.0, 2.0),
    ] {
        let corner = Point2D::new(START.x + corner.0, START.y + corner.1);
        let output = tool_click(SketchTool::Line, &mut state, at(corner), &sketch);
        store(&mut sketch, &output.changes);
    }
    for (_, constraint) in &sketch.constraints {
        kinds.push(match constraint {
            SketchConstraint::Horizontal { .. } => 'h',
            SketchConstraint::Vertical { .. } => 'v',
            _ => '?',
        });
    }
    assert_eq!(kinds, ['h', 'v', 'h', 'v']);
    assert!(state.pending.is_empty(), "the last click closes the loop");
}

/// Two loose lines whose near ends lie 100 px apart, 4 px off level.
fn two_loose_lines() -> Sketch {
    let point = |id, x, y| {
        let pos = Point2D::new(START.x + x, START.y + y);
        (Uuid::from_u128(id), SketchPoint { pos, fixed: false })
    };
    let entity = |id, start, end| {
        let (start, end) = (Uuid::from_u128(start), Uuid::from_u128(end));
        (Uuid::from_u128(id), SketchEntity::Line { start, end })
    };
    Sketch {
        points: vec![
            point(1, 0.0, 0.0),
            point(2, -80.0, 90.0),
            point(3, 60.0, 5.0),
            point(4, 150.0, 90.0),
        ],
        entities: vec![entity(11, 1, 2), entity(12, 3, 4)],
        ..Sketch::default()
    }
}

#[test]
fn a_line_joining_two_corners_of_other_curves_leaves_them_where_they_are() {
    let sketch = two_loose_lines();
    let mut state = pen(true);
    let _ = tool_click(SketchTool::Line, &mut state, at(START), &sketch);
    let end = Point2D::new(START.x + 60.0, START.y + 5.0);
    assert_eq!(directions(&mut state, end, &sketch), []);
}

#[test]
fn a_line_nearly_square_to_the_one_before_it_stays_square_to_it() {
    let mut sketch = Sketch::default();
    let mut state = pen(true);
    let corner = toward(START, 200.0, 5.5);
    for click in [START, corner] {
        let output = tool_click(SketchTool::Line, &mut state, at(click), &sketch);
        store(&mut sketch, &output.changes);
    }
    // 4.5 degrees off upright and 1 degree off square to the first line.
    let square = directions(&mut state, toward(corner, 25.0, 94.5), &sketch);
    assert!(
        matches!(square.as_slice(), [SketchConstraint::Perpendicular { .. }]),
        "{square:?}"
    );
}

/// An arc of radius 100 ending at `START`, where it runs `degrees` off the X direction.
fn arc_ending_at_start(degrees: f64) -> Sketch {
    let center = toward(START, 100.0, degrees + 90.0);
    let begin = toward(center, 100.0, degrees - 150.0);
    let [start, end, middle] = [1, 2, 3].map(Uuid::from_u128);
    let point = |id, pos| (id, SketchPoint { pos, fixed: false });
    Sketch {
        points: vec![
            point(start, begin),
            point(end, START),
            point(middle, center),
        ],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Arc {
                center: middle,
                start,
                end,
            },
        )],
        ..Sketch::default()
    }
}

#[test]
fn a_line_going_on_along_an_arc_keeps_its_angle() {
    // An arc drawn by hand never ends exactly level.
    for (arc, drawn, level) in [
        (6.0, 4.5, false),
        (0.01, 4.5, true),
        (2.0, 4.5, true),
        (40.0, 4.5, true),
    ] {
        let sketch = arc_ending_at_start(arc);
        let mut state = pen(true);
        let _ = tool_click(SketchTool::Line, &mut state, at(START), &sketch);
        let added = directions(&mut state, toward(START, 200.0, drawn), &sketch);
        assert_eq!(is_level(&added), level, "arc at {arc}: {added:?}");
    }
}

/// A circle of `radius` with its center `right` and `up` from `START`.
fn circle(radius: f64, right: f64, up: f64) -> Sketch {
    let center = Point2D::new(START.x + right, START.y + up);
    Sketch {
        points: vec![(
            Uuid::from_u128(1),
            SketchPoint {
                pos: center,
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius,
            },
        )],
        ..Sketch::default()
    }
}

/// The constraints a line from `START` to `cursor` takes on `sketch`, and where it ends.
fn drawn_onto(sketch: &Sketch, touch: bool, cursor: Point2D) -> (Vec<SketchConstraint>, Point2D) {
    let mut state = pen(touch);
    let _ = tool_click(SketchTool::Line, &mut state, at(START), sketch);
    let end = tool_hover(SketchTool::Line, &mut state, at(cursor), sketch);
    (state.hints, end)
}

#[test]
fn a_level_line_stays_level_when_its_end_reaches_a_circle() {
    // Past 3 degrees: 5 px off on 60 px with the mouse, 11 px off on 160 px with a finger.
    for (touch, length, off) in [(false, 60.0, 5.0), (true, 160.0, 11.0)] {
        let sketch = circle(100.0, length + 100.0, 0.0);
        for before in [30.0, 10.0, 6.5, 5.0, 2.0, 0.0] {
            let cursor = Point2D::new(START.x + length - before, START.y + off);
            let (hints, end) = drawn_onto(&sketch, touch, cursor);
            assert!(is_level(&of_lines(&hints)), "{touch} {before}: {hints:?}");
            assert!((end.y - START.y).abs() < 1e-6, "{touch} {before}: {end:?}");
        }
        let (hints, end) = drawn_onto(&sketch, touch, toward(START, length, 0.5));
        assert!(
            matches!(
                hints.as_slice(),
                [
                    SketchConstraint::PointOnEntity { .. },
                    SketchConstraint::Horizontal { .. }
                ]
            ),
            "{hints:?}"
        );
        assert!((end.x - START.x - length).abs() < 1e-6 && (end.y - START.y).abs() < 1e-6);
    }
}

#[test]
fn a_line_touching_a_circle_takes_tangent_and_stays_where_it_touches() {
    // Beside the top of a small circle, 5 px off level at 60 px.
    let sketch = circle(12.0, 60.0, 5.0 - 12.0);
    let cursor = Point2D::new(START.x + 59.0, START.y + 5.0);
    let (hints, end) = drawn_onto(&sketch, false, cursor);
    assert!(
        matches!(
            hints.as_slice(),
            [
                SketchConstraint::PointOnEntity { .. },
                SketchConstraint::Tangent { .. }
            ]
        ),
        "{hints:?}"
    );
    assert!((end.y - cursor.y).abs() < 0.1, "{end:?}");
}

/// A line running `degrees` off level through `at`, which lies off its middle.
fn edge(at: Point2D, degrees: f64) -> Sketch {
    let point = |id, pos| (Uuid::from_u128(id), SketchPoint { pos, fixed: false });
    Sketch {
        points: vec![
            point(1, toward(at, -100.0, degrees)),
            point(2, toward(at, 300.0, degrees)),
        ],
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

#[test]
fn a_line_ending_on_a_slanted_edge_stays_level() {
    let cursor = toward(START, 160.0, 4.5);
    let sketch = edge(cursor, 60.0);
    let (hints, end) = drawn_onto(&sketch, true, cursor);
    assert!(is_level(&of_lines(&hints)), "{hints:?}");
    assert_eq!(hints.len(), 2, "the edge still holds the end: {hints:?}");
    assert!((end.y - START.y).abs() < 1e-6, "{end:?}");
}

#[test]
fn a_line_ending_on_a_curve_that_crosses_its_level_flat_keeps_its_angle() {
    let through = toward(START, 160.0, 4.5);
    let sketch = edge(through, 10.0);
    let (hints, end) = drawn_onto(&sketch, true, through);
    assert_eq!(of_lines(&hints), [], "{hints:?}");
    assert!((end.y - through.y).abs() < 1e-6, "{end:?}");
}
