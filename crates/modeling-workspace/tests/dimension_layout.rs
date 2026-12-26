use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_text::{
    PlacedLetter, PlacedSide, SketchFont, SketchText, TextAlign, TextPlace,
};
use modeling_module::operation::Operation;
use modeling_workspace::viewport::dimension_layout::{
    covered_on_plane, joined, joined_spot, layout as layout_sized, pill_height_px, pill_width,
    place, ruler_spot, ruler_spots, Placed, DEFAULT_RULER_PILL,
};
use modeling_workspace::viewport::ruler::{Measure, Ruler, OFFSET_PX};
use modeling_workspace::viewport::sketch_mode::LiveSize;
use uuid::Uuid;

const WORLD_PER_PX: f64 = 0.05;

/// [`layout_sized`] with pills of the height they have without touch density.
#[allow(clippy::too_many_arguments)]
fn layout(
    sketch: &Sketch,
    preview: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
    world_per_px: f64,
    widths: &[(Uuid, f64)],
    dragged: Option<(Uuid, Point2D)>,
    covered: &[(Point2D, Point2D)],
    kept: &[(Uuid, usize)],
) -> Vec<Placed> {
    let height = pill_height_px(false);
    layout_sized(
        sketch,
        preview,
        radii,
        world_per_px,
        widths,
        height,
        dragged,
        covered,
        kept,
        &NoProject,
    )
}

/// `count` rectangles of 10 by 6 in a row, each with its width and height dimensioned.
fn rectangles(count: u128) -> Sketch {
    let mut sketch = Sketch::default();
    for r in 0..count {
        let id = |n: u128| Uuid::from_u128(r * 100 + n);
        let x = 14.0 * f64::from(u32::try_from(r).unwrap());
        for (n, (px, py)) in [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 6.0), (x, 6.0)]
            .into_iter()
            .enumerate()
        {
            sketch.points.push((
                id(n as u128),
                SketchPoint {
                    pos: Point2D::new(px, py),
                    fixed: false,
                },
            ));
        }
        for n in 0..4 {
            sketch.entities.push((
                id(10 + n),
                SketchEntity::Line {
                    start: id(n),
                    end: id((n + 1) % 4),
                },
            ));
        }
        for (n, (a, b, value)) in [(0, 1, 10.0), (1, 2, 6.0)].into_iter().enumerate() {
            sketch.constraints.push((
                id(20 + n as u128),
                SketchConstraint::Distance {
                    a: id(a),
                    b: id(b),
                    value,
                    axis: DistanceAxis::Aligned,
                },
            ));
        }
    }
    sketch
}

#[test]
fn automatic_values_avoid_each_other_and_the_curves() {
    let mut sketch = rectangles(1);
    // A second width dimension on the same span wants the same spot.
    sketch.constraints.push((
        Uuid::from_u128(99),
        SketchConstraint::Distance {
            a: Uuid::from_u128(3),
            b: Uuid::from_u128(2),
            value: 10.0,
            axis: DistanceAxis::Aligned,
        },
    ));
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[]);
    let (width, other) = (placed[0].at.unwrap(), placed[2].at.unwrap());
    assert!(
        (width.x - other.x).abs() > 88.0 * WORLD_PER_PX
            || (width.y - other.y).abs() > 28.0 * WORLD_PER_PX,
        "the two values overlap: {width:?} {other:?}"
    );
    let height = placed[1].at.unwrap();
    assert!(
        [0.0, 10.0]
            .iter()
            .all(|edge| (height.x - edge).abs() > 44.0 * WORLD_PER_PX),
        "the height value covers a vertical edge at {height:?}"
    );
}

#[test]
fn automatic_values_keep_clear_of_covered_areas() {
    let sketch = rectangles(1);
    let free = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[])[0]
        .at
        .unwrap();
    let placed = layout(
        &sketch,
        &[],
        &[],
        WORLD_PER_PX,
        &[],
        None,
        &[(free, free)],
        &[],
    )[0]
    .at
    .unwrap();
    assert!(
        (placed.x - free.x).abs() > 44.0 * WORLD_PER_PX
            || (placed.y - free.y).abs() > 14.0 * WORLD_PER_PX,
        "the value sits on the covered spot {free:?} at {placed:?}"
    );
}

