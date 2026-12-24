// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    X_AXIS,
};
use modeling_module::operation::sketch_freedom::{SketchFreedom, Slide};
use modeling_module::operation::sketch_pattern::{
    mixed_copy_id, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_solve::sketch_freedom;
use modeling_module::operation::Operation;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// Points 1 to n at `corners`, joined by lines 11 to 10 + n in a closed loop, or an open chain for two points.
fn outline(corners: &[(f64, f64)], fixed: &[u128]) -> Sketch {
    let n = corners.len() as u128;
    let points = (1..=n)
        .zip(corners)
        .map(|(i, &(x, y))| {
            (
                id(i),
                SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: fixed.contains(&i),
                },
            )
        })
        .collect();
    let lines = if n == 2 { 1 } else { n };
    let entities = (0..lines)
        .map(|i| {
            (
                id(11 + i),
                SketchEntity::Line {
                    start: id(1 + i),
                    end: id(1 + (i + 1) % n),
                },
            )
        })
        .collect();
    Sketch {
        points,
        entities,
        ..Sketch::default()
    }
}

fn length(a: u128, b: u128, value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a: id(a),
        b: id(b),
        value,
        axis: DistanceAxis::Aligned,
    }
}

/// A unit square, horizontal and vertical sides, its width dimensioned.
fn square(fixed: &[u128], height: bool) -> Sketch {
    let mut sketch = outline(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], fixed);
    sketch.constraints = vec![
        (id(21), SketchConstraint::Horizontal { line: id(11) }),
        (id(22), SketchConstraint::Horizontal { line: id(13) }),
        (id(23), SketchConstraint::Vertical { line: id(12) }),
        (id(24), SketchConstraint::Vertical { line: id(14) }),
        (id(25), length(1, 2, 1.0)),
    ];
    if height {
        sketch.constraints.push((id(26), length(1, 4, 1.0)));
    }
    sketch
}

fn point(sketch: &mut Sketch, n: u128, (x, y): (f64, f64), fixed: bool) {
    sketch.points.push((
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed,
        },
    ));
}

fn on(point: u128, entity: u128) -> SketchConstraint {
    SketchConstraint::PointOnEntity {
        point: id(point),
        entity: id(entity),
    }
}

fn slide_of(freedom: &SketchFreedom, point: u128) -> Option<Slide> {
    freedom
        .slides
        .iter()
        .find(|(p, _)| *p == id(point))
        .map(|(_, slide)| *slide)
}

#[test]
fn only_points_that_can_move_are_free_and_slide_where_they_can() {
    let freedom = sketch_freedom(&square(&[1], false));
    assert_eq!(slide_of(&freedom, 1), None);
    assert_eq!(slide_of(&freedom, 2), None);
    for top in [3, 4] {
        let Some(Slide::Along(direction)) = slide_of(&freedom, top) else {
            panic!("the top corners slide up and down: {freedom:?}");
        };
        assert!(direction.x.abs() < 1e-9 && (direction.y - 1.0).abs() < 1e-9);
    }
}

#[test]
fn a_dimensioned_line_end_turns_about_its_fixed_start() {
    let mut sketch = outline(&[(0.0, 0.0), (3.0, 4.0)], &[1]);
    sketch.constraints = vec![(id(21), length(1, 2, 5.0))];
    let freedom = sketch_freedom(&sketch);
    let Some(Slide::Along(direction)) = slide_of(&freedom, 2) else {
        panic!("the end only moves on its circle: {freedom:?}");
    };
    assert!(
        direction.x.mul_add(3.0, direction.y * 4.0).abs() < 1e-6,
        "{direction:?}"
    );
    assert!(freedom.groups.is_empty(), "one free point is no group");
}

#[test]
fn points_at_fixed_distances_move_as_one_group() {
    let freedom = sketch_freedom(&square(&[], true));
    assert_eq!(freedom.groups.len(), 1, "{freedom:?}");
    let group = &freedom.groups[0];
    assert_eq!(group.points.len(), 4);
    assert_eq!(group.slide, Some(Slide::Anywhere));
    assert!(
        !group.turns,
        "horizontal and vertical sides keep it from turning"
    );
    assert!((group.center.x - 0.5).abs() < 1e-9 && (group.center.y - 0.5).abs() < 1e-9);
}

