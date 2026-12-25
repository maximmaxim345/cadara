use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    projected_point_ids, DistanceAxis, Point2D, Sketch, SketchEntity, SketchPoint,
};
use modeling_workspace::viewport::sketch_mode::tessellate_entity;
use uuid::Uuid;

fn pt(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

fn circle_sketch() -> Sketch {
    circle_at(Point2D::new(1.0, 2.0), 0.5)
}

#[test]
fn circle_tessellation_closes_the_loop() {
    let polyline = tessellate_entity(&circle_sketch(), Uuid::from_u128(11), &[], &[]).unwrap();
    assert_eq!(polyline.len(), 65, "64 segments need 65 points");
    let first = polyline.first().unwrap();
    let last = polyline.last().unwrap();
    assert!((first.x - last.x).abs() < 1e-9 && (first.y - last.y).abs() < 1e-9);
}

#[test]
fn override_moves_only_affected_polylines() {
    let mut sketch = circle_sketch();
    sketch.points.push((Uuid::from_u128(2), pt(0.0, 0.0)));
    sketch.points.push((Uuid::from_u128(3), pt(1.0, 0.0)));
    sketch.entities.push((
        Uuid::from_u128(12),
        SketchEntity::Line {
            start: Uuid::from_u128(2),
            end: Uuid::from_u128(3),
        },
    ));

    let moved = [(Uuid::from_u128(3), Point2D::new(2.0, 5.0))];
    let line = tessellate_entity(&sketch, Uuid::from_u128(12), &moved, &[]).unwrap();
    assert_eq!(line[1], Point2D::new(2.0, 5.0));
    // The circle does not reference the moved point and stays put.
    let circle_before = tessellate_entity(&sketch, Uuid::from_u128(11), &[], &[]).unwrap();
    let circle_after = tessellate_entity(&sketch, Uuid::from_u128(11), &moved, &[]).unwrap();
    assert_eq!(circle_before, circle_after);
}

use glam::Vec3;
use modeling_module::operation::sketch::{Plane, ResolvedFrame};
use modeling_workspace::viewport::picking::Ray;
use modeling_workspace::viewport::sketch_mode::{cursor_on_plane, snap, Snap};

#[test]
fn cursor_on_plane_round_trips_lift() {
    let p2d = Point2D::new(0.7, -0.3);
    for plane in [Plane::XY, Plane::YZ, Plane::XZ] {
        let world = ResolvedFrame::world(plane).lift(p2d);
        let target = Vec3::new(world.x() as f32, world.y() as f32, world.z() as f32);
        let origin = target
            + match plane {
                Plane::XY => Vec3::Z,
                Plane::YZ => Vec3::X,
                Plane::XZ => Vec3::Y,
            } * 5.0;
        let ray = Ray {
            origin,
            dir: (target - origin).normalize(),
        };
        let mapped =
            cursor_on_plane(&ray, &ResolvedFrame::world(plane)).expect("ray hits the plane");
        assert!(
            (mapped.x - p2d.x).abs() < 1e-5 && (mapped.y - p2d.y).abs() < 1e-5,
            "{plane:?}: {mapped:?}"
        );
    }
}

#[test]
fn snapping_prefers_points_within_radius() {
    let mut sketch = circle_sketch();
    sketch.points.push((Uuid::from_u128(2), pt(0.0, 0.0)));
    sketch.points.push((Uuid::from_u128(3), pt(1.0, 0.0)));
    sketch.entities.push((
        Uuid::from_u128(12),
        SketchEntity::Line {
            start: Uuid::from_u128(2),
            end: Uuid::from_u128(3),
        },
    ));
    // 100 px per world unit: point radius 0.1, entity radius 0.06.
    let px = 100.0;

    // Exactly on the endpoint.
    assert_eq!(
        snap(&sketch, Point2D::new(1.0, 0.0), px, false, &NoProject),
        Snap::Point(Uuid::from_u128(3), Point2D::new(1.0, 0.0))
    );
    // Near the endpoint AND on the line: the point wins.
    assert!(matches!(
        snap(&sketch, Point2D::new(0.95, 0.0), px, false, &NoProject),
        Snap::Point(id, _) if id == Uuid::from_u128(3)
    ));
    // On the line, far from both endpoints.
    assert!(matches!(
        snap(&sketch, Point2D::new(0.5, 0.03), px, false, &NoProject),
        Snap::OnEntity(id, p) if id == Uuid::from_u128(12) && p.y.abs() < 1e-9
    ));
    // 11 px away from everything: free.
    assert!(matches!(
        snap(&sketch, Point2D::new(0.5, 0.11), px, false, &NoProject),
        Snap::Free(_)
    ));
}

/// A circle of `radius` around `center` with its center point 1 and the circle 11.
fn circle_at(center: Point2D, radius: f64) -> Sketch {
    Sketch {
        points: vec![(Uuid::from_u128(1), pt(center.x, center.y))],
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

fn snaps_to(snap: &Snap, id: u128) -> bool {
    matches!(snap, Snap::Point(i, _) | Snap::OnEntity(i, _) if *i == Uuid::from_u128(id))
}

#[test]
fn a_small_circle_takes_a_click_on_its_rim_outside_its_center_dot() {
    // 10 px per world unit: a 6 px circle lies inside its center's 10 px point radius.
    let sketch = circle_at(Point2D::new(1.0, 2.0), 0.6);
    assert!(snaps_to(
        &snap(&sketch, Point2D::new(1.6, 2.0), 10.0, false, &NoProject),
        11
    ));
    assert!(
        snaps_to(
            &snap(&sketch, Point2D::new(1.4, 2.0), 10.0, false, &NoProject),
            1
        ),
        "4 px off the center lies on its dot, though nearer the rim"
    );
}

#[test]
fn a_rim_within_its_center_dot_takes_a_click_that_passes_over_points() {
    use modeling_workspace::viewport::sketch_mode::curve_snap;
    // 10 px per world unit: a 4 px rim lies inside its center's 5 px dot.
    let sketch = circle_at(Point2D::new(1.0, 2.0), 0.4);
    let rim = Point2D::new(1.4, 2.0);
    assert!(snaps_to(&curve_snap(&sketch, rim, 10.0, &NoProject), 11));
}

#[test]
fn a_finger_takes_the_center_of_a_small_circle_from_its_rim() {
    let sketch = circle_at(Point2D::new(1.0, 2.0), 0.6);
    assert!(snaps_to(
        &snap(&sketch, Point2D::new(1.6, 2.0), 10.0, true, &NoProject),
        1
    ));
}

#[test]
fn the_smaller_of_concentric_circles_takes_a_click_on_its_rim() {
    let mut sketch = circle_at(Point2D::new(0.0, 0.0), 0.6);
    sketch.points.push((Uuid::from_u128(2), pt(0.0, 0.0)));
    sketch.entities.push((
        Uuid::from_u128(12),
        SketchEntity::Circle {
            center: Uuid::from_u128(2),
            radius: 0.9,
        },
    ));
    for (x, rim) in [(0.6, 11), (0.9, 12)] {
        let hit = snap(&sketch, Point2D::new(x, 0.0), 10.0, false, &NoProject);
        assert!(snaps_to(&hit, rim), "{x}: {hit:?}");
    }
}

#[test]
fn a_rim_around_the_origin_wins_over_the_origin() {
    use modeling_workspace::viewport::sketch_mode::{pick_at, SketchPick};
    let sketch = circle_at(Point2D::new(0.0, 0.0), 0.6);
    let cursor = Point2D::new(0.6, 0.0);
    let hit = snap(&sketch, cursor, 10.0, false, &NoProject);
    assert_eq!(
        pick_at(&sketch, &hit, cursor, 10.0),
        Some(SketchPick::Entity(Uuid::from_u128(11)))
    );
}

#[test]
fn a_drawn_line_wins_over_the_projected_edge_under_it() {
    let fixed = |x: f64, y: f64| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: true,
    };
    let line = |a: u128, b: u128| SketchEntity::Line {
        start: Uuid::from_u128(a),
        end: Uuid::from_u128(b),
    };
    let [start, end, _] = projected_point_ids(Uuid::from_u128(11));
    let sketch = Sketch {
        points: vec![
            (start, fixed(0.0, 0.0)),
            (end, fixed(1.0, 0.0)),
            (Uuid::from_u128(3), pt(0.2, 0.0)),
            (Uuid::from_u128(4), pt(0.6, 0.0)),
        ],
        entities: vec![
            (Uuid::from_u128(11), SketchEntity::Line { start, end }),
            (Uuid::from_u128(12), line(3, 4)),
        ],
        ..Sketch::default()
    };
    assert!(matches!(
        snap(&sketch, Point2D::new(0.4, 0.03), 100.0, false, &NoProject),
        Snap::OnEntity(id, _) if id == Uuid::from_u128(12)
    ));
    assert!(matches!(
        snap(&sketch, Point2D::new(0.8, 0.03), 100.0, false, &NoProject),
        Snap::OnEntity(id, _) if id == Uuid::from_u128(11)
    ));
}

use modeling_module::operation::sketch::{SketchChange, SketchConstraint};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::sketch_mode::{tool_click, Cursor, ToolState};

fn apply_all(sketch: &mut Sketch, changes: &[SketchChange]) {
    for change in changes {
        sketch.apply_change(change.clone());
    }
}

/// A click at (`x`, `y`) offset off the origin and axes, zoomed in so far that only exact hits snap to points and curves.
fn free(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x + 0.3, y + 0.2),
        px_per_world: 1e6,
    }
}

