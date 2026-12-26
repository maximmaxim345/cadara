use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::sketch_mode::{
    place_at_cursor, tool_click, tool_hover, type_size, Cursor, ToolState,
};
use uuid::Uuid;

fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: 100.0,
    }
}

/// Clicks the first point at the origin of `sketch`, moves to `cursor`, types `typed` and places the shape.
fn draw_typed_on(
    mut sketch: Sketch,
    tool: SketchTool,
    cursor: (f64, f64),
    typed: &[(usize, f64)],
) -> Sketch {
    let mut state = ToolState::default();
    let first = tool_click(tool, &mut state, at(0.0, 0.0), &sketch);
    for change in first.changes {
        sketch.apply_change(change);
    }
    tool_hover(tool, &mut state, at(cursor.0, cursor.1), &sketch);
    for (index, value) in typed {
        type_size(tool, &mut state, *index, Some(*value), &sketch);
    }
    let out = place_at_cursor(tool, &mut state, &sketch).expect("the cursor hovered");
    assert!(out.committed);
    for change in out.changes {
        sketch.apply_change(change);
    }
    sketch
}

fn draw_typed(tool: SketchTool, cursor: (f64, f64), typed: &[(usize, f64)]) -> Sketch {
    draw_typed_on(Sketch::default(), tool, cursor, typed)
}

/// The value of each length dimension of `sketch` with the positions of its points.
fn lengths(sketch: &Sketch) -> Vec<(f64, Point2D, Point2D)> {
    sketch
        .constraints
        .iter()
        .filter_map(|(_, c)| match c {
            SketchConstraint::Distance { a, b, value, .. } => Some((
                *value,
                sketch.point_position(*a)?,
                sketch.point_position(*b)?,
            )),
            _ => None,
        })
        .collect()
}

/// The dimensions of `sketch` with their values, none of them driven.
fn dimensions(sketch: &Sketch) -> Vec<f64> {
    sketch
        .constraints
        .iter()
        .filter_map(|(id, c)| {
            let value = match c {
                SketchConstraint::Distance { value, .. }
                | SketchConstraint::Radius { value, .. } => *value,
                _ => return None,
            };
            assert!(!sketch.is_driven(*id), "typed sizes drive");
            assert!(
                sketch.automatic.iter().all(|(a, _)| a != id),
                "typed sizes are user dimensions"
            );
            Some(value)
        })
        .collect()
}

fn xs_and_ys(sketch: &Sketch) -> (Vec<f64>, Vec<f64>) {
    sketch
        .points
        .iter()
        .map(|(_, p)| (p.pos.x, p.pos.y))
        .unzip()
}

fn span(values: &[f64]) -> f64 {
    let max = values.iter().copied().fold(f64::MIN, f64::max);
    let min = values.iter().copied().fold(f64::MAX, f64::min);
    max - min
}

#[test]
fn a_typed_width_holds_on_the_cursor_side_and_leaves_the_height_free() {
    let sketch = draw_typed(SketchTool::Rectangle, (-1.3, 2.7), &[(0, 4.0)]);
    assert_eq!(dimensions(&sketch), vec![4.0]);
    let (xs, ys) = xs_and_ys(&sketch);
    assert!(
        xs.iter().all(|x| (-4.0 - 1e-9..=1e-9).contains(x)),
        "{xs:?}"
    );
    assert!((span(&ys) - 2.7).abs() < 1e-9);
}

#[test]
fn a_center_rectangle_takes_its_full_typed_width_and_height() {
    let sketch = draw_typed(
        SketchTool::CenterRectangle,
        (1.0, 1.0),
        &[(0, 6.0), (1, 2.0)],
    );
    let mut values = dimensions(&sketch);
    values.sort_by(f64::total_cmp);
    assert_eq!(values, vec![2.0, 6.0]);
    let (xs, ys) = xs_and_ys(&sketch);
    assert!((span(&xs) - 6.0).abs() < 1e-9 && (span(&ys) - 2.0).abs() < 1e-9);
}

#[test]
fn a_typed_diameter_becomes_a_radius_of_half_of_it() {
    let sketch = draw_typed(SketchTool::Circle, (0.3, 0.4), &[(0, 10.0)]);
    assert_eq!(dimensions(&sketch), vec![5.0]);
}

