//! The Spline tool and what the other sketch tools make of a spline, on plain sketches.

mod common;

use common::hand::{cursor, draw, draw_on, position};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchChange, SketchEntity, ORIGIN};
use modeling_module::operation::Operation;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_workspace::viewport::constrain::{evaluate, Fit};
use modeling_workspace::viewport::sketch_mode::{
    delete_changes, edit_refusal, snap, spline_point_changes, tool_click, tool_hover, SketchPick,
    Snap, ToolState,
};
use uuid::Uuid;

/// Clicks of a wave away from the axes and from each other's levels.
const WAVE: [(f64, f64); 4] = [(5.0, 7.0), (15.0, 21.0), (31.0, 9.0), (44.0, 26.0)];

fn wave() -> Sketch {
    draw(&[(SketchTool::Spline, &WAVE)])
}

/// The one spline of `sketch` with the ids of its points.
fn spline(sketch: &Sketch) -> (Uuid, Vec<Uuid>, bool) {
    let mut splines = sketch.entities.iter().filter_map(|(id, e)| match e {
        SketchEntity::Spline { through, closed } => {
            Some((*id, through.iter().map(|p| p.point).collect(), *closed))
        }
        _ => None,
    });
    let first = splines.next().expect("the sketch has a spline");
    assert!(splines.next().is_none(), "one spline");
    first
}
fn apply(sketch: &Sketch, changes: Vec<SketchChange>) -> Sketch {
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change);
    }
    after
}

#[test]
fn each_click_adds_a_point_to_one_spline() {
    for count in 2..=4 {
        let sketch = draw(&[(SketchTool::Spline, &WAVE[..count])]);
        let (_, through, closed) = spline(&sketch);
        assert_eq!(through.len(), count);
        assert!(!closed);
        for (point, at) in through.iter().zip(WAVE) {
            assert!(position(&sketch, *point).distance(Point2D::new(at.0, at.1)) < 1e-9);
        }
        assert_eq!(sketch.points.len(), count, "no arm is stored");
    }
}

#[test]
fn a_click_on_the_first_point_closes_the_spline_and_ends_the_tool() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for (i, (x, y)) in WAVE.into_iter().chain([WAVE[0]]).enumerate() {
        let out = tool_click(
            SketchTool::Spline,
            &mut state,
            cursor(Point2D::new(x, y)),
            &sketch,
        );
        assert_eq!(out.finished, i == 4, "click {i}");
        if out.finished {
            let [SketchChange::SetSplineClosed { closed: true, .. }] = out.changes[..] else {
                panic!("the last click only closes it: {:?}", out.changes);
            };
        }
        sketch = apply(&sketch, out.changes);
    }
    let (_, through, closed) = spline(&sketch);
    assert!(closed);
    assert_eq!(through.len(), 4);
    assert_eq!(sketch.points.len(), 4);
}

#[test]
fn two_points_do_not_close() {
    let sketch = draw(&[(SketchTool::Spline, &[WAVE[0], WAVE[1], WAVE[0]])]);
    let (_, through, closed) = spline(&sketch);
    assert!(!closed);
    assert_eq!(through.len(), 2);
}

#[test]
fn a_click_on_the_last_point_ends_the_spline() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let clicks = [WAVE[0], WAVE[1], WAVE[2], WAVE[2]];
    let mut last = None;
    for (x, y) in clicks {
        let out = tool_click(
            SketchTool::Spline,
            &mut state,
            cursor(Point2D::new(x, y)),
            &sketch,
        );
        sketch = apply(&sketch, out.changes.clone());
        last = Some(out);
    }
    let last = last.expect("clicked");
    assert!(last.finished && last.changes.is_empty());
    assert!(state.chain_end().is_none());
    assert_eq!(spline(&sketch).1.len(), 3);
}

#[test]
fn a_spline_that_closes_a_loop_with_a_line_ends_the_tool() {
    let mut sketch = draw(&[(SketchTool::Line, &[(5.0, 7.0), (44.0, 26.0)])]);
    let mut state = ToolState::default();
    let mut finished = vec![];
    for (x, y) in WAVE {
        let at = cursor(Point2D::new(x, y));
        let out = tool_click(SketchTool::Spline, &mut state, at, &sketch);
        finished.push(out.finished);
        sketch = apply(&sketch, out.changes);
    }
    assert_eq!(finished, [false, false, false, true]);
    let (_, through, closed) = spline(&sketch);
    assert!(!closed);
    assert_eq!(through.len(), 4);
}

#[test]
fn the_preview_runs_through_the_cursor() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for (x, y) in &WAVE[..2] {
        let at = cursor(Point2D::new(*x, *y));
        let out = tool_click(SketchTool::Spline, &mut state, at, &sketch);
        sketch = apply(&sketch, out.changes);
    }
    tool_hover(
        SketchTool::Spline,
        &mut state,
        cursor(Point2D::new(31.0, 9.0)),
        &sketch,
    );
    let drawn: Vec<Point2D> = state
        .preview
        .iter()
        .flat_map(|(_, points)| points.iter().copied())
        .collect();
    for (x, y) in &WAVE[..3] {
        let near = drawn
            .iter()
            .map(|p| p.distance(Point2D::new(*x, *y)))
            .fold(f64::INFINITY, f64::min);
        assert!(near < 1e-6, "{near} from ({x}, {y})");
    }
}

