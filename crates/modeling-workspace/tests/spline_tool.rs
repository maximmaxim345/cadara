//! The Spline tool, the arms of splines and what the constraint tools make of them, on plain sketches.

mod common;

use common::hand::{cursor, draw, draw_on, holds, point_at, position};
use iced::time::Instant;
use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_spline::{arm_changes, back_end, held_by_arms};
use modeling_module::operation::Operation;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_workspace::viewport::constrain::{evaluate, Fit};
use modeling_workspace::viewport::point_drag::PointDrag;
use modeling_workspace::viewport::sketch_mode::{
    delete_changes, edit_refusal, entity_strokes, moved_copies, snap, spline_point_changes,
    tool_click, tool_hover, SketchPick, Snap, ToolState,
};
use modeling_workspace::viewport::spline_arms::{arms_of, ArmEnd};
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

fn arms(sketch: &Sketch) -> Vec<ArmEnd> {
    let (id, ..) = spline(sketch);
    arms_of(sketch, &[SketchPick::Entity(id)], false, &[])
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
fn the_curve_is_picked_where_it_runs_and_holds_a_point() {
    let sketch = wave();
    let (id, ..) = spline(&sketch);
    let chain = modeling_module::free_curve::Chain::of_spline(&sketch, id).expect("it draws");
    let on = chain.at(1.5);
    let Snap::OnEntity(hit, at) = snap(&sketch, on, cursor(on).px_per_world, false, &NoProject)
    else {
        panic!("the curve is hit");
    };
    assert_eq!(hit, id);
    assert!(at.distance(on) < 1e-6);
    // A line ending there is held on it.
    let lined = draw_on(sketch, &[(SketchTool::Line, &[(20.0, 40.0), (on.x, on.y)])]);
    assert!(lined.constraints.iter().any(
        |(_, c)| matches!(c, SketchConstraint::PointOnEntity { entity, .. } if *entity == id)
    ));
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
fn a_selected_spline_shows_two_arm_ends_per_point() {
    let sketch = wave();
    let (id, through, _) = spline(&sketch);
    assert_eq!(arms(&sketch).len(), 8);
    let of = |pick, alone| arms_of(&sketch, &[pick], alone, &[]);
    assert_eq!(of(SketchPick::Point(through[2]), false).len(), 8);
    let alone = of(SketchPick::Point(through[2]), true);
    assert!(alone.len() == 2 && alone.iter().all(|end| end.index == 2));
    assert!(of(SketchPick::Entity(id), true).is_empty());
    assert!(of(SketchPick::Point(ORIGIN), false).is_empty());
}

/// `sketch` after a drag of `end` to `at`.
fn pulled(sketch: &Sketch, end: ArmEnd, at: Point2D) -> Sketch {
    let mut drag = PointDrag::pulling(sketch, end).expect("the arm is there");
    let mut solve = None;
    for step in 1..=8 {
        let t = f64::from(step) / 8.0;
        let to = Point2D::new(
            (at.x - end.at.x).mul_add(t, end.at.x),
            (at.y - end.at.y).mul_add(t, end.at.y),
        );
        solve = drag.update(sketch, cursor(to), Instant::now()).or(solve);
    }
    let solve = solve.expect("the drag solves");
    apply(
        sketch,
        drag.release_changes(sketch, &solve.positions, &solve.radii, Instant::now()),
    )
}

#[test]
fn both_ends_of_an_arm_follow_the_cursor() {
    let sketch = wave();
    let (id, through, _) = spline(&sketch);
    for ahead in [true, false] {
        let end = arms(&sketch)
            .into_iter()
            .find(|end| end.index == 1 && end.ahead == ahead)
            .expect("every point has both");
        let to = Point2D::new(end.at.x + 3.0, end.at.y - 4.0);
        let after = pulled(&sketch, end, to);
        let (forward, backward) = after.arm_ends(id, 1).expect("the arm is stored");
        let got = if ahead { forward } else { backward };
        assert!(got.distance(to) < 1e-4, "{got:?} is not {to:?}");
        for point in &through {
            let moved = position(&after, *point).distance(position(&sketch, *point));
            assert!(moved < 1e-6, "a point moved by {moved}");
        }
        assert!(arms(&after)
            .iter()
            .filter(|end| end.index == 1)
            .all(|end| end.handle.is_some()));
    }
}

#[test]
fn a_pulled_end_leaves_the_length_of_the_other() {
    let sketch = wave();
    let (id, through, _) = spline(&sketch);
    for (index, free) in [(1, false), (0, true), (3, true)] {
        let at = position(&sketch, through[index]);
        let lengths = |sketch: &Sketch| {
            let (ahead, behind) = sketch.arm_ends(id, index).expect("every point has arms");
            (ahead.distance(at), behind.distance(at))
        };
        for ahead in [true, false] {
            let find = |sketch: &Sketch| {
                let mut all = arms(sketch).into_iter();
                all.rfind(|end| end.index == index && end.ahead == ahead)
                    .expect("every point has both")
            };
            let end = find(&sketch);
            let to = Point2D::new(end.at.x + 5.0, end.at.y - 1.0);
            let once = pulled(&sketch, end, to);
            let (before, after) = (lengths(&sketch), lengths(&once));
            let (own, other, was) = if ahead {
                (after.0, after.1, before.1)
            } else {
                (after.1, after.0, before.0)
            };
            assert!((own - to.distance(at)).abs() < 1e-4);
            let back = once.spline_points(id).expect("the spline is there")[index].back;
            assert_eq!(back.is_none(), free);
            let expected = if free { own } else { was };
            assert!((other - expected).abs() < 1e-4, "{other} is not {expected}");
            // The stored arm again, straight along itself.
            let end = find(&once);
            let further = Point2D::new(
                2.0_f64.mul_add(end.at.x - at.x, at.x),
                2.0_f64.mul_add(end.at.y - at.y, at.y),
            );
            let twice = lengths(&pulled(&once, end, further));
            let (own_now, other_now) = if ahead { twice } else { (twice.1, twice.0) };
            assert!(2.0_f64.mul_add(-own, own_now).abs() < 1e-4);
            assert!(free || (other_now - other).abs() < 1e-4);
        }
    }
}

#[test]
fn a_held_direction_leaves_each_end_its_own_length() {
    let (sketch, handle) = armed();
    let (id, through, _) = spline(&sketch);
    let level = SketchChange::AddConstraint {
        id: Uuid::new_v4(),
        constraint: SketchConstraint::Horizontal { line: handle },
    };
    let at = position(&sketch, through[1]);
    let flat = SketchChange::MovePoint {
        id: handle,
        pos: Point2D::new(at.x + 5.0, at.y),
    };
    let sketch = apply(&sketch, vec![flat, level]);
    let end = arms(&sketch)
        .into_iter()
        .find(|end| end.index == 1 && !end.ahead)
        .expect("every point has both");
    let after = pulled(&sketch, end, Point2D::new(at.x - 9.0, at.y + 6.0));
    let (ahead, behind) = after.arm_ends(id, 1).expect("the arm is stored");
    assert_eq!(position(&after, through[1]), at);
    assert!(
        ahead.distance(Point2D::new(at.x + 5.0, at.y)) < 1e-4,
        "{ahead:?}"
    );
    assert!(
        behind.distance(Point2D::new(at.x - 9.0, at.y)) < 1e-4,
        "{behind:?}"
    );

    let end = arms(&after)
        .into_iter()
        .find(|end| end.index == 1 && end.ahead)
        .expect("every point has both");
    let after = pulled(&after, end, Point2D::new(at.x + 7.0, at.y - 4.0));
    let (ahead, behind) = after.arm_ends(id, 1).expect("the arm is stored");
    assert_eq!(position(&after, through[1]), at);
    assert!(
        ahead.distance(Point2D::new(at.x + 7.0, at.y)) < 1e-4,
        "{ahead:?}"
    );
    assert!(
        behind.distance(Point2D::new(at.x - 9.0, at.y)) < 1e-4,
        "{behind:?}"
    );
}

#[test]
fn a_held_arm_at_a_free_end_is_as_long_on_both_sides() {
    for (index, ahead) in [(0, true), (0, false), (3, true), (3, false)] {
        let sketch = wave();
        let (id, through, _) = spline(&sketch);
        let at = position(&sketch, through[index]);
        let end = |sketch: &Sketch| {
            let mut all = arms(sketch).into_iter();
            all.find(|end| end.index == index && end.ahead == ahead)
                .expect("every point has both")
        };
        let flat = Point2D::new(at.x + 5.0, at.y);
        let sketch = pulled(&sketch, end(&sketch), flat);
        let handle = end(&sketch).handle.expect("the arm is stored");
        let level = SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint: SketchConstraint::Horizontal { line: handle },
        };
        let sketch = apply(&sketch, vec![level]);
        let to = Point2D::new(at.x + 9.0, at.y + 6.0);
        let after = pulled(&sketch, end(&sketch), to);
        let (next, before) = after.arm_ends(id, index).expect("the arm is stored");
        let (next, before) = (next.distance(at), before.distance(at));
        assert!((next - 9.0).abs() < 1e-4, "{next}");
        assert!((before - next).abs() < 1e-6, "{before} is not {next}");
    }
}

#[test]
fn a_click_on_an_arm_end_changes_nothing() {
    let sketch = wave();
    for end in arms(&sketch) {
        assert_eq!(pulled(&sketch, end, end.at), sketch);
    }
}

#[test]
fn a_dragged_point_carries_its_arm() {
    let sketch = wave();
    let end = arms(&sketch)
        .into_iter()
        .find(|end| end.index == 2 && end.ahead)
        .expect("every point has both");
    let armed = pulled(&sketch, end, Point2D::new(end.at.x + 2.0, end.at.y + 5.0));
    let (_, through, _) = spline(&armed);
    let from = position(&armed, through[2]);
    let handle = arms(&armed)
        .iter()
        .find(|end| end.index == 2)
        .and_then(|end| end.handle)
        .expect("the arm is stored");
    let reach = position(&armed, handle);
    let mut drag = PointDrag::new(point_at(&armed, (31.0, 9.0)));
    let to = Point2D::new(37.3, 4.1);
    let solve = drag
        .update(&armed, cursor(to), Instant::now())
        .expect("the drag solves");
    let changes = drag.release_changes(&armed, &solve.positions, &solve.radii, Instant::now());
    let after = apply(&armed, changes);
    let at = position(&after, through[2]);
    assert!(at.distance(to) < 1e-4);
    let carried = position(&after, handle);
    let gap =
        ((carried.x - at.x) - (reach.x - from.x)).hypot((carried.y - at.y) - (reach.y - from.y));
    assert!(gap < 1e-6, "the arm changed by {gap}");
}

/// The wave with a stored arm at its second point, and that arm's end.
fn armed() -> (Sketch, Uuid) {
    let sketch = wave();
    let (id, ..) = spline(&sketch);
    let (at, _) = sketch.arm_ends(id, 1).expect("every point has an arm");
    let (handle, changes) =
        arm_changes(&sketch, id, 1, at, Uuid::new_v4).expect("the point takes an arm");
    (apply(&sketch, changes), handle)
}

#[test]
fn an_arm_end_stands_for_its_arm_in_directions_and_for_a_point_elsewhere() {
    let (sketch, handle) = armed();
    let arm = SketchPick::Point(handle);
    let own = SketchPick::Point(spline(&sketch).1[1]);
    let other = SketchPick::Point(spline(&sketch).1[2]);
    let level = Fit::Complete(vec![SketchConstraint::Horizontal { line: handle }]);
    assert_eq!(evaluate(ConstraintKind::Horizontal, &sketch, &[arm]), level);
    assert_eq!(
        evaluate(ConstraintKind::Horizontal, &sketch, &[arm, own]),
        level
    );
    assert!(matches!(
        evaluate(ConstraintKind::Horizontal, &sketch, &[arm, other]),
        Fit::Complete(c) if matches!(c[..], [SketchConstraint::HorizontalPoints { .. }])
    ));
    assert_eq!(
        evaluate(
            ConstraintKind::Parallel,
            &sketch,
            &[arm, SketchPick::Entity(X_AXIS)]
        ),
        Fit::Complete(vec![SketchConstraint::Parallel {
            a: handle,
            b: X_AXIS
        }])
    );
    assert!(matches!(
        evaluate(
            ConstraintKind::Dimension,
            &sketch,
            &[arm, own, SketchPick::Entity(X_AXIS)]
        ),
        Fit::Complete(c) if matches!(c[..], [SketchConstraint::Angle { .. }])
    ));
    assert!(matches!(
        evaluate(ConstraintKind::Dimension, &sketch, &[arm, own]),
        Fit::Complete(c) if matches!(c[..], [SketchConstraint::Distance { .. }])
    ));
    assert!(matches!(
        evaluate(ConstraintKind::Coincident, &sketch, &[arm, other]),
        Fit::Complete(c) if matches!(c[..], [SketchConstraint::Coincident { .. }])
    ));
}

#[test]
fn a_dimension_takes_the_other_side_of_an_arm_alone() {
    let (sketch, arm) = armed();
    let behind = SketchPick::Point(back_end(arm));
    let own = SketchPick::Point(spline(&sketch).1[1]);
    let value = sketch
        .other_side(arm)
        .expect("the arm has another side")
        .length;
    for picks in [vec![behind], vec![behind, own], vec![own, behind]] {
        assert_eq!(
            evaluate(ConstraintKind::Dimension, &sketch, &picks),
            Fit::Complete(vec![SketchConstraint::ArmLength { arm, value }]),
            "{picks:?}"
        );
    }
    let level = SketchPick::Entity(X_AXIS);
    for other in [SketchPick::Point(ORIGIN), level] {
        assert!(matches!(
            evaluate(ConstraintKind::Dimension, &sketch, &[behind, other]),
            Fit::Invalid(why) if why.contains("other end")
        ));
    }
    assert!(matches!(
        evaluate(ConstraintKind::Dimension, &sketch, &[behind, own, level]),
        Fit::Complete(c) if matches!(c[..], [SketchConstraint::Angle { .. }])
    ));
    assert_eq!(
        evaluate(ConstraintKind::Horizontal, &sketch, &[behind]),
        Fit::Complete(vec![SketchConstraint::Horizontal { line: arm }])
    );
}

#[test]
fn a_held_side_keeps_its_length_and_shows_where_it_stops() {
    let (sketch, arm) = armed();
    let at = position(&sketch, spline(&sketch).1[1]);
    let length = Uuid::new_v4();
    let held = apply(
        &sketch,
        vec![SketchChange::AddConstraint {
            id: length,
            constraint: SketchConstraint::ArmLength { arm, value: 5.0 },
        }],
    );
    let end = arms(&held)
        .into_iter()
        .find(|end| end.index == 1 && !end.ahead)
        .expect("every point has both");
    let along = Point2D::new(
        (end.at.x - at.x).mul_add(2.0, at.x),
        (end.at.y - at.y).mul_add(2.0, at.y),
    );
    let locked = |sketch: &Sketch| {
        let mut drag = PointDrag::pulling(sketch, end).expect("the arm is there");
        drag.update(sketch, cursor(along), Instant::now())
            .expect("the drag solves");
        drag.locked()
    };
    let (stays, to) = locked(&held).expect("a dimension holds it");
    assert!(
        stays.distance(end.at) < 1e-6,
        "{stays:?} is not {:?}",
        end.at
    );
    assert_eq!(to, along);
    let after = pulled(&held, end, along);
    assert!((after.other_side(arm).expect("the arm stays").length - 5.0).abs() < 1e-9);

    let driven = apply(
        &held,
        vec![SketchChange::SetDriven {
            id: length,
            driven: true,
        }],
    );
    assert_eq!(locked(&driven), None);
    let after = pulled(&driven, end, along);
    assert!((after.other_side(arm).expect("the arm stays").length - 10.0).abs() < 1e-3);
}

#[test]
fn a_held_arm_at_a_free_end_shows_the_lock_on_both_sides() {
    let sketch = wave();
    let through = spline(&sketch).1;
    for index in [0, 3] {
        let at = position(&sketch, through[index]);
        let end = |sketch: &Sketch, ahead: bool| {
            let mut all = arms(sketch).into_iter();
            all.find(|end| end.index == index && end.ahead == ahead)
                .expect("every point has both")
        };
        let to = Point2D::new(at.x + 3.0, at.y + 4.0);
        let sketch = pulled(&sketch, end(&sketch, true), to);
        let handle = end(&sketch, true).handle.expect("the arm is stored");
        let held = apply(
            &sketch,
            vec![SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint: SketchConstraint::Distance {
                    a: through[index],
                    b: handle,
                    value: 5.0,
                    axis: DistanceAxis::Aligned,
                },
            }],
        );
        for ahead in [true, false] {
            let end = end(&held, ahead);
            let along = Point2D::new(
                (end.at.x - at.x).mul_add(2.0, at.x),
                (end.at.y - at.y).mul_add(2.0, at.y),
            );
            let mut drag = PointDrag::pulling(&held, end).expect("the arm is there");
            drag.update(&held, cursor(along), Instant::now())
                .expect("the drag solves");
            let (stays, to) = drag.locked().expect("a dimension holds it");
            assert!(stays.distance(end.at) < 1e-3, "{index} {ahead}: {stays:?}");
            assert_eq!(to, along);
            let after = pulled(&held, end, along);
            let (next, before) = after.arm_ends(end.spline, index).expect("it stays");
            for side in [next, before] {
                assert!((side.distance(at) - 5.0).abs() < 1e-3, "{index} {ahead}");
            }
        }
    }
}