#[test]
fn line_chain_shares_points() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let mut all: Vec<SketchChange> = Vec::new();

    let first = tool_click(SketchTool::Line, &mut state, free(0.0, 0.0), &sketch);
    assert!(first.changes.is_empty() && !first.committed);
    for click in [free(1.0, 0.5), free(2.0, 0.0)] {
        let out = tool_click(SketchTool::Line, &mut state, click, &sketch);
        assert!(out.committed);
        apply_all(&mut sketch, &out.changes);
        all.extend(out.changes);
    }

    // 3 points, 2 lines, the middle point shared between the segments.
    assert_eq!(sketch.points.len(), 3);
    assert_eq!(sketch.entities.len(), 2);
    let (_, SketchEntity::Line { end: end0, .. }) = &sketch.entities[0] else {
        panic!("line expected")
    };
    let (_, SketchEntity::Line { start: start1, .. }) = &sketch.entities[1] else {
        panic!("line expected")
    };
    assert_eq!(end0, start1, "chained segments share the middle point");
    assert_eq!(
        all.iter()
            .filter(|c| matches!(c, SketchChange::AddPoint { .. }))
            .count(),
        3
    );
}

#[test]
fn an_undone_chain_segment_continues_the_chain_from_its_start() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, free(0.0, 0.0), &sketch);
    let mut undone = sketch.clone();
    for click in [free(1.0, 0.5), free(2.0, 0.0)] {
        undone = sketch.clone();
        let out = tool_click(SketchTool::Line, &mut state, click, &sketch);
        apply_all(&mut sketch, &out.changes);
    }

    state.forget_missing(&undone);
    let next = tool_click(SketchTool::Line, &mut state, free(3.0, 1.0), &undone);
    apply_all(&mut undone, &next.changes);

    let (_, SketchEntity::Line { end: middle, .. }) = &undone.entities[0] else {
        panic!("line expected")
    };
    let (_, SketchEntity::Line { start, .. }) = &undone.entities[1] else {
        panic!("line expected")
    };
    assert_eq!(
        start, middle,
        "the next segment starts where the undone one did"
    );
}

