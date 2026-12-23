//! Drawing, sizing and dragging ellipses and elliptical arcs in a sketch.

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN,
};
use modeling_module::operation::Operation;
use modeling_module::oval::OvalPart;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_workspace::viewport::constrain::{evaluate, Fit};
use modeling_workspace::viewport::curve_drag::CurveDrag;
use modeling_workspace::viewport::ruler::{measure, Measure};
use modeling_workspace::viewport::sketch_mode::{
    edit_refusal, place_at_cursor, tool_click, tool_hover, type_size, Cursor, SketchPick, ToolState,
};
use std::f64::consts::PI;
use uuid::Uuid;

/// A tenth of a unit is ten pixels.
fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: 100.0,
    }
}

fn apply(sketch: &mut Sketch, changes: impl IntoIterator<Item = SketchChange>) {
    for change in changes {
        sketch.apply_change(change);
    }
}

/// Clicks `tool` through `clicks`, hovering each place first as a mouse does.
fn draw(tool: SketchTool, clicks: &[(f64, f64)]) -> Sketch {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for (x, y) in clicks {
        tool_hover(tool, &mut state, at(*x, *y), &sketch);
        let out = tool_click(tool, &mut state, at(*x, *y), &sketch);
        apply(&mut sketch, out.changes);
    }
    sketch
}

fn only(sketch: &Sketch) -> (Uuid, SketchEntity, OvalPart) {
    let [(id, entity)] = &sketch.entities[..] else {
        panic!("one curve instead of {:?}", sketch.entities);
    };
    (
        *id,
        entity.clone(),
        OvalPart::of(sketch, entity).expect("an ellipse with a size"),
    )
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn three_clicks_draw_an_ellipse() {
    let sketch = draw(SketchTool::Ellipse, &[(1.0, 1.0), (3.0, 2.0), (1.5, 3.0)]);
    let (_, entity, part) = only(&sketch);
    assert!(matches!(entity, SketchEntity::Ellipse { .. }));
    assert_eq!(part.oval.center, Point2D::new(1.0, 1.0));
    assert_eq!(part.oval.at(0.0), Point2D::new(3.0, 2.0));
    // How far (1.5, 3) lies off the axis.
    assert!(close(part.oval.radii()[1], 3.5 / 5.0_f64.sqrt()));
    assert_eq!(sketch.points.len(), 2);
    assert!(sketch.constraints.is_empty());
}

#[test]
fn a_nearly_level_axis_becomes_level_and_stays_so() {
    let sketch = draw(SketchTool::Ellipse, &[(1.0, 1.0), (3.0, 1.02), (1.5, 2.0)]);
    let (_, _, part) = only(&sketch);
    assert!(close(part.oval.first.y, 0.0) && close(part.oval.first.x, 2.0));
    let [(id, constraint)] = &sketch.constraints[..] else {
        panic!("one constraint instead of {:?}", sketch.constraints);
    };
    assert!(matches!(
        constraint,
        SketchConstraint::HorizontalPoints { .. }
    ));
    assert!(sketch.is_automatic(*id));
}

#[test]
fn an_ellipse_around_the_origin_is_held_there() {
    let sketch = draw(SketchTool::Ellipse, &[(0.01, 0.0), (2.0, 1.0), (0.0, 1.0)]);
    assert!(sketch.constraints.iter().any(|(_, c)| matches!(c,
        SketchConstraint::Coincident { b, .. } if *b == ORIGIN)));
    assert_eq!(only(&sketch).2.oval.center, Point2D::default());
}

#[test]
fn both_boxes_show_while_the_ellipse_follows_the_cursor() {
    let tool = SketchTool::Ellipse;
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(tool, &mut state, at(1.0, 1.0), &sketch);
    tool_hover(tool, &mut state, at(3.0, 2.5), &sketch);
    let shown = |state: &ToolState| -> Vec<(&'static str, f64)> {
        assert!(state.sizes.iter().all(|s| s.ruler.is_some()));
        state.sizes.iter().map(|s| (s.name, s.value)).collect()
    };
    let [("Length", length), ("Width", width)] = shown(&state)[..] else {
        panic!("{:?}", state.sizes);
    };
    assert!(close(length, 5.0) && close(width, 2.5));
    assert!(!state.preview.is_empty());
    let _ = tool_click(tool, &mut state, at(3.0, 2.5), &sketch);
    // Two units off the axis of slope 3/4.
    tool_hover(tool, &mut state, at(1.0 - 1.2, 1.0 + 1.6), &sketch);
    let [(_, length), (_, width)] = shown(&state)[..] else {
        panic!("{:?}", state.sizes);
    };
    assert!(close(length, 5.0) && close(width, 4.0), "{length} {width}");
}

#[test]
fn typed_sizes_place_an_ellipse_with_its_dimensions() {
    let tool = SketchTool::Ellipse;
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(tool, &mut state, at(1.0, 1.0), &sketch);
    tool_hover(tool, &mut state, at(3.0, 2.5), &sketch);
    type_size(tool, &mut state, 0, Some(8.0), &sketch);
    type_size(tool, &mut state, 1, Some(3.0), &sketch);
    let out = place_at_cursor(tool, &mut state, &sketch).expect("the cursor hovered");
    assert!(out.committed && out.finished);
    apply(&mut sketch, out.changes);
    let radii = only(&sketch).2.oval.radii();
    assert!(close(radii[0], 4.0) && close(radii[1], 1.5), "{radii:?}");
    let dimensions: Vec<Uuid> = sketch
        .constraints
        .iter()
        .filter(|(_, c)| {
            matches!(
                c,
                SketchConstraint::Distance { .. } | SketchConstraint::Radius { .. }
            )
        })
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(dimensions.len(), 2);
    assert!(dimensions.iter().all(|id| sketch.shows_diameter(*id)));
}

#[test]
fn a_length_typed_after_the_second_click_moves_the_end_of_the_axis() {
    let tool = SketchTool::Ellipse;
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for (x, y) in [(1.0, 1.0), (3.0, 1.0)] {
        let out = tool_click(tool, &mut state, at(x, y), &sketch);
        apply(&mut sketch, out.changes);
    }
    tool_hover(tool, &mut state, at(1.5, 2.0), &sketch);
    type_size(tool, &mut state, 0, Some(10.0), &sketch);
    let out = tool_click(tool, &mut state, at(1.5, 2.0), &sketch);
    assert!(out.committed);
    apply(&mut sketch, out.changes);
    let oval = only(&sketch).2.oval;
    assert!(oval.at(0.0).distance(Point2D::new(6.0, 1.0)) < 1e-9);
    assert_eq!(sketch.points.len(), 2);
    assert!(sketch
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::HorizontalPoints { .. })));
}