#[test]
fn a_dimension_picks_each_side_and_other_tools_the_whole_arm() {
    let (sketch, arm) = armed();
    let dimension = SketchTool::Constrain(ConstraintKind::Dimension);
    let level = SketchTool::Constrain(ConstraintKind::Horizontal);
    for end in arms(&sketch).into_iter().filter(|end| end.index == 1) {
        let side = if end.ahead { arm } else { back_end(arm) };
        assert_eq!(end.picked_id(&sketch, dimension), Some(side));
        assert_eq!(end.picked_id(&sketch, level), Some(arm));
        assert_eq!(end.picked_id(&sketch, SketchTool::Select), Some(arm));
    }
}

#[test]
fn a_spline_goes_tangent_to_a_curve_at_a_shared_end() {
    let sketch = draw_on(wave(), &[(SketchTool::Line, &[(44.0, 26.0), (60.0, 21.0)])]);
    let (id, through, _) = spline(&sketch);
    let (line, _) = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Line { .. }))
        .expect("the line is drawn");
    let picks = [SketchPick::Entity(id), SketchPick::Entity(*line)];
    let Fit::Complete(constraints) = evaluate(ConstraintKind::Tangent, &sketch, &picks) else {
        panic!("they share an end");
    };
    let (arms, held) = held_by_arms(&sketch, constraints);
    let after = held
        .into_iter()
        .fold(apply(&sketch, arms), |s, constraint| {
            apply(
                &s,
                vec![SketchChange::AddConstraint {
                    id: Uuid::new_v4(),
                    constraint,
                }],
            )
        });
    assert!(holds(&after));
    let (forward, backward) = after.arm_ends(id, 3).expect("the arm is stored");
    let end = position(&after, through[3]);
    let across = (forward.x - backward.x)
        .mul_add(21.0 - end.y, -((forward.y - backward.y) * (60.0 - end.x)));
    assert!(across.abs() < 1e-3, "off by {across}");
    // The curve runs on into the line instead of turning back.
    assert!(
        (end.x - backward.x).mul_add(60.0 - end.x, (end.y - backward.y) * (21.0 - end.y)) > 0.0
    );
}