#[test]
fn a_value_keeps_the_spot_a_panel_moved_it_to_once_the_panel_leaves() {
    let sketch = rectangles(1);
    let first = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[])[0].clone();
    let at = first.at.unwrap();
    let moved = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[(at, at)], &[])[0].clone();
    assert_ne!(moved.spot, first.spot);
    let kept = [(moved.id, moved.spot.unwrap())];

    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &kept)[0].clone();

    assert_eq!(placed.spot, moved.spot);
}

#[test]
fn a_clicked_value_keeps_its_side_and_distance() {
    let mut sketch = rectangles(1);
    sketch.dimension_labels.push((
        Uuid::from_u128(21),
        DimensionPlacement {
            along: None,
            across: 1.5,
        },
    ));
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[]);
    let offset = placed[1].ruler.offset_through(placed[1].at.unwrap());
    assert!((offset - 1.5).abs() < 1e-9, "offset {offset}");
}

#[test]
fn a_distance_between_two_points_measures_the_way_its_value_is_placed() {
    let point = |n, x, y| {
        (
            Uuid::from_u128(n),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let mut sketch = Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 4.0, 3.0)],
        constraints: vec![(
            Uuid::from_u128(20),
            SketchConstraint::Distance {
                a: Uuid::from_u128(1),
                b: Uuid::from_u128(2),
                value: 5.0,
                axis: DistanceAxis::Aligned,
            },
        )],
        ..Sketch::default()
    };
    for (at, axis, value) in [
        (Point2D::new(2.0, 6.0), DistanceAxis::Horizontal, 4.0),
        (Point2D::new(-3.0, 1.5), DistanceAxis::Vertical, 3.0),
        (Point2D::new(2.0, 1.0), DistanceAxis::Aligned, 5.0),
    ] {
        for change in place(&sketch, Uuid::from_u128(20), at) {
            sketch.apply_change(change);
        }
        assert_eq!(
            sketch.constraints[0].1,
            SketchConstraint::Distance {
                a: Uuid::from_u128(1),
                b: Uuid::from_u128(2),
                value,
                axis,
            },
            "placed at {at:?}"
        );
        let shown = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[])[0]
            .at
            .unwrap();
        assert!(
            shown.distance(at) < 1e-9,
            "placed at {at:?}, shown at {shown:?}"
        );
    }
}

#[test]
fn a_panel_in_the_top_left_covers_the_top_left_of_a_sketch_on_xy() {
    use modeling_module::operation::sketch::{Plane, ResolvedFrame};
    let bounds = iced::Rectangle {
        x: 100.0,
        y: 50.0,
        width: 1000.0,
        height: 600.0,
    };
    let frame = ResolvedFrame::world(Plane::XY);
    let mut camera = modeling_workspace::viewport::camera::Camera::default();
    camera.set_aspect(bounds.width, bounds.height);
    camera.align_to(&frame, None);
    let cover = iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 0.5,
        height: 0.5,
    };

    let (min, max) = covered_on_plane(&camera, &frame, &[cover], bounds)[0];

    let target = camera.target;
    let eps = 1e-3;
    assert!(min.x < max.x && min.y < max.y, "empty box {min:?} {max:?}");
    assert!(
        (max.x - f64::from(target.x)).abs() < eps && (min.y - f64::from(target.y)).abs() < eps,
        "{min:?} {max:?} does not end at the view's center {target}"
    );
}

