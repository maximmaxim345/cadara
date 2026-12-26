use iced::time::Instant;
use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::sketch_solve::takes_freedom;
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::point_drag::PointDrag;
use modeling_workspace::viewport::sketch_mode::{
    delete_changes, snap, tool_click, tool_hover, Cursor, SketchPick, Snap, ToolState,
};
use uuid::Uuid;

/// Pixels per sketch unit, so snaps reach a tenth of a unit.
const PX_PER_WORLD: f64 = 100.0;

fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    }
}

/// Clicks `tool` through `clicks` on `sketch` and applies what it draws, letting go of what is
/// gone after each click like the app.
fn draw(tool: SketchTool, sketch: &mut Sketch, clicks: &[(f64, f64)]) -> Vec<SketchChange> {
    let mut state = ToolState::default();
    let mut drawn = vec![];
    for (x, y) in clicks {
        let out = tool_click(tool, &mut state, at(*x, *y), sketch);
        for change in &out.changes {
            sketch.apply_change(change.clone());
        }
        drawn.extend(out.changes);
        state.forget_missing(sketch);
    }
    drawn
}

fn point_at(sketch: &Sketch, x: f64, y: f64) -> Uuid {
    sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(Point2D::new(x, y)) < 1e-9)
        .map(|(id, _)| *id)
        .expect("a point lies there")
}

/// Drags `point` to `x, y` and returns the sketch with the solved positions.
fn dragged(sketch: &Sketch, point: Uuid, x: f64, y: f64) -> Sketch {
    let mut drag = PointDrag::new(point);
    let mut solved = None;
    for step in 1..=10 {
        let t = f64::from(step) / 10.0;
        let from = sketch
            .point_position(point)
            .expect("the dragged point is stored");
        let cursor = at(
            (x - from.x).mul_add(t, from.x),
            (y - from.y).mul_add(t, from.y),
        );
        solved = drag.update(sketch, cursor, Instant::now()).or(solved);
    }
    let mut moved = sketch.clone();
    for (id, pos) in solved.expect("the drag solves").positions {
        moved.apply_change(SketchChange::MovePoint { id, pos });
    }
    moved
}

fn pos(sketch: &Sketch, id: Uuid) -> Point2D {
    sketch.point_position(id).expect("the point is stored")
}

fn entities(sketch: &Sketch, kind: fn(&SketchEntity) -> bool) -> Vec<(Uuid, SketchEntity)> {
    sketch
        .entities
        .iter()
        .filter(|(_, e)| kind(e))
        .cloned()
        .collect()
}

fn is_arc(entity: &SketchEntity) -> bool {
    matches!(entity, SketchEntity::Arc { .. })
}

fn is_line(entity: &SketchEntity) -> bool {
    matches!(entity, SketchEntity::Line { .. })
}

fn ends(sketch: &Sketch, line: &SketchEntity) -> (Point2D, Point2D) {
    let SketchEntity::Line { start, end } = line else {
        panic!("not a line");
    };
    (pos(sketch, *start), pos(sketch, *end))
}

fn arc_radius(sketch: &Sketch, arc: &SketchEntity) -> (Point2D, f64) {
    let SketchEntity::Arc { center, start, .. } = arc else {
        panic!("not an arc");
    };
    let c = pos(sketch, *center);
    (c, c.distance(pos(sketch, *start)))
}

/// Distance from `p` to the infinite line through `a` and `b`.
fn to_line(p: Point2D, (a, b): (Point2D, Point2D)) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    (dx * (p.y - a.y) - dy * (p.x - a.x)).abs() / dx.hypot(dy)
}