#[test]
fn tools_that_take_no_spline_say_why() {
    let sketch = wave();
    let (id, ..) = spline(&sketch);
    let pick = SketchPick::Entity(id);
    let says = |kind, picks: &[SketchPick]| match evaluate(kind, &sketch, picks) {
        Fit::Invalid(reason) => reason,
        fit => panic!("{kind:?} takes it: {fit:?}"),
    };
    assert_eq!(
        says(ConstraintKind::Dimension, &[pick]),
        "A spline has no single size. Dimension its points."
    );
    let own = sketch.spline_points(id).expect("it is a spline")[1].point;
    assert_eq!(
        says(ConstraintKind::Coincident, &[SketchPick::Point(own), pick]),
        "This point already shapes the spline"
    );
    assert_eq!(
        says(ConstraintKind::Parallel, &[pick]),
        "Parallel needs two lines"
    );
    assert_eq!(
        says(ConstraintKind::Coincident, &[pick, pick]),
        "Coincident needs two points, a point and a curve, or two circles, arcs or ellipses"
    );
}

#[test]
fn a_spline_takes_a_point_on_it_and_a_tangent_anywhere() {
    let sketch = draw_on(wave(), &[(SketchTool::Line, &[(50.0, 40.0), (60.0, 45.0)])]);
    let (id, ..) = spline(&sketch);
    let pick = SketchPick::Entity(id);
    let (line, _) = *sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Line { .. }))
        .expect("the line is drawn");
    assert_eq!(
        evaluate(
            ConstraintKind::Coincident,
            &sketch,
            &[pick, SketchPick::Point(ORIGIN)]
        ),
        Fit::Complete(vec![SketchConstraint::PointOnEntity {
            point: ORIGIN,
            entity: id
        }])
    );
    assert_eq!(
        evaluate(
            ConstraintKind::Tangent,
            &sketch,
            &[pick, SketchPick::Entity(line)]
        ),
        Fit::Complete(vec![SketchConstraint::Tangent {
            a: line,
            b: id,
            internal: false
        }])
    );
    let chain = modeling_module::free_curve::Chain::of_spline(&sketch, id).expect("it draws");
    let on = cursor(chain.at(1.5));
    for tool in [SketchTool::Trim, SketchTool::Extend] {
        assert_eq!(edit_refusal(tool, &sketch, on, &NoProject), None);
    }
}