#[test]
fn an_undone_first_segment_restarts_the_chain() {
    let empty = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, free(0.0, 0.0), &empty);
    let _ = tool_click(SketchTool::Line, &mut state, free(1.0, 0.5), &empty);

    state.forget_missing(&empty);
    let next = tool_click(SketchTool::Line, &mut state, free(2.0, 0.0), &empty);

    assert!(next.changes.is_empty() && !next.committed);
    assert!(state.chain_start.is_none());
}

#[test]
fn a_shape_started_on_a_curve_that_is_gone_restarts() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for click in [free(0.0, 0.0), free(10.0, 4.0)] {
        let out = tool_click(SketchTool::Line, &mut state, click, &sketch);
        apply_all(&mut sketch, &out.changes);
    }
    state.end_chain();
    let _ = tool_click(SketchTool::Circle, &mut state, free(5.0, 2.0), &sketch);
    assert!(
        state.pending[0]
            .changes
            .iter()
            .any(|c| matches!(c, SketchChange::AddConstraint { .. })),
        "the center snaps onto the line"
    );
    state.forget_missing(&sketch);
    assert_eq!(state.pending.len(), 1, "the line is still there");

    state.forget_missing(&Sketch::default());

    assert!(state.pending.is_empty());
}

#[test]
fn clicks_that_only_give_a_place_stay_toward_their_shape() {
    let sketch = Sketch::default();
    let clicks = [
        (
            SketchTool::ThreePointCircle,
            vec![(20.0, 12.0), (35.0, 12.0)],
        ),
        (
            SketchTool::EllipticalArc,
            vec![(20.0, 12.0), (35.0, 12.0), (20.0, 20.0), (36.0, 13.0)],
        ),
    ];
    for (tool, clicks) in clicks {
        let mut state = ToolState::default();
        for (done, (x, y)) in clicks.into_iter().enumerate() {
            let _ = tool_click(tool, &mut state, free(x, y), &sketch);
            state.forget_missing(&sketch);
            assert_eq!(state.pending.len(), done + 1, "{tool:?}");
        }
    }
}