#[test]
fn an_elliptical_arc_runs_the_way_the_cursor_turned() {
    let clicks = [(1.0, 1.0), (3.0, 1.0), (1.0, 2.0)];
    for (turn, sweep) in [([4.0, 1.0], PI / 2.0), ([4.0, 0.9], 0.0)] {
        let tool = SketchTool::EllipticalArc;
        let mut sketch = draw(tool, &[]);
        let mut state = ToolState::default();
        for (x, y) in clicks {
            let out = tool_click(tool, &mut state, at(x, y), &sketch);
            assert!(!out.committed);
            apply(&mut sketch, out.changes);
        }
        let _ = tool_click(tool, &mut state, at(turn[0], turn[1]), &sketch);
        // Round to the top either the short or the long way.
        let way: Vec<f64> = if sweep > 0.0 {
            vec![0.3, 0.8, 1.2, PI / 2.0]
        } else {
            vec![-0.3, -1.0, -2.0, -3.0, -4.0, -1.5 * PI]
        };
        for angle in &way {
            let (sin, cos) = angle.sin_cos();
            tool_hover(tool, &mut state, at(1.0 + 2.0 * cos, 1.0 + sin), &sketch);
        }
        let out = tool_click(tool, &mut state, at(1.0, 2.0), &sketch);
        assert!(out.committed && out.finished);
        apply(&mut sketch, out.changes);
        let (_, entity, part) = only(&sketch);
        assert!(matches!(entity, SketchEntity::EllipticalArc { .. }));
        if sweep > 0.0 {
            assert!((part.sweep - sweep).abs() < 1e-6, "{}", part.sweep);
        } else {
            assert!(part.sweep > PI, "{}", part.sweep);
        }
    }
}

#[test]
fn an_ellipse_measures_along_its_first_axis_then_across() {
    let mut sketch = draw(SketchTool::Ellipse, &[(1.0, 1.0), (3.0, 2.0), (1.5, 3.0)]);
    let (id, _, part) = only(&sketch);
    let radii = part.oval.radii();
    for (n, radius) in radii.into_iter().enumerate() {
        let ruler =
            measure(&sketch, &[SketchPick::Entity(id)]).expect("a size without a dimension");
        assert_eq!(ruler.measure, Measure::Length);
        assert!(close(ruler.value, 2.0 * radius) && close(ruler.span(), 2.0 * radius));
        let (SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. }) =
            ruler.constraint_with(7.0)
        else {
            panic!("{:?}", ruler.constraint);
        };
        assert!(close(value, 3.5));
        sketch.apply_change(SketchChange::AddConstraint {
            id: Uuid::from_u128(n as u128 + 1),
            constraint: ruler.constraint,
        });
    }
    assert_eq!(measure(&sketch, &[SketchPick::Entity(id)]), None);
    assert!(matches!(
        sketch.constraints[0].1,
        SketchConstraint::Distance {
            axis: DistanceAxis::Aligned,
            ..
        }
    ));
}