#[test]
fn every_variant_adds_only_constraints_that_take_freedom() {
    let shapes: [(SketchTool, &[(f64, f64)]); 9] = [
        (SketchTool::CenterRectangle, &[(2.0, 1.0), (3.0, 1.7)]),
        (
            SketchTool::ThreePointRectangle,
            &[(1.0, 1.0), (2.0, 1.4), (1.7, 2.3)],
        ),
        (SketchTool::TwoPointCircle, &[(1.0, 1.0), (2.0, 1.4)]),
        (
            SketchTool::ThreePointCircle,
            &[(1.0, 1.0), (2.0, 1.4), (1.2, 2.3)],
        ),
        (SketchTool::CenterArc, &[(1.0, 1.0), (2.0, 1.4), (0.5, 2.3)]),
        (SketchTool::TangentArc, &[(2.0, 1.0), (3.0, 2.0)]),
        (SketchTool::Slot, &[(1.0, 1.0), (3.0, 1.6), (2.0, 2.0)]),
        (SketchTool::Polygon, &[(3.0, 1.0), (2.0, 1.0)]),
        (SketchTool::CircumscribedPolygon, &[(3.0, 1.0), (2.0, 1.4)]),
    ];
    for (tool, clicks) in shapes {
        let mut sketch = Sketch::default();
        draw(SketchTool::Line, &mut sketch, &[(1.0, 1.0), (2.0, 1.0)]);
        let (before, entities) = (sketch.constraints.len(), sketch.entities.len());
        draw(tool, &mut sketch, clicks);
        assert!(sketch.entities.len() > entities, "{tool:?} draws");
        for (id, constraint) in &sketch.constraints[before..] {
            let mut without = sketch.clone();
            without.constraints.retain(|(i, _)| i != id);
            let add = SketchChange::AddConstraint {
                id: *id,
                constraint: constraint.clone(),
            };
            assert_eq!(
                takes_freedom(&without, &add),
                Some(true),
                "{tool:?} adds {constraint:?} that the others imply"
            );
        }
    }
}

#[test]
fn every_tool_draws_with_its_second_click_level_or_upright_to_the_first() {
    let third = [
        (SketchTool::ThreePointRectangle, true),
        (SketchTool::Slot, true),
        (SketchTool::Arc, true),
        (SketchTool::CenterArc, true),
        (SketchTool::ThreePointCircle, true),
        (SketchTool::Ellipse, true),
        (SketchTool::TwoPointCircle, false),
        (SketchTool::Circle, false),
        (SketchTool::Polygon, false),
        (SketchTool::CircumscribedPolygon, false),
        (SketchTool::Line, false),
    ];
    // Beside the origin, on it, then square to and along the slanted line it starts on.
    for (first, second, last) in [
        ((1.0, 1.0), (3.0, 1.02), (2.2, 2.0)),
        ((1.0, 1.0), (1.02, 3.0), (2.2, 2.0)),
        ((0.0, 0.0), (2.0, 0.02), (1.2, 1.0)),
        ((0.0, 0.0), (0.02, 2.0), (1.0, 1.2)),
        ((-3.0, -4.0), (-2.4, -2.8), (-1.8, -4.0)),
        ((-3.0, -4.0), (-1.0, -5.0), (-1.8, -4.0)),
    ] {
        for (tool, three) in third {
            let mut sketch = Sketch::default();
            draw(SketchTool::Line, &mut sketch, &[(-5.0, -3.0), (-3.0, -4.0)]);
            let before = sketch.entities.len();
            let clicks = [first, second, last];
            draw(tool, &mut sketch, &clicks[..if three { 3 } else { 2 }]);
            assert!(
                sketch.entities.len() > before,
                "{tool:?} draws nothing from {first:?} over {second:?}"
            );
        }
    }
}

#[test]
fn a_level_slot_and_rectangle_side_stay_level_and_upright_ones_upright() {
    for tool in [SketchTool::Slot, SketchTool::ThreePointRectangle] {
        for (second, level) in [((3.0, 1.02), true), ((1.02, 3.0), false)] {
            let mut sketch = Sketch::default();
            draw(tool, &mut sketch, &[(1.0, 1.0), second, (2.2, 2.0)]);
            let (id, first_line) = entities(&sketch, is_line)[0].clone();
            let held = sketch.constraints.iter().any(|(_, c)| match c {
                SketchConstraint::Horizontal { line } => level && *line == id,
                SketchConstraint::Vertical { line } => !level && *line == id,
                _ => false,
            });
            assert!(held, "{tool:?} holds its first line, level: {level}");
            let (a, b) = ends(&sketch, &first_line);
            let off = if level { a.y - b.y } else { a.x - b.x };
            assert!(off.abs() < 1e-9, "{tool:?} is off by {off}");
        }
    }
}