#[test]
fn closing_click_reuses_snapped_point() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, free(0.0, 0.0), &sketch);
    let out = tool_click(SketchTool::Line, &mut state, free(2.0, 0.1), &sketch);
    apply_all(&mut sketch, &out.changes);
    let out = tool_click(SketchTool::Line, &mut state, free(1.0, 2.0), &sketch);
    assert!(!out.finished, "an open chain keeps the tool");
    apply_all(&mut sketch, &out.changes);
    // Close the triangle by snapping onto the first point.
    let close = tool_click(
        SketchTool::Line,
        &mut state,
        Cursor {
            pos: sketch.points[0].1.pos,
            px_per_world: 1e6,
        },
        &sketch,
    );
    assert!(
        !close
            .changes
            .iter()
            .any(|c| matches!(c, SketchChange::AddPoint { .. })),
        "closing click must not add a point"
    );
    assert!(close.finished, "closing the chain hands back to Select");
    assert!(state.pending.is_empty() && state.chain_start.is_none());
    apply_all(&mut sketch, &close.changes);
    assert_eq!(sketch.points.len(), 3);
    assert_eq!(sketch.entities.len(), 3);
}

#[test]
fn a_click_on_the_chain_end_hands_back_to_select() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    line_click(&mut sketch, &mut state, free(0.0, 0.0));
    line_click(&mut sketch, &mut state, free(2.0, 0.0));
    let end = at_point(&sketch, 1);
    let out = tool_click(SketchTool::Line, &mut state, end, &sketch);
    assert!(out.finished && out.changes.is_empty());
    assert!(state.chain_end().is_none());
}

/// Clicks the Line tool at `cursor` and applies what it commits.
fn line_click(sketch: &mut Sketch, state: &mut ToolState, cursor: Cursor) {
    let out = tool_click(SketchTool::Line, state, cursor, sketch);
    apply_all(sketch, &out.changes);
}

fn at_point(sketch: &Sketch, index: usize) -> Cursor {
    Cursor {
        pos: sketch.points[index].1.pos,
        px_per_world: 1e6,
    }
}

#[test]
fn a_chain_ends_on_a_free_end_it_joins_through_other_curves() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    line_click(&mut sketch, &mut state, free(0.0, 0.0));
    line_click(&mut sketch, &mut state, free(2.0, 0.0));
    line_click(&mut sketch, &mut state, free(2.0, 2.0));
    let mut state = ToolState::default();
    let point = at_point(&sketch, 2);
    line_click(&mut sketch, &mut state, point);
    line_click(&mut sketch, &mut state, free(0.0, 2.0));
    assert!(state.chain_start.is_some());

    let point = at_point(&sketch, 0);
    line_click(&mut sketch, &mut state, point);

    assert!(state.pending.is_empty() && state.chain_start.is_none());
    assert_eq!(sketch.entities.len(), 4);
}

#[test]
fn a_chain_goes_on_through_a_corner_of_a_closed_loop() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for (x, y) in [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0)] {
        line_click(&mut sketch, &mut state, free(x, y));
    }
    let point = at_point(&sketch, 0);
    line_click(&mut sketch, &mut state, point);
    let mut state = ToolState::default();
    let point = at_point(&sketch, 0);
    line_click(&mut sketch, &mut state, point);
    line_click(&mut sketch, &mut state, free(1.2, 0.4));

    let point = at_point(&sketch, 1);
    line_click(&mut sketch, &mut state, point);

    assert_eq!(state.pending.len(), 1, "the chain goes on from the corner");
}