#[test]
fn the_plane_outside_the_view_counts_as_covered() {
    use modeling_module::operation::sketch::{Plane, ResolvedFrame};
    let bounds = iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 800.0,
    };
    let frame = ResolvedFrame::world(Plane::XY);
    let mut camera = modeling_workspace::viewport::camera::Camera::default();
    camera.set_aspect(bounds.width, bounds.height);
    camera.align_to(&frame, None);
    let covered = covered_on_plane(&camera, &frame, &[], bounds);
    let world_per_px = f64::from(camera.world_per_pixel(bounds.height));
    let center = Point2D::new(f64::from(camera.target.x), f64::from(camera.target.y));
    let inside = |p: Point2D, (min, max): &(Point2D, Point2D)| {
        min.x <= p.x && p.x <= max.x && min.y <= p.y && p.y <= max.y
    };
    for px in [210.0, 40_000.0] {
        let left_of_view = Point2D::new(center.x - px * world_per_px, center.y);
        assert!(
            covered.iter().any(|b| inside(left_of_view, b)),
            "{px} px left"
        );
    }
    assert!(!covered.iter().any(|b| inside(center, b)));
}

#[test]
fn a_ruler_value_under_a_cover_moves_to_the_other_side() {
    let sketch = rectangles(1);
    let ruler = Ruler::of(&sketch, &sketch.constraints[0].1).unwrap();
    let offset = OFFSET_PX * WORLD_PER_PX;
    let usual = ruler.layout(None, offset).1;
    let pill = DEFAULT_RULER_PILL;
    assert_eq!(
        ruler_spot(&ruler, &sketch, &NoProject, WORLD_PER_PX, pill, &[]),
        None
    );
    let spot = ruler_spot(
        &ruler,
        &sketch,
        &NoProject,
        WORLD_PER_PX,
        pill,
        &[(usual, usual)],
    )
    .unwrap();
    let other = ruler.layout(None, -offset).1;
    assert!(spot.distance(other) < 1e-9, "{spot:?} is not {other:?}");
}

/// A right triangle with its 40 mm base on the X axis and its 30 mm side on the Y axis, the base dimensioned.
fn triangle() -> Sketch {
    let id = Uuid::from_u128;
    let mut sketch = Sketch::default();
    for (n, (x, y)) in [(0.0, 0.0), (40.0, 0.0), (0.0, 30.0)]
        .into_iter()
        .enumerate()
    {
        sketch.points.push((
            id(n as u128),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
    }
    for n in 0..3 {
        sketch.entities.push((
            id(10 + n),
            SketchEntity::Line {
                start: id(n),
                end: id((n + 1) % 3),
            },
        ));
    }
    sketch.constraints.push((
        id(20),
        SketchConstraint::Distance {
            a: id(0),
            b: id(1),
            value: 40.0,
            axis: DistanceAxis::Aligned,
        },
    ));
    sketch
}

#[test]
fn a_ruler_value_takes_the_side_of_its_span_no_curve_crosses() {
    let sketch = triangle();
    let ruler = Ruler::of(&sketch, &sketch.constraints[0].1).unwrap();
    let world_per_px = 0.25;
    // "40 mm +" as the app measures it, a pill clear of the long side with its dimension line across it.
    let spot = ruler_spot(&ruler, &sketch, &NoProject, world_per_px, (72.0, 24.0), &[])
        .unwrap_or_else(|| ruler.layout(None, OFFSET_PX * world_per_px).1);
    assert!(
        spot.y < 0.0,
        "the value at {spot:?} sits inside the triangle, across its long side"
    );
}

#[test]
fn a_length_value_takes_the_side_of_its_span_no_curve_crosses() {
    let sketch = triangle();
    let id = sketch.constraints[0].0;
    let placed = layout(&sketch, &[], &[], 0.25, &[(id, 50.0)], None, &[], &[]);
    let at = placed[0].at.unwrap();
    assert!(
        at.y < 0.0,
        "the value at {at:?} sits inside the triangle, its line across the long side"
    );
}

/// Adds a construction line from `from` to `to`.
fn add_line(sketch: &mut Sketch, first_id: u128, from: Point2D, to: Point2D) {
    let id = |n: u128| Uuid::from_u128(first_id + n);
    for (n, pos) in [(0, from), (1, to)] {
        sketch
            .points
            .push((id(n), SketchPoint { pos, fixed: false }));
    }
    sketch.entities.push((
        id(2),
        SketchEntity::Line {
            start: id(0),
            end: id(1),
        },
    ));
}

/// A 10 by 6 rectangle with its width dimensioned and a line far past it through its middle.
fn halved_rectangle() -> (Sketch, Uuid) {
    let mut sketch = rectangles(1);
    sketch.constraints.truncate(1);
    add_line(
        &mut sketch,
        500,
        Point2D::new(5.0, -100.0),
        Point2D::new(5.0, 100.0),
    );
    let id = sketch.constraints[0].0;
    (sketch, id)
}

#[test]
fn a_clicked_value_slides_off_a_curve_crossing_its_whole_line() {
    let (mut sketch, id) = halved_rectangle();
    sketch.dimension_labels.push((
        id,
        DimensionPlacement {
            along: None,
            across: -9.0,
        },
    ));
    let width = 60.0;
    let widths = [(id, width)];
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &widths, None, &[], &[]);
    let at = placed[0].at.unwrap();
    assert!(
        (at.x - 5.0).abs() > width / 2.0 * WORLD_PER_PX,
        "the value at {at:?} lies on the line through the middle"
    );
}

#[test]
fn an_automatic_value_sits_beside_a_curve_crossing_its_line_at_every_spot() {
    let (sketch, id) = halved_rectangle();
    let width = 60.0;
    let widths = [(id, width)];
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &widths, None, &[], &[]);
    let at = placed[0].at.unwrap();
    assert!(
        (at.x - 5.0).abs() > width / 2.0 * WORLD_PER_PX,
        "the value at {at:?} lies on the line through the middle"
    );
}

