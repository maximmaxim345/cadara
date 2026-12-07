use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint, X_AXIS,
};
use modeling_workspace::viewport::ruler::{dimension_for, measure, Measure};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use uuid::Uuid;

/// A 3-4-5 line and a circle of radius 2.
fn sketch() -> Sketch {
    let point = |id, x, y| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 3.0, 4.0), point(3, 9.0, 0.0)],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(3),
                    radius: 2.0,
                },
            ),
        ],
        ..Sketch::default()
    }
}

#[test]
fn a_line_measures_its_length() {
    let ruler = measure(&sketch(), &[SketchPick::Entity(Uuid::from_u128(11))]).unwrap();
    assert_eq!(ruler.measure, Measure::Length);
    assert!((ruler.value - 5.0).abs() < 1e-12);
}

#[test]
fn a_circle_shows_and_takes_its_diameter() {
    let ruler = measure(&sketch(), &[SketchPick::Entity(Uuid::from_u128(12))]).unwrap();
    assert_eq!(ruler.measure, Measure::Diameter);
    assert!((ruler.value - 4.0).abs() < 1e-12);
    assert_eq!(
        ruler.constraint_with(10.0),
        SketchConstraint::Radius {
            entity: Uuid::from_u128(12),
            value: 5.0,
        }
    );
}

#[test]
fn a_dimensioned_line_has_no_ruler() {
    let mut sketch = sketch();
    sketch.constraints.push((
        Uuid::from_u128(21),
        SketchConstraint::Distance {
            a: Uuid::from_u128(2),
            b: Uuid::from_u128(1),
            value: 5.0,
            axis: DistanceAxis::Aligned,
        },
    ));
    assert!(measure(&sketch, &[SketchPick::Entity(Uuid::from_u128(11))]).is_none());
}

#[test]
fn a_placed_value_moves_with_its_line() {
    let mut sketch = sketch();
    let line = [SketchPick::Entity(Uuid::from_u128(11))];
    let at = Point2D::new(-1.0, 3.0);
    let placement = measure(&sketch, &line).unwrap().placement(at);
    for (_, point) in &mut sketch.points {
        point.pos = Point2D::new(point.pos.x + 10.0, point.pos.y - 2.0);
    }
    let moved = measure(&sketch, &line).unwrap().placed_at(placement);
    assert!((moved.x - 9.0).abs() < 1e-12 && (moved.y - 1.0).abs() < 1e-12);
}

#[test]
fn two_circles_measure_the_distance_between_their_centers() {
    let mut sketch = sketch();
    sketch.points.push((
        Uuid::from_u128(4),
        SketchPoint {
            pos: Point2D::new(9.0, 6.0),
            fixed: false,
        },
    ));
    sketch.entities.push((
        Uuid::from_u128(13),
        SketchEntity::Circle {
            center: Uuid::from_u128(4),
            radius: 1.0,
        },
    ));
    let circles = [
        SketchPick::Entity(Uuid::from_u128(12)),
        SketchPick::Entity(Uuid::from_u128(13)),
    ];
    let ruler = measure(&sketch, &circles).unwrap();
    assert_eq!(
        ruler.constraint,
        SketchConstraint::Distance {
            a: Uuid::from_u128(3),
            b: Uuid::from_u128(4),
            value: 6.0,
            axis: DistanceAxis::Aligned,
        }
    );
}
#[test]
fn circles_on_one_center_have_no_center_distance() {
    let mut sketch = sketch();
    sketch.entities.push((
        Uuid::from_u128(13),
        SketchEntity::Circle {
            center: Uuid::from_u128(3),
            radius: 1.0,
        },
    ));
    let circles = [
        SketchPick::Entity(Uuid::from_u128(12)),
        SketchPick::Entity(Uuid::from_u128(13)),
    ];
    assert!(measure(&sketch, &circles).is_none());
}

#[test]
fn two_joined_lines_show_and_take_the_corner_between_them() {
    use modeling_module::operation::sketch::SketchChange;
    use modeling_module::operation::sketch_solve::{apply_solution, solve_sketch};
    use modeling_module::operation::Operation;
    let point = |id, x, y| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let line = |id, start, end| {
        (
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        )
    };
    let mut sketch = Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 10.0, 0.0), point(3, 3.0, -7.0)],
        entities: vec![line(11, 1, 2), line(12, 2, 3)],
        ..Sketch::default()
    };
    let lines = [
        SketchPick::Entity(Uuid::from_u128(11)),
        SketchPick::Entity(Uuid::from_u128(12)),
    ];
    let ruler = dimension_for(&sketch, &lines).unwrap();
    assert!((ruler.value - 45.0).abs() < 1e-9, "{}", ruler.value);

    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: ruler.constraint_with(30.0),
    });
    let solved = solve_sketch(&sketch, None);
    apply_solution(&mut sketch, &solved);
    sketch.constraints.clear();
    let ruler = dimension_for(&sketch, &lines).unwrap();
    assert!((ruler.value - 30.0).abs() < 1e-6, "{}", ruler.value);
}