#[test]
fn an_offset_copy_follows_its_source_while_a_point_is_dragged() {
    let sketch = wave();
    let (id, through, _) = spline(&sketch);
    let pattern = Uuid::from_u128(77);
    let kind = PatternKind::Offset {
        distance: 2.0,
        right: vec![],
    };
    let sources = vec![id];
    let set = SketchChange::SetPattern {
        id: pattern,
        pattern: SketchPattern {
            sources,
            kind,
            mixed_ids: false,
        },
    };
    let sketch = apply(&sketch, vec![set]);
    assert!(
        moved_copies(&sketch, &[], &[]).is_none(),
        "nothing is dragged"
    );

    let drawn =
        |sketch: &Sketch| entity_strokes(sketch, copy_id(pattern, id, 1), &[], &[], &NoProject);
    let to = Point2D::new(44.0, 33.0);
    let dragged = [(through[3], to)];
    let shown = moved_copies(&sketch, &dragged, &[]).expect("the copy has no points of its own");
    let after = apply(
        &sketch,
        vec![SketchChange::MovePoint {
            id: through[3],
            pos: to,
        }],
    );
    assert_ne!(drawn(&shown), drawn(&sketch));
    assert_eq!(drawn(&shown), drawn(&after));
}

#[test]
fn a_text_stands_on_the_offset_copy_of_a_spline() {
    let mut sketch = wave();
    let (source, ..) = spline(&sketch);
    let offset = Uuid::from_u128(0x0ff);
    let mut pattern = SketchPattern {
        sources: vec![source],
        kind: PatternKind::Offset {
            distance: 6.0,
            right: Vec::new(),
        },
        mixed_ids: false,
    };
    pattern.resolve_offset_sides(&sketch, None);
    let id = offset;
    sketch.apply_change(SketchChange::SetPattern { id, pattern });
    let copy = copy_id(offset, source, 1);
    let along = entity_strokes(&sketch, copy, &[], &[], &NoProject);
    let middle = along[0][along[0].len() / 2];
    let sketch = draw_on(sketch, &[(SketchTool::Text, &[(middle.x, middle.y)])]);
    let mut texts = sketch
        .entities
        .iter()
        .filter_map(|(id, _)| sketch.text(*id));
    let text = texts.next().expect("the click places a text");
    assert_eq!(text.on, copy);
    assert!(texts.next().is_none(), "one text");
}