#[test]
fn a_value_whose_line_a_curve_crosses_everywhere_keeps_its_spot() {
    let (sketch, id) = halved_rectangle();
    let widths = [(id, 60.0)];
    let place = |kept: &[(Uuid, usize)]| {
        let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &widths, None, &[], kept);
        placed[0].spot.unwrap()
    };
    let first = place(&[]);
    // The next spot is the one on the other side of the crossing line, as good as the first.
    let other = first + 1;
    assert_eq!(place(&[(id, other)]), other);
}

#[test]
fn a_value_leaves_a_kept_spot_for_one_whose_line_no_curve_crosses() {
    let sketch = triangle();
    let id = sketch.constraints[0].0;
    let widths = [(id, 50.0)];
    let place = |kept: &[(Uuid, usize)]| {
        layout(&sketch, &[], &[], 0.25, &widths, None, &[], kept)[0].clone()
    };
    let inside = place(&[(id, 0)]);
    assert!(
        inside.at.unwrap().y < 0.0,
        "{inside:?} stays across the long side"
    );
}

#[test]
fn a_ruler_value_crosses_curves_with_its_line_before_it_lies_on_one() {
    let mut sketch = rectangles(1);
    let ruler = Ruler::of(&sketch, &sketch.constraints[0].1).unwrap();
    let pill = (60.0, 24.0);
    let usual = ruler.layout(None, OFFSET_PX * WORLD_PER_PX).1;
    let up = if usual.y > 0.0 { 1.0 } else { -1.0 };
    // Two lines across the usual side beside its pill, one across the other side under its pill.
    for (first_id, x, side) in [(500, 1.0, up), (510, 9.0, up), (520, 5.0, -up)] {
        add_line(
            &mut sketch,
            first_id,
            Point2D::new(x, 0.2 * side),
            Point2D::new(x, 5.0 * side),
        );
    }
    let spot = ruler_spot(&ruler, &sketch, &NoProject, WORLD_PER_PX, pill, &[]).unwrap_or(usual);
    assert!(
        spot.y * up > 0.0,
        "the value at {spot:?} lies on the line under the other spot"
    );
}