#[test]
fn constraints_take_an_ellipse_where_they_can() {
    let mut sketch = draw(SketchTool::Ellipse, &[(1.0, 1.0), (3.0, 2.0), (1.5, 3.0)]);
    let (oval, ..) = only(&sketch);
    let [line, circle, a, b] = [11, 12, 13, 14].map(Uuid::from_u128);
    for (id, x) in [(a, 5.0), (b, 6.0)] {
        sketch.apply_change(SketchChange::AddPoint {
            id,
            point: modeling_module::operation::sketch::SketchPoint {
                pos: Point2D::new(x, 0.5 * x),
                fixed: false,
            },
        });
    }
    for (id, entity) in [
        (line, SketchEntity::Line { start: a, end: b }),
        (
            circle,
            SketchEntity::Circle {
                center: a,
                radius: 1.0,
            },
        ),
    ] {
        sketch.apply_change(SketchChange::AddEntity { id, entity });
    }
    let fit = |kind, picks: &[SketchPick]| evaluate(kind, &sketch, picks);
    let [oval, line, circle] = [oval, line, circle].map(SketchPick::Entity);
    let point = SketchPick::Point(a);
    for (kind, picks) in [
        (ConstraintKind::Coincident, [point, oval]),
        (ConstraintKind::Concentric, [circle, oval]),
        (ConstraintKind::Tangent, [line, oval]),
    ] {
        assert!(matches!(fit(kind, &picks), Fit::Complete(_)), "{kind:?}");
    }
    assert_eq!(
        fit(ConstraintKind::Tangent, &[circle, oval]),
        Fit::Invalid("Tangent on an ellipse needs a line")
    );
    assert_eq!(
        fit(ConstraintKind::Equal, &[circle, oval]),
        Fit::Invalid("Equal can't take an ellipse. Dimension its axes instead.")
    );
}

#[test]
fn trim_and_extend_say_what_to_do_instead() {
    let sketch = draw(SketchTool::Ellipse, &[(1.0, 1.0), (3.0, 1.0), (1.0, 2.0)]);
    for tool in [SketchTool::Trim, SketchTool::Extend] {
        assert!(edit_refusal(tool, &sketch, at(1.0, 2.0)).is_some());
        assert_eq!(edit_refusal(tool, &sketch, at(1.0, 1.4)), None);
    }
}

/// `sketch` after its only curve is dragged from `grab` to `to`.
fn dragged(sketch: &Sketch, grab: (f64, f64), to: (f64, f64)) -> Sketch {
    let (id, ..) = only(sketch);
    let mut drag =
        CurveDrag::new(sketch, id, Point2D::new(grab.0, grab.1)).expect("an ellipse drags");
    let mut solved = None;
    for step in 1..=8 {
        let t = f64::from(step) / 8.0;
        let cursor = at(grab.0 + t * (to.0 - grab.0), grab.1 + t * (to.1 - grab.1));
        solved = drag.update(sketch, cursor).or(solved);
    }
    let solved = solved.expect("the drag solves");
    let mut after = sketch.clone();
    apply(
        &mut after,
        drag.release_changes(sketch, &solved.positions, &solved.radii),
    );
    after
}

#[test]
fn a_drag_of_the_outline_resizes_the_axis_it_is_nearest_to() {
    let sketch = draw(SketchTool::Ellipse, &[(1.0, 1.0), (4.0, 1.0), (1.0, 3.0)]);
    let same = |a: Point2D, x: f64, y: f64| {
        assert!(a.distance(Point2D::new(x, y)) < 1e-6, "{a:?} for {x} {y}");
    };
    let wide = only(&dragged(&sketch, (1.0, 3.0), (1.0, 3.8))).2.oval;
    same(wide.center, 1.0, 1.0);
    same(wide.at(0.0), 4.0, 1.0);
    assert!(close(wide.radii()[1], 2.8), "{:?}", wide.radii());

    let long = only(&dragged(&sketch, (4.0, 1.0), (4.7, 1.0))).2.oval;
    same(long.center, 1.0, 1.0);
    same(long.at(0.0), 4.7, 1.0);
    assert!(close(long.radii()[1], 2.0));

    let other_end = only(&dragged(&sketch, (-2.0, 1.0), (-3.0, 1.0))).2.oval;
    same(other_end.center, 1.0, 1.0);
    same(other_end.at(0.0), 5.0, 1.0);
}

#[test]
fn a_drag_of_an_arc_keeps_its_ends_on_it() {
    let sketch = draw(
        SketchTool::EllipticalArc,
        &[(1.0, 1.0), (4.0, 1.0), (1.0, 3.0), (6.0, 2.0), (-3.0, 2.0)],
    );
    let before = only(&sketch).2;
    let after = dragged(&sketch, (1.0, 3.0), (1.0, 3.6));
    let (_, entity, part) = only(&after);
    assert!(close(part.oval.radii()[1], 2.6), "{:?}", part.oval.radii());
    assert!((part.sweep - before.sweep).abs() < 0.05);
    for end in entity.oval().and_then(|o| o.ends).expect("an arc has ends") {
        let p = after.point_position(end).expect("stored");
        assert!(part.oval.at(part.oval.nearest(p)).distance(p) < 1e-6);
    }
}