#[test]
fn an_undone_click_goes_on_from_the_point_before() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let mut before = None;
    for (x, y) in &WAVE[..3] {
        before = Some(sketch.clone());
        let at = cursor(Point2D::new(*x, *y));
        let out = tool_click(SketchTool::Spline, &mut state, at, &sketch);
        sketch = apply(&sketch, out.changes);
    }
    sketch = before.expect("clicked");
    let at = cursor(Point2D::new(44.0, 26.0));
    let out = tool_click(SketchTool::Spline, &mut state, at, &sketch);
    sketch = apply(&sketch, out.changes);
    let (_, through, _) = spline(&sketch);
    assert_eq!(through.len(), 3);
    assert!(position(&sketch, through[2]).distance(at.pos) < 1e-9);
}

#[test]
fn the_curve_is_picked_where_it_runs_and_takes_no_point() {
    let sketch = wave();
    let (id, ..) = spline(&sketch);
    let chain = modeling_module::free_curve::Chain::of_spline(&sketch, id).expect("it draws");
    let on = chain.at(1.5);
    let Snap::OnEntity(hit, at) = snap(&sketch, on, cursor(on).px_per_world, false) else {
        panic!("the curve is hit");
    };
    assert_eq!(hit, id);
    assert!(at.distance(on) < 1e-6);
    // A line ending there stays loose.
    let lined = draw_on(sketch, &[(SketchTool::Line, &[(20.0, 40.0), (on.x, on.y)])]);
    assert!(lined
        .constraints
        .iter()
        .all(|(_, c)| !c.refs().contains(&id)));
}

#[test]
fn a_double_click_adds_a_point_between_its_neighbors() {
    let sketch = wave();
    let (id, before, _) = spline(&sketch);
    let chain = modeling_module::free_curve::Chain::of_spline(&sketch, id).expect("it draws");
    let on = chain.at(1.5);
    let changes = spline_point_changes(&sketch, id, Some(on)).expect("a spline takes one");
    let after = apply(&sketch, changes);
    let (_, through, _) = spline(&after);
    assert_eq!(through.len(), 5);
    assert_eq!([through[0], through[1], through[3], through[4]], before[..]);
    assert!(position(&after, through[2]).distance(on) < 1e-6);
}

#[test]
fn a_place_the_spline_left_adds_a_point_in_its_longest_piece() {
    let sketch = wave();
    let (id, before, _) = spline(&sketch);
    let chain = modeling_module::free_curve::Chain::of_spline(&sketch, id).expect("it draws");
    let on = chain.at(0.4);
    let far = before.iter().map(|point| SketchChange::MovePoint {
        id: *point,
        pos: {
            let p = position(&sketch, *point);
            Point2D::new(p.x + 60.0, p.y + 3.0)
        },
    });
    let moved = apply(&sketch, far.collect());
    // The end of the curve comes nearest to the old place, where a point would hide on the one there.
    for stale in [on, position(&moved, before[0])] {
        let changes = spline_point_changes(&moved, id, Some(stale)).expect("a spline takes one");
        let (_, through, _) = spline(&apply(&moved, changes));
        assert_eq!(through.len(), 5);
        assert_eq!(
            [through[0], through[1], through[2], through[4]],
            before[..],
            "between the last two, which lie furthest apart"
        );
    }
}

#[test]
fn deleting_a_point_takes_just_it_until_two_are_left() {
    let sketch = wave();
    let (id, through, _) = spline(&sketch);
    let one = apply(
        &sketch,
        delete_changes(&sketch, &[SketchPick::Point(through[1])]),
    );
    assert_eq!(spline(&one).1, [through[0], through[2], through[3]]);
    assert_eq!(one.points.len(), 3);
    let two = [SketchPick::Point(through[1]), SketchPick::Point(through[2])];
    let line = apply(&sketch, delete_changes(&sketch, &two));
    assert_eq!(spline(&line).1.len(), 2);
    let gone = apply(
        &line,
        delete_changes(&line, &[SketchPick::Point(through[0])]),
    );
    assert!(gone.entities.is_empty());
    assert!(gone.points.is_empty(), "{:?}", gone.points);
    let whole = apply(&sketch, delete_changes(&sketch, &[SketchPick::Entity(id)]));
    assert!(whole.points.is_empty());
}

#[test]
fn tools_that_take_no_spline_say_why() {
    let sketch = draw_on(wave(), &[(SketchTool::Line, &[(50.0, 40.0), (60.0, 45.0)])]);
    let (id, ..) = spline(&sketch);
    let pick = SketchPick::Entity(id);
    let line = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Line { .. }))
        .map(|(id, _)| SketchPick::Entity(*id))
        .expect("the line is drawn");
    let says = |kind, picks: &[SketchPick]| match evaluate(kind, &sketch, picks) {
        Fit::Invalid(reason) => reason,
        fit => panic!("{kind:?} takes it: {fit:?}"),
    };
    assert_eq!(
        says(ConstraintKind::Dimension, &[pick]),
        "A spline has no single size. Dimension its points."
    );
    assert_eq!(
        says(
            ConstraintKind::Coincident,
            &[SketchPick::Point(ORIGIN), pick]
        ),
        "A point can't stay on a spline yet. Use one of the spline's own points."
    );
    assert_eq!(
        says(ConstraintKind::Parallel, &[pick]),
        "Parallel needs two lines"
    );
    assert_eq!(
        says(ConstraintKind::Tangent, &[line, pick]),
        "Tangent can't take a spline yet"
    );

    let chain = modeling_module::free_curve::Chain::of_spline(&sketch, id).expect("it draws");
    let on = cursor(chain.at(1.5));
    assert!(edit_refusal(SketchTool::Trim, &sketch, on)
        .is_some_and(|text| text.starts_with("Trim can't cut a spline yet.")));
    assert!(edit_refusal(SketchTool::Extend, &sketch, on).is_some());
    let away = cursor(Point2D::new(55.0, 42.5));
    assert_eq!(edit_refusal(SketchTool::Trim, &sketch, away), None);
}