#[test]
fn a_ruler_value_pill_stays_a_click_away_from_its_span() {
    let sketch = rectangles(1);
    let click_px = 6.0;
    for (constraint, text, height) in [
        (1, "11.48 mm  +", 24.0),
        (1, "123.45 mm  +", 24.0),
        (0, "10 mm  +", 44.0),
    ] {
        let ruler = Ruler::of(&sketch, &sketch.constraints[constraint].1).unwrap();
        let width = pill_width(text);
        let spot = ruler_spot(
            &ruler,
            &sketch,
            &NoProject,
            WORLD_PER_PX,
            (width, height),
            &[],
        )
        .unwrap_or_else(|| ruler.layout(None, OFFSET_PX * WORLD_PER_PX).1);
        let gap_px = if constraint == 1 {
            (spot.x - ruler.from.x).abs() / WORLD_PER_PX - width / 2.0
        } else {
            (spot.y - ruler.from.y).abs() / WORLD_PER_PX - height / 2.0
        };
        assert!(gap_px >= click_px - 1e-9, "{text}: {gap_px} px");
    }
}

/// Where the live width and height of the first rectangle show with `covered` boxes.
fn live_spots(covered: &[(Point2D, Point2D)]) -> Vec<Point2D> {
    let sketch = rectangles(1);
    let width = Ruler::of(&sketch, &sketch.constraints[0].1).unwrap();
    let height = Ruler::of(&sketch, &sketch.constraints[1].1).unwrap();
    ruler_spots(
        &[&width, &height],
        WORLD_PER_PX,
        pill_height_px(false),
        covered,
        None,
    )
}

#[test]
fn live_lengths_show_on_the_side_of_their_span_away_from_the_shape() {
    let spots = live_spots(&[]);
    assert!(spots[0].y < 0.0, "{:?}", spots[0]);
    assert!(spots[1].x > 10.0, "{:?}", spots[1]);
}

#[test]
fn a_live_length_under_a_panel_moves_clear_of_it() {
    let panel = (Point2D::new(-100.0, -2.5), Point2D::new(100.0, 0.5));
    let spot = live_spots(&[panel])[0];
    let half_height = pill_height_px(false) / 2.0 * WORLD_PER_PX;
    assert!(
        spot.y + half_height <= panel.0.y || spot.y - half_height >= panel.1.y,
        "{spot:?} lies under the panel"
    );
}

fn size(value: f64) -> LiveSize {
    LiveSize {
        name: "Width",
        measure: Some(Measure::Length),
        value,
        ruler: None,
        origin: Point2D::new(0.0, 0.0),
    }
}

#[test]
fn a_rectangle_smaller_than_a_pill_both_ways_shows_its_sizes_joined() {
    assert!(joined(&[size(3.0), size(2.0)], WORLD_PER_PX));
    assert!(!joined(&[size(10.0), size(2.0)], WORLD_PER_PX));
    assert!(!joined(&[size(2.0)], WORLD_PER_PX));
}

#[test]
fn a_small_polygon_never_joins_its_side_count_to_its_diameter() {
    let sides = LiveSize {
        name: "Sides",
        measure: None,
        ..size(6.0)
    };
    assert!(!joined(&[size(3.0), sides], WORLD_PER_PX));
}

#[test]
fn the_joined_value_sits_away_from_the_shape_and_clear_of_panels() {
    let (first, corner) = (Point2D::new(0.0, 0.0), Point2D::new(2.0, 1.0));
    let pill = (120.0, pill_height_px(false));
    let spot = joined_spot(first, corner, WORLD_PER_PX, pill, &[]);
    assert!(spot.x < 0.0 && spot.y < 0.0, "{spot:?}");
    let panel = (Point2D::new(-100.0, -100.0), Point2D::new(100.0, 0.0));
    let spot = joined_spot(first, corner, WORLD_PER_PX, pill, &[panel]);
    assert!(spot.x < 0.0 && spot.y > 0.0, "{spot:?}");
}

#[test]
fn placed_values_keep_apart_at_the_height_they_draw() {
    let sketch = rectangles(1);
    let world_per_px = 0.2;
    let height = pill_height_px(true);
    let placed = layout_sized(
        &sketch,
        &[],
        &[],
        world_per_px,
        &[],
        height,
        None,
        &[],
        &[],
        &NoProject,
    );
    let (a, b) = (placed[0].at.unwrap(), placed[1].at.unwrap());
    let half = |px: f64| px / 2.0 * world_per_px;
    assert!(
        (a.x - b.x).abs() >= 2.0 * half(84.0) || (a.y - b.y).abs() >= 2.0 * half(height),
        "{a:?} and {b:?} overlap"
    );
}