#[test]
fn a_center_rectangle_keeps_its_center_when_a_corner_is_dragged() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::CenterRectangle,
        &mut sketch,
        &[(0.0, 0.0), (1.0, 0.6)],
    );
    let corner = point_at(&sketch, 1.0, 0.6);
    let opposite = point_at(&sketch, -1.0, -0.6);
    let moved = dragged(&sketch, corner, 1.5, 1.0);
    assert!(pos(&moved, corner).distance(Point2D::new(1.5, 1.0)) < 1e-6);
    assert!(pos(&moved, opposite).distance(Point2D::new(-1.5, -1.0)) < 1e-6);
}

#[test]
fn a_three_point_rectangle_stays_square_cornered_when_dragged() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::ThreePointRectangle,
        &mut sketch,
        &[(1.0, 1.0), (2.0, 1.4), (1.7, 2.3)],
    );
    let corner = point_at(&sketch, 2.0, 1.4);
    let moved = dragged(&sketch, corner, 2.3, 1.2);
    let lines: Vec<(Point2D, Point2D)> = entities(&moved, is_line)
        .iter()
        .map(|(_, l)| ends(&moved, l))
        .collect();
    assert_eq!(lines.len(), 4);
    for pair in lines.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let along = (a.1.x - a.0.x).mul_add(b.1.x - b.0.x, (a.1.y - a.0.y) * (b.1.y - b.0.y));
        assert!(along.abs() < 1e-6, "neighboring sides stay square");
    }
}

#[test]
fn a_two_point_circle_passes_through_the_point_it_starts_on() {
    let mut sketch = Sketch::default();
    sketch.apply_change(SketchChange::AddPoint {
        id: Uuid::from_u128(1),
        point: modeling_module::operation::sketch::SketchPoint {
            pos: Point2D::new(1.0, 1.0),
            fixed: false,
        },
    });
    let drawn = draw(
        SketchTool::TwoPointCircle,
        &mut sketch,
        &[(1.02, 1.0), (3.0, 1.0)],
    );
    let (circle, _) = entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. }))[0].clone();
    assert!(drawn.iter().any(|c| matches!(
        c,
        SketchChange::AddConstraint {
            constraint: SketchConstraint::PointOnEntity { point, entity },
            ..
        } if *point == Uuid::from_u128(1) && *entity == circle
    )));
    assert_eq!(sketch.points.len(), 2, "only the center joins the point");
}

#[test]
fn a_three_point_circle_centers_on_its_clicks() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::ThreePointCircle,
        &mut sketch,
        &[(2.0, 1.0), (1.0, 2.0), (0.0, 1.0)],
    );
    let (_, circle) = entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. }))[0].clone();
    let SketchEntity::Circle { center, radius } = circle else {
        unreachable!("filtered to circles");
    };
    assert!(pos(&sketch, center).distance(Point2D::new(1.0, 1.0)) < 1e-9);
    assert!((radius - 1.0).abs() < 1e-9);
}

#[test]
fn a_three_point_circle_ignores_a_repeated_click() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::ThreePointCircle,
        &mut sketch,
        &[(2.0, 1.0), (2.0, 1.0), (1.0, 2.0), (0.0, 1.0)],
    );
    assert_eq!(
        entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. })).len(),
        1
    );
}

#[test]
fn a_center_arc_runs_the_way_the_cursor_turned() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let tool = SketchTool::CenterArc;
    let mut drawn = sketch.clone();
    for click in [(1.0, 1.0), (2.0, 1.0)] {
        let out = tool_click(tool, &mut state, at(click.0, click.1), &drawn);
        for change in out.changes {
            drawn.apply_change(change);
        }
    }
    for hover in [(1.7, 0.3), (1.0, 0.0), (0.3, 0.3)] {
        tool_hover(tool, &mut state, at(hover.0, hover.1), &drawn);
    }
    for change in tool_click(tool, &mut state, at(0.0, 1.0), &drawn).changes {
        drawn.apply_change(change);
    }
    let (_, arc) = entities(&drawn, is_arc)[0].clone();
    let SketchEntity::Arc { start, end, .. } = arc else {
        unreachable!("filtered to arcs");
    };
    assert!(pos(&drawn, start).distance(Point2D::new(0.0, 1.0)) < 1e-9);
    assert!(pos(&drawn, end).distance(Point2D::new(2.0, 1.0)) < 1e-9);
}