#[test]
fn a_chain_goes_on_through_a_corner_joined_by_coincident() {
    let id = Uuid::from_u128;
    let mut sketch = Sketch {
        points: vec![
            (id(1), pt(0.0, 0.0)),
            (id(2), pt(2.0, 0.0)),
            (id(3), pt(2.0, 0.0)),
            (id(4), pt(2.0, 2.0)),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Line {
                    start: id(1),
                    end: id(2),
                },
            ),
            (
                id(12),
                SketchEntity::Line {
                    start: id(3),
                    end: id(4),
                },
            ),
        ],
        constraints: vec![(id(21), SketchConstraint::Coincident { a: id(2), b: id(3) })],
        ..Sketch::default()
    };
    let mut state = ToolState::default();
    let point = at_point(&sketch, 3);
    line_click(&mut sketch, &mut state, point);
    line_click(&mut sketch, &mut state, free(0.5, 1.5));

    let point = at_point(&sketch, 1);
    line_click(&mut sketch, &mut state, point);

    assert_eq!(state.pending.len(), 1, "the chain goes on from the corner");
}

/// A projected line from (0, 0) to (0, 2), offset like [`free`].
fn projected_line() -> Sketch {
    let fixed = |x: f64, y: f64| SketchPoint {
        pos: Point2D::new(x + 0.3, y + 0.2),
        fixed: true,
    };
    let [a, b] = [1, 2].map(Uuid::from_u128);
    Sketch {
        points: vec![(a, fixed(0.0, 0.0)), (b, fixed(0.0, 2.0))],
        entities: vec![(Uuid::from_u128(11), SketchEntity::Line { start: a, end: b })],
        ..Sketch::default()
    }
}

#[test]
fn a_chain_ends_on_the_free_end_of_a_projected_line() {
    let mut sketch = projected_line();
    let mut state = ToolState::default();
    let point = at_point(&sketch, 1);
    line_click(&mut sketch, &mut state, point);
    line_click(&mut sketch, &mut state, free(2.0, 1.0));

    let point = at_point(&sketch, 0);
    line_click(&mut sketch, &mut state, point);

    assert!(state.pending.is_empty() && state.chain_start.is_none());
}

#[test]
fn a_chain_started_on_a_projected_end_ends_back_on_it() {
    let mut sketch = projected_line();
    let mut state = ToolState::default();
    let point = at_point(&sketch, 1);
    line_click(&mut sketch, &mut state, point);
    line_click(&mut sketch, &mut state, free(2.0, 1.0));
    line_click(&mut sketch, &mut state, free(2.0, 3.0));

    let point = at_point(&sketch, 1);
    line_click(&mut sketch, &mut state, point);

    assert!(state.pending.is_empty() && state.chain_start.is_none());
}

#[test]
fn rectangle_emits_twelve_changes() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Rectangle, &mut state, free(0.0, 0.0), &sketch);
    let out = tool_click(SketchTool::Rectangle, &mut state, free(2.0, 1.0), &sketch);
    assert!(out.committed);
    assert_eq!(out.changes.len(), 12, "{:#?}", out.changes);
    apply_all(&mut sketch, &out.changes);
    assert_eq!(sketch.points.len(), 4);
    assert_eq!(sketch.entities.len(), 4);
    assert_eq!(sketch.constraints.len(), 4);
    // Every line's endpoints exist and adjacent lines share corners.
    for (_, entity) in &sketch.entities {
        let SketchEntity::Line { start, end } = entity else {
            panic!("rectangle is made of lines")
        };
        assert!(sketch.points.iter().any(|(i, _)| i == start));
        assert!(sketch.points.iter().any(|(i, _)| i == end));
    }
}

#[test]
fn near_horizontal_line_gets_constraint() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, free(0.0, 0.0), &sketch);
    // 1 degree off horizontal.
    let out = tool_click(
        SketchTool::Line,
        &mut state,
        free(2.0, 2.0 * 1.0_f64.to_radians().tan()),
        &sketch,
    );
    assert!(out.changes.iter().any(|c| matches!(
        c,
        SketchChange::AddConstraint {
            constraint: SketchConstraint::Horizontal { .. },
            ..
        }
    )));
}

#[test]
fn arc_center_matches_circumcenter() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    // Points on the unit circle around (3.3, 4.2).
    let s = free(4.0, 4.0);
    let e = free(3.0, 5.0);
    let m = free(3.0 + 0.5f64.sqrt(), 4.0 + 0.5f64.sqrt());
    let _ = tool_click(SketchTool::Arc, &mut state, s, &sketch);
    let _ = tool_click(SketchTool::Arc, &mut state, e, &sketch);
    let out = tool_click(SketchTool::Arc, &mut state, m, &sketch);
    assert!(out.committed);
    apply_all(&mut sketch, &out.changes);
    let (_, SketchEntity::Arc { center, .. }) = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Arc { .. }))
        .unwrap()
    else {
        panic!("arc expected")
    };
    let center_pos = sketch
        .points
        .iter()
        .find(|(i, _)| i == center)
        .unwrap()
        .1
        .pos;
    assert!(
        (center_pos.x - 3.3).abs() < 1e-9 && (center_pos.y - 4.2).abs() < 1e-9,
        "center: {center_pos:?}"
    );
}