#[test]
fn a_value_out_of_clear_spots_crosses_a_curve_before_another_value() {
    let mut sketch = rectangles(1);
    for n in 0..4 {
        sketch.constraints.push((
            Uuid::from_u128(900 + n),
            SketchConstraint::Distance {
                a: Uuid::from_u128(3),
                b: Uuid::from_u128(2),
                value: 10.0,
                axis: DistanceAxis::Aligned,
            },
        ));
    }
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[]);
    let spots: Vec<Point2D> = placed.iter().filter_map(|p| p.at).collect();
    for (i, a) in spots.iter().enumerate() {
        for b in &spots[i + 1..] {
            assert!(
                (a.x - b.x).abs() > 88.0 * WORLD_PER_PX || (a.y - b.y).abs() > 28.0 * WORLD_PER_PX,
                "{a:?} and {b:?} overlap"
            );
        }
    }
}

#[test]
fn a_value_slides_out_of_the_way_of_one_with_nowhere_else_to_go() {
    let mut sketch = Sketch::default();
    let long = 0.95f64.recip() * 20.5;
    for (n, (x, y)) in [(0.0, 0.0), (0.0, long), (0.3, 20.0), (0.3, 21.0)]
        .into_iter()
        .enumerate()
    {
        sketch.points.push((
            Uuid::from_u128(n as u128),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
    }
    for (line, (start, end)) in [(10, (0, 1)), (11, (2, 3))] {
        sketch.entities.push((
            Uuid::from_u128(line),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        ));
    }
    for (id, (a, b, value)) in [(20, (0, 1, long)), (21, (2, 3, 1.0))] {
        sketch.constraints.push((
            Uuid::from_u128(id),
            SketchConstraint::Distance {
                a: Uuid::from_u128(a),
                b: Uuid::from_u128(b),
                value,
                axis: DistanceAxis::Aligned,
            },
        ));
        sketch.dimension_labels.push((
            Uuid::from_u128(id),
            DimensionPlacement {
                along: None,
                across: 3.0,
            },
        ));
    }
    // The long value kept the spot beside the short line from before the short line was there.
    let kept = [(Uuid::from_u128(20), 3)];
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &kept);
    let (a, b) = (placed[0].at.unwrap(), placed[1].at.unwrap());
    assert!(
        (a.x - b.x).abs() > 88.0 * WORLD_PER_PX || (a.y - b.y).abs() > 28.0 * WORLD_PER_PX,
        "{a:?} and {b:?} overlap"
    );
}

#[test]
fn clicked_values_of_short_lines_side_by_side_slide_apart() {
    let mut sketch = Sketch::default();
    for (n, x) in [0.0, 1.0, 1.5, 2.5].into_iter().enumerate() {
        sketch.points.push((
            Uuid::from_u128(n as u128),
            SketchPoint {
                pos: Point2D::new(x, 0.0),
                fixed: false,
            },
        ));
    }
    for (line, (start, end)) in [(10, (0, 1)), (11, (2, 3))] {
        sketch.entities.push((
            Uuid::from_u128(line),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        ));
    }
    for (id, (a, b)) in [(20, (0, 1)), (21, (2, 3))] {
        sketch.constraints.push((
            Uuid::from_u128(id),
            SketchConstraint::Distance {
                a: Uuid::from_u128(a),
                b: Uuid::from_u128(b),
                value: 1.0,
                axis: DistanceAxis::Aligned,
            },
        ));
        sketch.dimension_labels.push((
            Uuid::from_u128(id),
            DimensionPlacement {
                along: None,
                across: 2.0,
            },
        ));
    }
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, &[], None, &[], &[]);
    let (a, b) = (placed[0].at.unwrap(), placed[1].at.unwrap());
    assert!(
        (a.x - b.x).abs() > 88.0 * WORLD_PER_PX || (a.y - b.y).abs() > 28.0 * WORLD_PER_PX,
        "{a:?} and {b:?} overlap"
    );
}