#[test]
fn a_tapped_center_arc_takes_the_shorter_way() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::CenterArc,
        &mut sketch,
        &[(1.0, 1.0), (2.0, 1.0), (1.0, 0.0)],
    );
    let (_, arc) = entities(&sketch, is_arc)[0].clone();
    let SketchEntity::Arc { start, .. } = arc else {
        unreachable!("filtered to arcs");
    };
    assert!(pos(&sketch, start).distance(Point2D::new(1.0, 0.0)) < 1e-9);
}

#[test]
fn a_tangent_arc_stays_tangent_to_its_line_when_dragged() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Line, &mut sketch, &[(1.0, 1.0), (2.0, 1.0)]);
    draw(
        SketchTool::TangentArc,
        &mut sketch,
        &[(2.0, 1.0), (3.0, 2.0)],
    );
    let (_, arc) = entities(&sketch, is_arc)[0].clone();
    let (center, radius) = arc_radius(&sketch, &arc);
    assert!(center.distance(Point2D::new(2.0, 2.0)) < 1e-9);
    assert!((radius - 1.0).abs() < 1e-9);
    let end = point_at(&sketch, 3.0, 2.0);
    let moved = dragged(&sketch, end, 3.4, 2.6);
    let (_, line) = entities(&moved, is_line)[0].clone();
    let (center, radius) = arc_radius(&moved, &arc);
    assert!((to_line(center, ends(&moved, &line)) - radius).abs() < 1e-6);
}

#[test]
fn a_tangent_arc_starts_only_on_a_curve_end() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Line, &mut sketch, &[(1.0, 1.0), (2.0, 1.0)]);
    let drawn = draw(
        SketchTool::TangentArc,
        &mut sketch,
        &[(1.5, 2.0), (3.0, 2.0)],
    );
    assert!(drawn.is_empty());
}

#[test]
fn a_slot_keeps_equal_tangent_arcs_when_a_center_is_dragged() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::Slot,
        &mut sketch,
        &[(1.0, 1.0), (3.0, 1.6), (2.0, 2.0)],
    );
    let second = point_at(&sketch, 3.0, 1.6);
    let moved = dragged(&sketch, second, 3.5, 2.4);
    let radii: Vec<(Point2D, f64)> = entities(&moved, is_arc)
        .iter()
        .map(|(_, a)| arc_radius(&moved, a))
        .collect();
    assert!((radii[0].1 - radii[1].1).abs() < 1e-6);
    let curves: Vec<(Point2D, Point2D)> = entities(&moved, is_line)
        .iter()
        .filter(|(id, _)| !moved.construction.contains(id))
        .map(|(_, l)| ends(&moved, l))
        .collect();
    assert_eq!(curves.len(), 2);
    for line in curves {
        for (center, radius) in &radii {
            assert!((to_line(*center, line) - radius).abs() < 1e-6);
        }
    }
    assert_ne!(pos(&moved, second), Point2D::new(3.0, 1.6));
}

fn automatic_tangents(sketch: &Sketch) -> Vec<SketchConstraint> {
    sketch
        .constraints
        .iter()
        .filter(|(id, c)| sketch.is_automatic(*id) && matches!(c, SketchConstraint::Tangent { .. }))
        .map(|(_, c)| c.clone())
        .collect()
}

#[test]
fn a_circle_rim_clicked_on_a_line_where_it_touches_it_is_tangent() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Line, &mut sketch, &[(-1.0, 0.5), (4.0, 0.5)]);
    let line = entities(&sketch, is_line)[0].0;
    let mut touching = sketch.clone();
    draw(
        SketchTool::Circle,
        &mut touching,
        &[(1.0, 1.5), (1.05, 0.5)],
    );
    let circle = entities(&touching, |e| matches!(e, SketchEntity::Circle { .. }))[0].0;
    assert_eq!(
        automatic_tangents(&touching),
        [SketchConstraint::Tangent {
            a: line,
            b: circle,
            internal: false
        }]
    );
    let mut crossing = sketch;
    draw(SketchTool::Circle, &mut crossing, &[(1.0, 1.5), (1.3, 0.5)]);
    assert!(automatic_tangents(&crossing).is_empty());
}