use modeling_module::operation::sketch_solve::{solve_drag, solve_sketch};
use modeling_workspace::viewport::sketch_mode::drag_release_changes;

/// Fully constrained unit square (fixed corner, H/V sides, two dimensions).
fn constrained_square() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut sketch = Sketch {
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(1 + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: i == 0,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    };
    let constraints = [
        SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        },
        SketchConstraint::Horizontal {
            line: Uuid::from_u128(13),
        },
        SketchConstraint::Vertical {
            line: Uuid::from_u128(12),
        },
        SketchConstraint::Vertical {
            line: Uuid::from_u128(14),
        },
    ];
    for (i, c) in constraints.into_iter().enumerate() {
        sketch
            .constraints
            .push((Uuid::from_u128(21 + i as u128), c));
    }
    sketch
}

#[test]
fn drag_emits_moves_only_on_release() {
    let mut sketch = constrained_square();
    // Drag the corner opposite the anchor outward.
    let dragged = Uuid::from_u128(3);
    let preview = solve_drag(&sketch, dragged, Point2D::new(2.0, 1.5), &[], &[])
        .expect("drag solve converges")
        .positions;

    // Nothing changed in the sketch itself during the drag.
    assert_eq!(sketch, constrained_square());

    let changes = drag_release_changes(&sketch, &preview, &[]);
    assert!(!changes.is_empty());
    assert!(changes
        .iter()
        .all(|c| matches!(c, SketchChange::MovePoint { .. })));
    apply_all(&mut sketch, &changes);

    // The square stayed rectangular: re-solving moves nothing further.
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, sketch_solver::SolveStatus::Converged);
    assert!(solved.positions.iter().all(|(id, pos)| {
        let stored = sketch.points.iter().find(|(i, _)| i == id).unwrap().1.pos;
        (stored.x - pos.x).hypot(stored.y - pos.y) < 1e-8
    }));
}

#[test]
fn distance_constraint_moves_points_apart() {
    let mut sketch = Sketch {
        points: vec![
            (
                Uuid::from_u128(1),
                SketchPoint {
                    pos: Point2D::new(0.0, 0.0),
                    fixed: true,
                },
            ),
            (Uuid::from_u128(2), pt(1.0, 0.0)),
        ],
        ..Sketch::default()
    };
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(2),
            value: 2.0,
            axis: DistanceAxis::Aligned,
        },
    });
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, sketch_solver::SolveStatus::Converged);
    apply_all(
        &mut sketch,
        &solved
            .positions
            .iter()
            .map(|(id, pos)| SketchChange::MovePoint { id: *id, pos: *pos })
            .collect::<Vec<_>>(),
    );
    let a = sketch.points[0].1.pos;
    let b = sketch.points[1].1.pos;
    assert!(((a.x - b.x).hypot(a.y - b.y) - 2.0).abs() < 1e-8);
}

#[test]
fn deleting_a_line_drops_only_its_unshared_endpoints() {
    use modeling_workspace::viewport::sketch_mode::{delete_changes, SketchPick};

    let (a, b, c) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
    let (ab, bc) = (Uuid::from_u128(11), Uuid::from_u128(12));
    let mut sketch = Sketch {
        points: vec![(a, pt(0.0, 0.0)), (b, pt(1.0, 0.0)), (c, pt(1.0, 1.0))],
        entities: vec![
            (ab, SketchEntity::Line { start: a, end: b }),
            (bc, SketchEntity::Line { start: b, end: c }),
        ],
        ..Sketch::default()
    };
    let changes = delete_changes(&sketch, &[SketchPick::Entity(ab)]);
    apply_all(&mut sketch, &changes);
    let entities: Vec<Uuid> = sketch.entities.iter().map(|(id, _)| *id).collect();
    let points: Vec<Uuid> = sketch.points.iter().map(|(id, _)| *id).collect();
    assert_eq!(entities, vec![bc]);
    assert_eq!(points, vec![b, c], "the shared corner stays");
}