#[test]
fn a_circle_value_keeps_its_side_while_the_cursor_crosses_the_center() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for change in tool_click(SketchTool::Circle, &mut state, at(0.0, 0.0), &sketch).changes {
        sketch.apply_change(change);
    }
    for x in [0.2, 1.0, 0.4, -0.02, -0.6, -1.2] {
        tool_hover(SketchTool::Circle, &mut state, at(x, 0.0), &sketch);
        let side = state.size_side.expect("the circle follows the cursor");
        assert!(
            (side.abs() - std::f64::consts::PI).abs() < 1e-9,
            "at {x}: {side}"
        );
    }
}

#[test]
fn a_size_typed_back_to_live_adds_no_dimension() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for change in tool_click(SketchTool::Rectangle, &mut state, at(0.0, 0.0), &sketch).changes {
        sketch.apply_change(change);
    }
    tool_hover(SketchTool::Rectangle, &mut state, at(2.0, 1.0), &sketch);
    type_size(SketchTool::Rectangle, &mut state, 0, Some(5.0), &sketch);
    assert_eq!(state.sizes[0].value, 5.0);
    type_size(SketchTool::Rectangle, &mut state, 0, None, &sketch);
    assert_eq!(state.sizes[0].value, 2.0);
    let out = place_at_cursor(SketchTool::Rectangle, &mut state, &sketch).expect("hovered");
    assert!(!out.changes.iter().any(|c| matches!(
        c,
        SketchChange::AddConstraint {
            constraint: SketchConstraint::Distance { .. },
            ..
        }
    )));
}

#[test]
fn typed_sizes_land_on_the_sides_away_from_the_cursor() {
    let sketch = draw_typed(SketchTool::Rectangle, (3.0, 2.0), &[(0, 4.0), (1, 1.0)]);
    for (value, a, b) in lengths(&sketch) {
        if value == 4.0 {
            assert!(
                a.y.abs() < 1e-9 && b.y.abs() < 1e-9,
                "width through the first corner"
            );
        } else {
            assert!(
                a.x.abs() < 1e-9 && b.x.abs() < 1e-9,
                "height through the first corner"
            );
        }
    }
    let sketch = draw_typed(
        SketchTool::CenterRectangle,
        (3.0, 2.0),
        &[(0, 4.0), (1, 1.0)],
    );
    for (value, a, b) in lengths(&sketch) {
        if value == 4.0 {
            assert!(
                (a.y + 0.5).abs() < 1e-9 && (b.y + 0.5).abs() < 1e-9,
                "width below"
            );
        } else {
            assert!(
                (a.x + 2.0).abs() < 1e-9 && (b.x + 2.0).abs() < 1e-9,
                "height left"
            );
        }
    }
}

#[test]
fn a_held_size_snaps_nothing() {
    let mut sketch = Sketch::default();
    let near = Uuid::new_v4();
    sketch.apply_change(SketchChange::AddPoint {
        id: near,
        point: SketchPoint {
            pos: Point2D::new(3.03, 2.0),
            fixed: false,
        },
    });
    let sketch = draw_typed_on(sketch, SketchTool::Rectangle, (3.5, 2.0), &[(0, 3.0)]);
    assert!(sketch
        .constraints
        .iter()
        .all(|(_, c)| !c.refs().contains(&near)));
    let (xs, _) = xs_and_ys(&sketch);
    assert_eq!(xs.iter().filter(|x| (**x - 3.0).abs() < 1e-9).count(), 2);
}

#[test]
fn a_click_without_area_keeps_the_first_point_and_the_typed_size() {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    let tool = SketchTool::Rectangle;
    for change in tool_click(tool, &mut state, at(0.0, 0.0), &sketch).changes {
        sketch.apply_change(change);
    }
    tool_hover(tool, &mut state, at(2.0, 0.0), &sketch);
    type_size(tool, &mut state, 0, Some(4.0), &sketch);
    let out = place_at_cursor(tool, &mut state, &sketch).expect("hovered");
    assert!(out.changes.is_empty() && !out.committed);
    type_size(tool, &mut state, 1, Some(1.0), &sketch);
    let out = place_at_cursor(tool, &mut state, &sketch).expect("hovered");
    for change in out.changes {
        sketch.apply_change(change);
    }
    let mut values = dimensions(&sketch);
    values.sort_by(f64::total_cmp);
    assert_eq!(values, vec![1.0, 4.0]);
}