#[test]
fn two_lines_at_an_angle_measure_it() {
    let mut sketch = sketch();
    sketch.points.push((
        Uuid::from_u128(4),
        SketchPoint {
            pos: Point2D::new(5.0, 0.0),
            fixed: false,
        },
    ));
    sketch.entities.push((
        Uuid::from_u128(13),
        SketchEntity::Line {
            start: Uuid::from_u128(1),
            end: Uuid::from_u128(4),
        },
    ));
    let lines = [
        SketchPick::Entity(Uuid::from_u128(11)),
        SketchPick::Entity(Uuid::from_u128(13)),
    ];
    let ruler = measure(&sketch, &lines).unwrap();
    assert_eq!(ruler.measure, Measure::Angle);
    assert!((ruler.value - 4f64.atan2(3.0).to_degrees()).abs() < 1e-9);
}

#[test]
fn an_angle_to_an_axis_shows_its_value_mid_arc_at_the_lines_middle() {
    let picks = [
        SketchPick::Entity(Uuid::from_u128(11)),
        SketchPick::Entity(X_AXIS),
    ];
    let ruler = measure(&sketch(), &picks).unwrap();
    let (_, label) = ruler.layout(None, 1.0);
    let half = 4f64.atan2(3.0) / 2.0;
    let expected = Point2D::new(2.5 * half.cos(), 2.5 * half.sin());
    assert!(label.distance(expected) < 1e-6, "{label:?}");
}

#[test]
fn an_angle_to_an_axis_measures_on_the_lines_side_of_the_corner() {
    let mut sketch = sketch();
    sketch.points[0].1.pos = Point2D::new(-10.0, 0.0);
    sketch.points[1].1.pos = Point2D::new(-13.0, 4.0);
    let picks = [
        SketchPick::Entity(Uuid::from_u128(11)),
        SketchPick::Entity(X_AXIS),
    ];
    let ruler = measure(&sketch, &picks).unwrap();
    assert!(
        (ruler.value - 4f64.atan2(3.0).to_degrees()).abs() < 1e-9,
        "{}",
        ruler.value
    );
}

#[test]
fn a_stored_obtuse_angle_from_an_axis_shows_its_value_on_the_lines_side() {
    use modeling_workspace::viewport::ruler::Ruler;
    let mut sketch = sketch();
    let (sin, cos) = 120f64.to_radians().sin_cos();
    sketch.points[1].1.pos = Point2D::new(5.0 * cos, 5.0 * sin);
    let angle = SketchConstraint::Angle {
        a: X_AXIS,
        b: Uuid::from_u128(11),
        radians: 120f64.to_radians(),
        reversed: false,
    };
    let (_, label) = Ruler::of(&sketch, &angle).unwrap().layout(None, 1.0);
    let (sin, cos) = 60f64.to_radians().sin_cos();
    assert!(
        label.distance(Point2D::new(2.5 * cos, 2.5 * sin)) < 1e-6,
        "{label:?}"
    );
}

#[test]
fn a_driving_dimension_follows_the_drag_preview() {
    use modeling_workspace::viewport::ruler::of_dimension;
    let mut sketch = sketch();
    let constraint = SketchConstraint::Distance {
        a: Uuid::from_u128(1),
        b: Uuid::from_u128(2),
        value: 5.0,
        axis: DistanceAxis::Aligned,
    };
    sketch
        .constraints
        .push((Uuid::from_u128(21), constraint.clone()));
    let moved = [
        (Uuid::from_u128(1), Point2D::new(10.0, 0.0)),
        (Uuid::from_u128(2), Point2D::new(13.0, 4.0)),
    ];
    let ruler = of_dimension(&sketch, Uuid::from_u128(21), &constraint, &moved, &[]).unwrap();
    assert_eq!((ruler.from, ruler.to), (moved[0].1, moved[1].1));
}

#[test]
fn a_length_runs_its_line_on_to_a_value_past_its_end() {
    let ruler = measure(&sketch(), &[SketchPick::Entity(Uuid::from_u128(11))]).unwrap();
    let past = Point2D::new(5.2, 8.6);
    let (from, to) = ruler.run_on(Some(past), 1.0).unwrap();
    assert!(from.distance(Point2D::new(2.2, 4.6)) < 1e-9, "{from:?}");
    assert!(to.distance(past) < 1e-9, "{to:?}");
    assert_eq!(ruler.run_on(Some(Point2D::new(0.7, 2.6)), 1.0), None);
}