#[test]
fn a_three_point_circle_completed_on_a_circle_where_it_touches_it_is_tangent() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Circle, &mut sketch, &[(1.0, 1.0), (1.5, 1.0)]);
    let inner = entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. }))[0].0;
    draw(
        SketchTool::ThreePointCircle,
        &mut sketch,
        &[(2.5, 2.0), (3.5, 1.0), (1.5, 1.01)],
    );
    let outer = entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. }))
        .into_iter()
        .map(|(id, _)| id)
        .find(|id| *id != inner)
        .expect("the second circle is drawn");
    assert_eq!(
        automatic_tangents(&sketch),
        [SketchConstraint::Tangent {
            a: inner,
            b: outer,
            internal: false
        }]
    );
}

#[test]
fn an_arc_leaving_the_end_of_an_arc_along_it_is_tangent_to_it() {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let mut sketch = Sketch::default();
    draw(
        SketchTool::Arc,
        &mut sketch,
        &[(1.0, 1.0), (2.0, 2.0), (2.0 - half, 1.0 + half)],
    );
    let first = entities(&sketch, is_arc)[0].0;
    draw(
        SketchTool::Arc,
        &mut sketch,
        &[(2.0, 2.0), (3.0, 3.0), (2.0 + half, 3.0 - half)],
    );
    let second = entities(&sketch, is_arc)
        .into_iter()
        .map(|(id, _)| id)
        .find(|id| *id != first)
        .expect("the second arc is drawn");
    assert_eq!(
        automatic_tangents(&sketch),
        [SketchConstraint::Tangent {
            a: first,
            b: second,
            internal: false
        }]
    );
}

#[test]
fn a_circle_drawn_inside_a_circle_touching_its_rim_is_tangent_from_inside() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Circle, &mut sketch, &[(2.0, 2.0), (3.0, 2.0)]);
    let outer = entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. }))[0].0;
    draw(SketchTool::Circle, &mut sketch, &[(2.5, 2.0), (2.99, 2.0)]);
    let inner = entities(&sketch, |e| matches!(e, SketchEntity::Circle { .. }))
        .into_iter()
        .map(|(id, _)| id)
        .find(|id| *id != outer)
        .expect("the second circle is drawn");
    assert_eq!(
        automatic_tangents(&sketch),
        [SketchConstraint::Tangent {
            a: outer,
            b: inner,
            internal: true
        }]
    );
}

#[test]
fn a_big_circle_grazing_a_small_one_is_judged_at_the_small_radius() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Circle, &mut sketch, &[(1.0, 1.0), (1.3, 1.0)]);
    let angle = 4.0_f64.to_radians();
    let at = (
        0.3f64.mul_add(angle.cos(), 1.0),
        0.3f64.mul_add(angle.sin(), 1.0),
    );
    draw(SketchTool::Circle, &mut sketch, &[(6.3, 1.0), at]);
    assert_eq!(
        automatic_tangents(&sketch).len(),
        1,
        "{:?}",
        sketch.constraints
    );
}

#[test]
fn a_center_arc_ending_on_a_line_stays_on_it() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Line, &mut sketch, &[(-1.0, 0.5), (3.0, 0.5)]);
    let line = entities(&sketch, is_line)[0].0;
    draw(
        SketchTool::CenterArc,
        &mut sketch,
        &[(1.0, 1.0), (2.0, 1.0), (0.13, 0.52)],
    );
    let (_, arc) = entities(&sketch, is_arc)[0].clone();
    let SketchEntity::Arc { start, end, .. } = arc else {
        unreachable!("filtered to arcs");
    };
    let on_line = |p: Uuid| {
        sketch.constraints.iter().any(|(_, c)| {
            matches!(c, SketchConstraint::PointOnEntity { point, entity } if *point == p && *entity == line)
        })
    };
    assert!(on_line(start) || on_line(end), "{:?}", sketch.constraints);
}

