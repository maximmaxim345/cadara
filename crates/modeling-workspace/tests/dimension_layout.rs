use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::Operation;
use modeling_workspace::viewport::dimension_layout::{covered_on_plane, layout, place, ruler_spot};
use modeling_workspace::viewport::ruler::{Ruler, OFFSET_PX};
use uuid::Uuid;

const WORLD_PER_PX: f64 = 0.05;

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
    assert_eq!(ruler_spot(&ruler, WORLD_PER_PX, &[]), None);
    let spot = ruler_spot(&ruler, WORLD_PER_PX, &[(usual, usual)]).unwrap();
    let other = ruler.layout(None, -offset).1;
    assert!(spot.distance(other) < 1e-9, "{spot:?} is not {other:?}");
}