#[test]
fn deleting_a_point_drops_its_lines_and_their_orphaned_endpoints() {
    use modeling_workspace::viewport::sketch_mode::{delete_changes, SketchPick};

    let (a, b, c) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
    let mut sketch = Sketch {
        points: vec![(a, pt(0.0, 0.0)), (b, pt(1.0, 0.0)), (c, pt(1.0, 1.0))],
        entities: vec![
            (Uuid::from_u128(11), SketchEntity::Line { start: a, end: b }),
            (Uuid::from_u128(12), SketchEntity::Line { start: b, end: c }),
        ],
        ..Sketch::default()
    };
    let changes = delete_changes(&sketch, &[SketchPick::Point(b)]);
    apply_all(&mut sketch, &changes);
    assert!(sketch.entities.is_empty());
    assert!(sketch.points.is_empty(), "no orphaned endpoints remain");
}

#[test]
fn deleting_a_construction_diagonal_keeps_the_fillet_on_its_corners() {
    use modeling_module::operation::sketch::SketchChange;
    use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
    use modeling_workspace::viewport::sketch_mode::{delete_changes, SketchPick};

    let id = Uuid::from_u128;
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)];
    let mut sketch = Sketch {
        points: (1..)
            .zip(corners)
            .map(|(i, (x, y))| (id(i), pt(x, y)))
            .collect(),
        entities: (0..4)
            .map(|i| {
                (
                    id(11 + i),
                    SketchEntity::Line {
                        start: id(1 + i),
                        end: id(1 + (i + 1) % 4),
                    },
                )
            })
            .chain([(15, 1, 3), (16, 2, 4)].map(|(line, start, end)| {
                (
                    id(line),
                    SketchEntity::Line {
                        start: id(start),
                        end: id(end),
                    },
                )
            }))
            .collect(),
        construction: vec![id(15), id(16)],
        ..Sketch::default()
    };
    let picked: Vec<_> = (1..=4)
        .map(|p| {
            sketch
                .corner_at(id(p))
                .expect("construction diagonals are left out")
        })
        .collect();
    let fillet = id(0xf111e7);
    let changes = fillet_changes(&sketch, fillet, &picked, CornerSize::Radius(3.0)).expect("fits");
    for change in changes {
        sketch.apply_change(change);
    }
    let changes = delete_changes(&sketch, &[SketchPick::Entity(id(15))]);
    for change in changes {
        sketch.apply_change(change);
    }
    assert!(sketch.entity(id(15)).is_none());
    assert_eq!(sketch.fillets[0].1.corners.len(), 4);
    sketch.apply_change(SketchChange::DeleteFillet { id: fillet });
    assert!((11..=14).all(|line| sketch.entity(id(line)).is_some()));
}

#[test]
fn the_origin_beats_a_farther_point_in_snap_range() {
    use modeling_module::operation::sketch::ORIGIN;
    use modeling_workspace::viewport::sketch_mode::{pick_at, SketchPick};
    let corner = Uuid::from_u128(5);
    let near_origin = Point2D::new(0.02, 0.0);
    let snapped = Snap::Point(corner, Point2D::new(0.05, 0.0));
    assert_eq!(
        pick_at(&Sketch::default(), &snapped, near_origin, 100.0),
        Some(SketchPick::Point(ORIGIN))
    );
    assert_eq!(
        pick_at(&Sketch::default(), &snapped, Point2D::new(0.05, 0.0), 100.0),
        Some(SketchPick::Point(corner))
    );
}

#[test]
fn a_curve_crossing_an_axis_wins_over_it() {
    use modeling_module::operation::sketch::X_AXIS;
    use modeling_workspace::viewport::sketch_mode::{pick_at, SketchPick};
    let edge = Uuid::from_u128(11);
    let cursor = Point2D::new(1.02, 0.0);
    assert_eq!(
        pick_at(
            &Sketch::default(),
            &Snap::OnEntity(edge, Point2D::new(1.0, 0.0)),
            cursor,
            100.0
        ),
        Some(SketchPick::Entity(edge))
    );
    assert_eq!(
        pick_at(&Sketch::default(), &Snap::Free(cursor), cursor, 100.0),
        Some(SketchPick::Entity(X_AXIS))
    );
}