/// A line from the origin to `to` with its length dimensioned.
fn line_to(to: Point2D) -> Sketch {
    let mut sketch = Sketch::default();
    let id = Uuid::from_u128;
    for (n, pos) in [(1, Point2D::new(0.0, 0.0)), (2, to)] {
        sketch
            .points
            .push((id(n), SketchPoint { pos, fixed: false }));
    }
    sketch.entities.push((
        id(10),
        SketchEntity::Line {
            start: id(1),
            end: id(2),
        },
    ));
    sketch.constraints.push((
        id(20),
        SketchConstraint::Distance {
            a: id(1),
            b: id(2),
            value: to.x.hypot(to.y),
            axis: DistanceAxis::Aligned,
        },
    ));
    sketch
}

#[test]
fn a_live_length_keeps_its_pill_a_click_away_from_a_steep_line() {
    let click_px = 6.0;
    let (half_width, half_height) = (42.0_f64, pill_height_px(false) / 2.0);
    for to in [
        Point2D::new(0.0, -10.0),
        Point2D::new(2.0, 10.0),
        Point2D::new(-7.0, 7.0),
        Point2D::new(10.0, 0.0),
    ] {
        let sketch = line_to(to);
        let ruler = Ruler::of(&sketch, &sketch.constraints[0].1).unwrap();
        let spot = ruler_spots(&[&ruler], WORLD_PER_PX, 2.0 * half_height, &[], None)[0];
        let length = to.x.hypot(to.y);
        let (nx, ny) = (-to.y / length, to.x / length);
        let off_px = spot.x.mul_add(nx, spot.y * ny).abs() / WORLD_PER_PX;
        let reach_px = half_width.mul_add(nx.abs(), half_height * ny.abs());
        assert!(
            off_px - reach_px >= click_px - 1e-9,
            "line to {to:?}: the pill at {spot:?} is {} px from the line",
            off_px - reach_px
        );
    }
}

#[test]
fn an_offset_value_keeps_off_the_letters_on_the_copy() {
    let (oval, offset, text) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
    let major = Uuid::from_u128(4);
    let mut sketch = Sketch::default();
    for change in [
        SketchChange::AddPoint {
            id: major,
            point: SketchPoint {
                pos: Point2D::new(0.0, -25.0),
                fixed: false,
            },
        },
        SketchChange::AddEntity {
            id: oval,
            entity: SketchEntity::Ellipse {
                center: ORIGIN,
                major,
                minor: 45.0,
            },
        },
        SketchChange::SetPattern {
            id: offset,
            pattern: SketchPattern {
                sources: vec![oval],
                kind: PatternKind::Offset {
                    distance: -9.0,
                    right: vec![],
                },
                mixed_ids: false,
            },
        },
        SketchChange::AddEntity {
            id: text,
            entity: SketchEntity::Text(Box::new(SketchText {
                on: copy_id(offset, oval, 1),
                content: "GARAGE 7".to_owned(),
                font: SketchFont::default(),
                height: 5.0,
                align: TextAlign::Center,
                stands: TextPlace::OnLine,
                mirrored: false,
                turned: false,
            })),
        },
    ] {
        sketch.apply_change(change);
    }
    let letters = sketch
        .placed_text(text, &NoProject)
        .expect("the letters stand")
        .letters;
    let corners = |letter: &PlacedLetter| -> Vec<Point2D> {
        let sides = letter.areas.iter().flatten().flatten();
        sides
            .map(|(_, side)| match side {
                PlacedSide::Line(from, _) => *from,
                PlacedSide::Curve(pieces) => pieces[0].control[0],
            })
            .collect()
    };
    for world_per_px in [0.08, 0.14, 0.2, 0.3] {
        let placed = layout(&sketch, &[], &[], world_per_px, &[], None, &[], &[]);
        let at = placed[0].at.expect("the value shows");
        let half = |px: f64| px / 2.0 * world_per_px;
        let under = letters.iter().flat_map(corners).any(|p| {
            (p.x - at.x).abs() < half(84.0) && (p.y - at.y).abs() < half(pill_height_px(false))
        });
        assert!(!under, "the value at {at:?} covers a letter");
    }
}
