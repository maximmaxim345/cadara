use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_scale::first_dimension_scale;
use modeling_module::operation::Operation;
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A free 30 by 10 rectangle from (10, 5) with horizontal and vertical sides, and a circle of radius 4 at (20, 10).
fn drawn() -> Sketch {
    let corners = [(10.0, 5.0), (40.0, 5.0), (40.0, 15.0), (10.0, 15.0)];
    let mut sketch = Sketch::default();
    for (i, (x, y)) in corners.iter().enumerate() {
        sketch.points.push((
            id(1 + i as u128),
            SketchPoint {
                pos: Point2D::new(*x, *y),
                fixed: false,
            },
        ));
    }
    for i in 0..4u128 {
        sketch.entities.push((
            id(11 + i),
            SketchEntity::Line {
                start: id(1 + i),
                end: id(1 + (i + 1) % 4),
            },
        ));
    }
    sketch.points.push((
        id(5),
        SketchPoint {
            pos: Point2D::new(20.0, 10.0),
            fixed: false,
        },
    ));
    sketch.entities.push((
        id(15),
        SketchEntity::Circle {
            center: id(5),
            radius: 4.0,
        },
    ));
    sketch.constraints = vec![
        (id(21), SketchConstraint::Horizontal { line: id(11) }),
        (id(22), SketchConstraint::Horizontal { line: id(13) }),
        (id(23), SketchConstraint::Vertical { line: id(12) }),
        (id(24), SketchConstraint::Vertical { line: id(14) }),
    ];
    sketch
}

fn width(value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a: id(1),
        b: id(2),
        value,
        axis: DistanceAxis::Aligned,
    }
}

#[test]
fn first_length_scales_every_point_and_radius_about_the_origin() {
    let mut sketch = drawn();
    let (factor, changes) =
        first_dimension_scale(&sketch, &width(60.0)).expect("nothing fixes the size");
    assert!((factor - 2.0).abs() < 1e-12);
    for change in changes {
        sketch.apply_change(change);
    }
    let pos = |n| sketch.point_position(id(n)).expect("drawn point");
    assert_eq!(pos(1), Point2D::new(20.0, 10.0));
    assert_eq!(pos(3), Point2D::new(80.0, 30.0));
    assert_eq!(pos(5), Point2D::new(40.0, 20.0));
    assert!(sketch.entities.iter().any(
        |(_, e)| matches!(e, SketchEntity::Circle { radius, .. } if (radius - 8.0).abs() < 1e-12)
    ));
}

#[test]
fn a_driving_length_keeps_the_size() {
    let mut sketch = drawn();
    sketch.constraints.push((id(31), width(30.0)));
    let height = SketchConstraint::Distance {
        a: id(2),
        b: id(3),
        value: 20.0,
        axis: DistanceAxis::Aligned,
    };
    assert_eq!(first_dimension_scale(&sketch, &height), None);
    sketch.driven.push(id(31));
    assert!(first_dimension_scale(&sketch, &height).is_some());
}

#[test]
fn a_fixed_point_keeps_the_size() {
    let mut sketch = drawn();
    sketch.apply_change(SketchChange::SetPointFixed {
        id: id(3),
        fixed: true,
    });
    assert_eq!(first_dimension_scale(&sketch, &width(60.0)), None);
}