/// A projected vertical line from (0, -1) to (0, 1) and a user line.
fn projected_and_user_line(from: Point2D, to: Point2D) -> Sketch {
    let fixed = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: true,
    };
    let [a, b, _] = projected_point_ids(Uuid::from_u128(21));
    let [c, d] = [3, 4].map(Uuid::from_u128);
    Sketch {
        points: vec![
            (a, fixed(0.0, -1.0)),
            (b, fixed(0.0, 1.0)),
            (c, pt(from.x, from.y)),
            (d, pt(to.x, to.y)),
        ],
        entities: vec![
            (Uuid::from_u128(21), SketchEntity::Line { start: a, end: b }),
            (Uuid::from_u128(22), SketchEntity::Line { start: c, end: d }),
        ],
        ..Sketch::default()
    }
}

#[test]
fn trim_near_a_projected_line_trims_the_user_line() {
    let sketch = projected_and_user_line(Point2D::new(-2.0, 0.0), Point2D::new(2.0, 0.0));
    let out = tool_click(
        SketchTool::Trim,
        &mut ToolState::default(),
        Cursor {
            pos: Point2D::new(0.03, 0.04),
            px_per_world: 100.0,
        },
        &sketch,
    );
    let trimmed: Vec<Uuid> = out
        .changes
        .iter()
        .filter_map(|c| match c {
            SketchChange::DeleteEntity { id } | SketchChange::SetEntity { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(trimmed, vec![Uuid::from_u128(22)]);
}

#[test]
fn trim_stays_armed_after_a_cut() {
    let sketch = projected_and_user_line(Point2D::new(-2.0, 0.0), Point2D::new(2.0, 0.0));
    let out = tool_click(
        SketchTool::Trim,
        &mut ToolState::default(),
        Cursor {
            pos: Point2D::new(0.03, 0.04),
            px_per_world: 100.0,
        },
        &sketch,
    );
    assert!(out.committed && !out.finished);
}

#[test]
fn extend_near_a_projected_line_extends_the_user_line() {
    let sketch = projected_and_user_line(Point2D::new(-3.0, 0.0), Point2D::new(-0.05, 0.0));
    let out = tool_click(
        SketchTool::Extend,
        &mut ToolState::default(),
        Cursor {
            pos: Point2D::new(-0.02, 0.03),
            px_per_world: 100.0,
        },
        &sketch,
    );
    let [SketchChange::MovePoint { id, pos }] = out.changes.as_slice() else {
        panic!("expected one point move: {:?}", out.changes);
    };
    assert_eq!(*id, Uuid::from_u128(4));
    assert!(pos.x.hypot(pos.y) < 1e-9, "{pos:?}");
}

#[test]
fn trim_and_extend_on_a_circle_leave_a_far_line_alone() {
    let [a, b, c, d, e] = [1, 2, 3, 4, 5].map(Uuid::from_u128);
    let sketch = Sketch {
        points: vec![
            (a, pt(0.0, 0.0)),
            (b, pt(1.0, 0.0)),
            (c, pt(1.0, 3.0)),
            (d, pt(3.0, -1.0)),
            (e, pt(3.0, 1.0)),
        ],
        entities: vec![
            (Uuid::from_u128(11), SketchEntity::Line { start: a, end: b }),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: c,
                    radius: 1.0,
                },
            ),
            (Uuid::from_u128(13), SketchEntity::Line { start: d, end: e }),
        ],
        ..Sketch::default()
    };
    let on_circle = Cursor {
        pos: Point2D::new(1.0, 2.0),
        px_per_world: 100.0,
    };
    let trim = tool_click(
        SketchTool::Trim,
        &mut ToolState::default(),
        on_circle,
        &sketch,
    );
    assert_eq!(
        trim.changes,
        vec![
            SketchChange::DeleteEntity {
                id: Uuid::from_u128(12)
            },
            SketchChange::DeletePoint { id: c },
        ]
    );
    let extend = tool_click(
        SketchTool::Extend,
        &mut ToolState::default(),
        on_circle,
        &sketch,
    );
    assert!(extend.changes.is_empty(), "{:?}", extend.changes);
}

#[test]
fn a_drag_that_moves_nothing_commits_nothing() {
    let sketch = constrained_square();
    let preview: Vec<(Uuid, Point2D)> = sketch
        .points
        .iter()
        .map(|(id, p)| (*id, Point2D::new(p.pos.x + 1e-11, p.pos.y)))
        .collect();
    assert!(drag_release_changes(&sketch, &preview, &[]).is_empty());
}