#[test]
fn a_typed_diameter_and_side_count_shape_the_polygon_and_only_the_diameter_drives() {
    for tool in [SketchTool::Polygon, SketchTool::CircumscribedPolygon] {
        let sketch = draw_typed(tool, (0.3, 0.4), &[(0, 10.0), (1, 5.0)]);
        assert_eq!(dimensions(&sketch), vec![5.0], "{tool:?}");
        let [(id, polygon)] = sketch.polygons.as_slice() else {
            panic!("one polygon");
        };
        assert_eq!(polygon.sides, 5);
        let circle = polygon_part(*id, PolygonPart::Circle);
        let Some(SketchEntity::Circle { radius, .. }) = sketch.entity(circle) else {
            panic!("the polygon has its circle");
        };
        assert!((radius - 5.0).abs() < 1e-9, "{tool:?}");
    }
}

#[test]
fn a_side_count_typed_at_zero_places_nothing() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let tool = SketchTool::Polygon;
    let _ = tool_click(tool, &mut state, at(0.0, 0.0), &sketch);
    tool_hover(tool, &mut state, at(2.0, 0.0), &sketch);
    type_size(tool, &mut state, 1, Some(0.0), &sketch);
    let out = place_at_cursor(tool, &mut state, &sketch).expect("hovered");
    assert!(out.changes.is_empty() && !out.committed);
    type_size(tool, &mut state, 1, Some(5.0), &sketch);
    let out = place_at_cursor(tool, &mut state, &sketch).expect("hovered");
    assert!(out.committed, "the center stays placed");
}

#[test]
fn a_typed_line_length_holds_along_the_cursor_and_drives_the_line() {
    let sketch = draw_typed(SketchTool::Line, (3.0, 4.0), &[(0, 10.0)]);
    let [(_, start, end)] = lengths(&sketch)[..] else {
        panic!("one length dimension");
    };
    assert!((end.x - start.x - 6.0).abs() < 1e-9 && (end.y - start.y - 8.0).abs() < 1e-9);
    assert_eq!(dimensions(&sketch), vec![10.0]);
}

#[test]
fn a_typed_line_length_keeps_the_horizontal_snap() {
    let sketch = draw_typed(SketchTool::Line, (30.0, 0.5), &[(0, 30.0)]);
    let [(_, start, end)] = lengths(&sketch)[..] else {
        panic!("one length dimension");
    };
    assert!((end.x - start.x - 30.0).abs() < 1e-9 && (end.y - start.y).abs() < 1e-9);
    assert!(sketch
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Horizontal { .. })));
}

/// A tool after a click on its first point at the origin, with the pointer still `rest` away from it.
fn resting(tool: SketchTool, rest: (f64, f64)) -> (Sketch, ToolState) {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for change in tool_click(tool, &mut state, at(rest.0, rest.1), &sketch).changes {
        sketch.apply_change(change);
    }
    (sketch, state)
}

#[test]
fn a_typed_length_draws_nothing_until_the_pointer_points_somewhere() {
    // The click lands on the origin, 3 px left of the pointer.
    let (sketch, mut state) = resting(SketchTool::Line, (0.03, 0.0));
    type_size(SketchTool::Line, &mut state, 0, Some(5.0), &sketch);

    assert_eq!(state.sizes[0].value, 5.0, "the pill shows what is typed");
    let out = place_at_cursor(SketchTool::Line, &mut state, &sketch).expect("a cursor");
    assert!(!out.committed);

    tool_hover(SketchTool::Line, &mut state, at(0.03, 2.0), &sketch);
    let out = place_at_cursor(SketchTool::Line, &mut state, &sketch).expect("a cursor");
    assert!(out.committed);
}

