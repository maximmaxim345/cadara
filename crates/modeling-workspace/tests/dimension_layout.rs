use modeling_module::operation::sketch::{
    DimensionPlacement, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_workspace::viewport::dimension_layout::layout;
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
        },
    ));
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, None);
    let (width, other) = (placed[0].at.unwrap(), placed[2].at.unwrap());
    assert!(
        (width.x - other.x).abs() > 80.0 * WORLD_PER_PX
            || (width.y - other.y).abs() > 24.0 * WORLD_PER_PX,
        "the two values overlap: {width:?} {other:?}"
    );
    let height = placed[1].at.unwrap();
    assert!(
        height.x > 10.0 + 22.0 * WORLD_PER_PX || height.x < -62.0 * WORLD_PER_PX,
        "the height value covers a vertical edge at {height:?}"
    );
}

#[test]
fn a_dragged_value_stays_where_it_was_put() {
    let mut sketch = rectangles(2);
    let at = DimensionPlacement {
        along: Some(1.0),
        across: -2.0,
    };
    sketch.dimension_labels.push((Uuid::from_u128(20), at));
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, None);
    assert_eq!(placed[0].at, Some(placed[0].ruler.placed_at(at)));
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
    let placed = layout(&sketch, &[], &[], WORLD_PER_PX, None);
    let offset = placed[1].ruler.offset_through(placed[1].at.unwrap());
    assert!((offset - 1.5).abs() < 1e-9, "offset {offset}");
}