#[test]
fn a_straight_chain_of_lengths_folds_and_is_no_group() {
    for turn in 0..24 {
        let angle = f64::from(turn) * 0.26;
        let along = |reach: f64| (reach * angle.cos(), reach * angle.sin());
        let mut sketch = outline(&[along(0.0), along(3.0), along(7.0)], &[]);
        sketch.constraints = vec![(id(21), length(1, 2, 3.0)), (id(22), length(2, 3, 4.0))];
        let groups = sketch_freedom(&sketch).groups;
        let together: Vec<&[Uuid]> = groups.iter().map(|g| &g.points[..]).collect();
        assert_eq!(together, [[id(1), id(2)]], "turned by {angle}");
    }
}

#[test]
fn a_floating_dimensioned_line_slides_and_turns() {
    let mut sketch = outline(&[(1.0, 1.0), (4.0, 5.0)], &[]);
    sketch.constraints = vec![(id(21), length(1, 2, 5.0))];
    let group = &sketch_freedom(&sketch).groups[0];
    assert_eq!(group.slide, Some(Slide::Anywhere));
    assert!(group.turns);
}

#[test]
fn a_group_pinned_at_a_point_only_turns() {
    let mut sketch = outline(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)], &[1]);
    sketch.constraints = vec![
        (id(21), length(1, 2, 1.0)),
        (id(22), length(2, 3, 1.0)),
        (id(23), length(3, 1, 2.0_f64.sqrt())),
    ];
    let freedom = sketch_freedom(&sketch);
    let group = &freedom.groups[0];
    assert_eq!(group.points, [id(2), id(3)]);
    assert_eq!(group.slide, None);
    assert!(group.turns);
}

#[test]
fn an_unconstrained_point_slides_anywhere() {
    let freedom = sketch_freedom(&outline(&[(0.0, 0.0), (2.0, 1.0)], &[]));
    assert_eq!(slide_of(&freedom, 1), Some(Slide::Anywhere));
}

#[test]
fn points_sliding_on_their_own_square_to_each_other_stay_apart() {
    let mut open_top = square(&[1], false);
    open_top.constraints.remove(1);

    let mut rails = Sketch::default();
    for (n, at) in [
        (1, (0.0, 0.0)),
        (2, (0.0, 1.0)),
        (3, (2.0, 0.0)),
        (4, (2.0, 1.0)),
    ] {
        point(&mut rails, n, at, true);
    }
    point(&mut rails, 5, (0.0, 0.5), false);
    point(&mut rails, 6, (2.0, 0.5), false);
    rails.entities = vec![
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
    ];
    rails.constraints = vec![(id(21), on(5, 11)), (id(22), on(6, 12))];

    let mut circle = Sketch::default();
    point(&mut circle, 1, (0.0, 0.0), true);
    point(&mut circle, 2, (1.0, 0.0), false);
    point(&mut circle, 3, (-1.0, 0.0), false);
    circle.entities = vec![(
        id(11),
        SketchEntity::Circle {
            center: id(1),
            radius: 1.0,
        },
    )];
    circle.constraints = vec![
        (
            id(21),
            SketchConstraint::Radius {
                entity: id(11),
                value: 1.0,
            },
        ),
        (id(22), on(2, 11)),
        (id(23), on(3, 11)),
    ];

    for (name, sketch) in [("open top", open_top), ("rails", rails), ("circle", circle)] {
        let freedom = sketch_freedom(&sketch);
        assert_eq!(freedom.slides.len(), 2, "{name}: {freedom:?}");
        assert!(freedom.groups.is_empty(), "{name}: {freedom:?}");
    }
}

#[test]
fn a_pattern_copy_slides_with_its_source() {
    let mut sketch = outline(&[(0.0, 0.0), (3.0, 4.0)], &[1]);
    sketch.constraints = vec![(id(21), length(1, 2, 5.0))];
    sketch.apply_change(SketchChange::SetPattern {
        id: id(100),
        pattern: SketchPattern::new(
            vec![id(11)],
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count: 2,
                    spacing: 15.0,
                },
                second: None,
            },
        ),
    });
    let copy = mixed_copy_id(id(100), id(2), 1);
    let freedom = sketch_freedom(&sketch);
    let slide = |point: Uuid| {
        freedom
            .slides
            .iter()
            .find(|(p, _)| *p == point)
            .map(|(_, s)| *s)
    };
    let (Some(Slide::Along(source)), Some(Slide::Along(copied))) = (slide(id(2)), slide(copy))
    else {
        panic!("the end and its copy turn about their fixed starts: {freedom:?}");
    };
    assert!((source.x - copied.x).abs() < 1e-6 && (source.y - copied.y).abs() < 1e-6);
    assert_eq!(freedom.groups.len(), 1, "{freedom:?}");
    let group = &freedom.groups[0];
    assert_eq!(group.points, [id(2), copy]);
    assert!(!group.turns, "a copy shifted along X keeps its offset");
}