#[test]
fn a_click_beside_the_end_of_a_typed_line_gives_the_next_direction() {
    let (mut sketch, mut state) = resting(SketchTool::Line, (0.0, 0.0));
    let pointer = at(3.0, 0.0);
    tool_hover(SketchTool::Line, &mut state, pointer, &sketch);
    type_size(SketchTool::Line, &mut state, 0, Some(1.0), &sketch);
    let out = place_at_cursor(SketchTool::Line, &mut state, &sketch).expect("a cursor");
    for change in out.changes {
        sketch.apply_change(change);
    }
    type_size(SketchTool::Line, &mut state, 0, Some(5.0), &sketch);
    assert!(state.undirected(pointer), "the pointer didn't move");

    let out = tool_click(SketchTool::Line, &mut state, pointer, &sketch);

    assert!(out.committed, "the click points along the line");
    for change in out.changes {
        sketch.apply_change(change);
    }
    let (xs, _) = xs_and_ys(&sketch);
    assert!((span(&xs) - 6.0).abs() < 1e-9, "{xs:?}");
}

#[test]
fn a_chain_keeps_the_length_typed_on_its_check_dot() {
    let (mut sketch, mut state) = resting(SketchTool::Line, (0.0, 0.0));
    for change in tool_click(SketchTool::Line, &mut state, at(3.0, 1.0), &sketch).changes {
        sketch.apply_change(change);
    }
    assert!(state.chain_end().is_some());

    for typed in [Some(0.0), Some(4.0), None] {
        type_size(SketchTool::Line, &mut state, 0, typed, &sketch);
        assert_eq!(state.sizes.len(), 1, "typing {typed:?}");
    }
    tool_hover(SketchTool::Line, &mut state, at(3.0, 1.0), &sketch);
    assert!(
        state.sizes.is_empty(),
        "with nothing typed the dot hides it"
    );
}

#[test]
fn a_rectangle_typed_before_a_direction_goes_right_and_up() {
    let (mut sketch, mut state) = resting(SketchTool::Rectangle, (-0.02, -0.02));
    type_size(SketchTool::Rectangle, &mut state, 0, Some(6.0), &sketch);
    type_size(SketchTool::Rectangle, &mut state, 1, Some(2.0), &sketch);
    let out = place_at_cursor(SketchTool::Rectangle, &mut state, &sketch).expect("a cursor");
    for change in out.changes {
        sketch.apply_change(change);
    }

    let (xs, ys) = xs_and_ys(&sketch);
    assert!(xs.iter().chain(&ys).all(|v| *v >= -0.03), "{xs:?} {ys:?}");
    assert!((span(&xs) - 6.0).abs() < 1e-9 && (span(&ys) - 2.0).abs() < 1e-9);
}

/// Two sides of a triangle from the origin, with the length 0.5 typed into the third while the
/// pointer lies on the first point.
fn typed_on_the_first_point() -> (Sketch, ToolState) {
    let mut sketch = Sketch::default();
    let mut state = ToolState::default();
    for corner in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
        tool_hover(
            SketchTool::Line,
            &mut state,
            at(corner.0, corner.1),
            &sketch,
        );
        let click = tool_click(
            SketchTool::Line,
            &mut state,
            at(corner.0, corner.1),
            &sketch,
        );
        for change in click.changes {
            sketch.apply_change(change);
        }
    }
    tool_hover(SketchTool::Line, &mut state, at(0.4, 0.4), &sketch);
    type_size(SketchTool::Line, &mut state, 0, Some(0.5), &sketch);
    tool_hover(SketchTool::Line, &mut state, at(0.03, 0.02), &sketch);
    (sketch, state)
}

#[test]
fn a_click_that_closes_the_chain_drops_the_typed_length() {
    let (mut sketch, mut state) = typed_on_the_first_point();
    let out = tool_click(SketchTool::Line, &mut state, at(0.03, 0.02), &sketch);
    assert!(out.finished, "the click closes the chain");
    for change in out.changes {
        sketch.apply_change(change);
    }
    assert!(lengths(&sketch).is_empty(), "{:?}", lengths(&sketch));
    assert_eq!(sketch.points.len(), 3);
}

#[test]
fn enter_places_the_typed_length_over_the_first_point() {
    let (mut sketch, mut state) = typed_on_the_first_point();
    let out = place_at_cursor(SketchTool::Line, &mut state, &sketch).expect("hovered");
    assert!(!out.finished, "the line ends short of the first point");
    for change in out.changes {
        sketch.apply_change(change);
    }
    let lengths: Vec<f64> = lengths(&sketch).iter().map(|(value, ..)| *value).collect();
    assert_eq!(lengths, [0.5]);
}