#[test]
fn a_drawn_polygon_stays_regular_under_a_corner_drag_and_deletes_whole() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    state.polygon_sides = 5;
    for (x, y) in [(1.0, 1.0), (3.0, 1.0)] {
        for change in tool_click(SketchTool::Polygon, &mut state, at(x, y), &sketch).changes {
            sketch.apply_change(change);
        }
    }
    let (id, polygon) = *sketch.polygons.first().expect("the tool drew a polygon");
    assert_eq!(polygon.sides, 5);
    let corner = point_at(&sketch, 3.0, 1.0);
    let turned = sketch
        .points
        .iter()
        .map(|(p, _)| *p)
        .find(|p| sketch.turned_corners().contains(p))
        .expect("the polygon has turned corners");
    let moved = dragged(&sketch, turned, 0.5, 2.5);
    let center = pos(&moved, polygon.center);
    let radius = center.distance(pos(&moved, corner));
    assert!(pos(&moved, turned).distance(Point2D::new(0.5, 2.5)) < 1e-6);
    for p in moved.turned_corners() {
        assert!((center.distance(pos(&moved, p)) - radius).abs() < 1e-6);
    }
    let side = moved
        .entities
        .iter()
        .find(|(e, _)| moved.polygon_of(*e).is_some())
        .map(|(e, _)| *e)
        .expect("the polygon has sides");
    assert_eq!(
        delete_changes(&moved, &[SketchPick::Entity(side)]),
        vec![SketchChange::DeletePolygon { id }]
    );
}

#[test]
fn a_circumscribed_side_click_snaps_onto_a_point() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::CircumscribedPolygon,
        &mut sketch,
        &[(2.0, 0.0), (0.05, 0.03)],
    );
    let (id, _) = *sketch.polygons.first().expect("the tool drew a polygon");
    let circle = polygon_part(id, PolygonPart::Circle);
    let Some((_, SketchEntity::Circle { radius, .. })) =
        sketch.entities.iter().find(|(e, _)| *e == circle)
    else {
        panic!("the polygon has its circle");
    };
    assert!((radius - 2.0).abs() < 1e-9, "the side touches the origin");
}

#[test]
fn a_small_circumscribed_polygon_takes_clicks_on_its_sides_over_its_circle() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::CircumscribedPolygon,
        &mut sketch,
        &[(0.0, 0.0), (11.5, 0.0)],
    );
    let part_at = |x: f64, y: f64| match snap(&sketch, Point2D::new(x, y), 4.0, false, &NoProject) {
        Snap::OnEntity(id, _) => sketch.polygon_of(id).map(|(_, part)| part),
        _ => None,
    };
    for y in [0.0, -3.32] {
        assert!(
            matches!(part_at(11.25, y), Some(PolygonPart::Side(_))),
            "a click 1 px inside the side at y = {y} takes the side"
        );
    }
    assert_eq!(part_at(10.81, 3.93), Some(PolygonPart::Circle));
}

#[test]
fn a_point_click_on_a_line_middle_adds_a_lone_midpoint_and_keeps_the_tool() {
    let mut sketch = Sketch::default();
    draw(SketchTool::Line, &mut sketch, &[(1.0, 1.0), (3.0, 1.0)]);
    let out = tool_click(
        SketchTool::Point,
        &mut ToolState::default(),
        at(2.0, 1.03),
        &sketch,
    );
    assert!(out.committed && !out.finished, "{out:?}");
    for change in &out.changes {
        sketch.apply_change(change.clone());
    }
    let [point] = sketch.lone_points()[..] else {
        panic!("one lone point: {:?}", sketch.lone_points());
    };
    assert!(sketch
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Midpoint { point: p, .. } if *p == point)));
}

#[test]
fn a_center_rectangle_center_is_not_a_lone_point() {
    let mut sketch = Sketch::default();
    draw(
        SketchTool::CenterRectangle,
        &mut sketch,
        &[(2.0, 1.0), (3.0, 1.7)],
    );
    point_at(&sketch, 2.0, 1.0);
    assert!(sketch.lone_points().is_empty());
}