/// Two sides of a triangle from the origin, with `length` typed into the third while the pointer
/// lies on the way back to the first point, placed with Enter.
fn entered_third_side(length: f64) -> (Sketch, bool) {
    let (mut sketch, mut state) = typed_on_the_first_point();
    tool_hover(SketchTool::Line, &mut state, at(0.4, 0.41), &sketch);
    type_size(SketchTool::Line, &mut state, 0, Some(length), &sketch);
    let out = place_at_cursor(SketchTool::Line, &mut state, &sketch).expect("hovered");
    assert!(out.committed);
    for change in out.changes {
        sketch.apply_change(change);
    }
    (sketch, out.finished)
}

#[test]
fn a_typed_length_that_reaches_the_first_point_joins_it() {
    let (sketch, finished) = entered_third_side(2.0_f64.sqrt());
    assert!(finished, "the loop ends the chain");
    assert_eq!(sketch.points.len(), 3);
    let lengths: Vec<f64> = lengths(&sketch).iter().map(|(value, ..)| *value).collect();
    assert_eq!(lengths, [2.0_f64.sqrt()], "nothing else gives the length");
}

#[test]
fn a_typed_length_short_of_the_first_point_goes_on() {
    let (sketch, finished) = entered_third_side(2.0_f64.sqrt() - 0.01);
    assert!(!finished);
    assert_eq!(sketch.points.len(), 4);
}

/// A half circle from (1, 0) to (-1, 0) over the origin, the line running from one of its ends to
/// `cursor` with `length` typed.
fn line_off_an_arc(cursor: (f64, f64), length: f64) -> (Sketch, ToolState) {
    let mut sketch = Sketch::default();
    let ids = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0)].map(|(x, y)| {
        let id = Uuid::new_v4();
        let pos = Point2D::new(x, y);
        sketch.points.push((id, SketchPoint { pos, fixed: false }));
        id
    });
    sketch.entities.push((
        Uuid::new_v4(),
        SketchEntity::Arc {
            center: ids[0],
            start: ids[1],
            end: ids[2],
        },
    ));
    let mut state = ToolState::default();
    let first = tool_click(SketchTool::Line, &mut state, at(1.0, 0.0), &sketch);
    assert!(first.changes.is_empty(), "the line starts on the arc's end");
    tool_hover(SketchTool::Line, &mut state, at(0.0, -0.2), &sketch);
    type_size(SketchTool::Line, &mut state, 0, Some(length), &sketch);
    tool_hover(
        SketchTool::Line,
        &mut state,
        at(cursor.0, cursor.1),
        &sketch,
    );
    (sketch, state)
}

#[test]
fn a_first_line_closes_an_arc_over_its_typed_length() {
    let (mut sketch, mut state) = line_off_an_arc((-0.98, 0.02), 0.5);
    assert_eq!(state.closing, [Point2D::new(-1.0, 0.0)]);
    let out = tool_click(SketchTool::Line, &mut state, at(-0.98, 0.02), &sketch);
    assert!(out.finished, "the line closes the arc");
    for change in out.changes {
        sketch.apply_change(change);
    }
    assert_eq!(sketch.points.len(), 3);
    assert!(lengths(&sketch).is_empty());
}

#[test]
fn a_first_line_whose_length_reaches_the_end_of_an_arc_joins_it() {
    let (mut sketch, mut state) = line_off_an_arc((-0.5, 0.0), 2.0);
    let out = place_at_cursor(SketchTool::Line, &mut state, &sketch).expect("hovered");
    assert!(out.finished, "the line closes the arc");
    for change in out.changes {
        sketch.apply_change(change);
    }
    assert_eq!(sketch.points.len(), 3);
    assert_eq!(lengths(&sketch).len(), 1, "nothing else gives the length");
}

#[test]
fn a_first_line_off_no_curve_closes_nothing() {
    let sketch = Sketch::default();
    let mut state = ToolState::default();
    let _ = tool_click(SketchTool::Line, &mut state, at(1.0, 0.0), &sketch);
    tool_hover(SketchTool::Line, &mut state, at(0.0, 0.0), &sketch);
    assert!(state.closing.is_empty());
}
