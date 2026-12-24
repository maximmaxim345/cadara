use modeling_module::operation::sketch::{
    projected_point_ids, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPoint, ORIGIN, Y_AXIS,
};
use modeling_module::operation::sketch_commit::on_mirror_line;
use modeling_module::operation::sketch_solve::{apply_solution, solve_sketch};
use modeling_module::operation::Operation;
use modeling_module::session_data::ConstraintKind;
use modeling_workspace::viewport::constrain::{click, evaluate, placing_pick, Click, Fit};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use uuid::Uuid;

const LINE_A: SketchPick = SketchPick::Entity(Uuid::from_u128(11));
const LINE_B: SketchPick = SketchPick::Entity(Uuid::from_u128(12));
const LINE_C: SketchPick = SketchPick::Entity(Uuid::from_u128(13));
const FREE_1: SketchPick = SketchPick::Point(Uuid::from_u128(7));
const FREE_2: SketchPick = SketchPick::Point(Uuid::from_u128(8));

/// Three lines from the origin and two loose points.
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
    let line = |id, end| {
        (
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(end),
            },
        )
    };
    Sketch {
        points: vec![
            point(1, 0.0, 0.0),
            point(2, 1.0, 0.0),
            point(3, 0.0, 1.0),
            point(4, 1.0, 1.0),
            point(7, 2.0, 2.0),
            point(8, 3.0, 2.0),
        ],
        entities: vec![line(11, 2), line(12, 3), line(13, 4)],
        ..Sketch::default()
    }
}

#[test]
fn perpendicular_needs_exactly_two_lines() {
    let sketch = sketch();
    let fit = |picks: &[SketchPick]| evaluate(ConstraintKind::Perpendicular, &sketch, picks);
    assert_eq!(fit(&[]), Fit::Prefix);
    assert_eq!(fit(&[LINE_A]), Fit::Prefix);
    assert_eq!(
        fit(&[LINE_A, LINE_B]),
        Fit::Complete(vec![SketchConstraint::Perpendicular {
            a: Uuid::from_u128(11),
            b: Uuid::from_u128(12),
        }])
    );
    assert!(matches!(fit(&[LINE_A, FREE_1]), Fit::Invalid(_)));
    assert!(
        matches!(fit(&[LINE_A, LINE_B, LINE_C]), Fit::Invalid(_)),
        "an oversized selection is invalid, never trimmed"
    );
}

#[test]
fn symmetric_fills_roles_by_type_in_any_order() {
    let sketch = sketch();
    let fit = |picks: &[SketchPick]| evaluate(ConstraintKind::Symmetric, &sketch, picks);
    assert_eq!(
        fit(&[LINE_A, FREE_1, FREE_2]),
        fit(&[FREE_1, FREE_2, LINE_A])
    );
    assert!(matches!(fit(&[FREE_1, LINE_A]), Fit::Prefix));
}

/// Sides 21 (left, drawn up) and 22 (right, drawn down) of a box across the Y axis, and its top corners 5 and 6.
fn two_sides() -> Sketch {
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
    Sketch {
        points: vec![
            point(3, -2.0, 0.0),
            point(5, -2.0, 1.0),
            point(6, 2.0, 1.0),
            point(4, 2.0, 0.0),
        ],
        entities: vec![line(21, 3, 5), line(22, 6, 4)],
        ..Sketch::default()
    }
}

#[test]
fn symmetric_mirrors_two_lines_about_the_axis_in_any_order() {
    let sketch = two_sides();
    let (left, right) = (
        SketchPick::Entity(Uuid::from_u128(21)),
        SketchPick::Entity(Uuid::from_u128(22)),
    );
    let axis = SketchPick::Entity(Y_AXIS);
    let fit = |picks: &[SketchPick]| evaluate(ConstraintKind::Symmetric, &sketch, picks);
    assert_eq!(fit(&[left, right]), Fit::Prefix);
    let mirrored = |a, b| SketchConstraint::Symmetric {
        a: Uuid::from_u128(a),
        b: Uuid::from_u128(b),
        axis: Y_AXIS,
    };
    let expected = Fit::Complete(vec![mirrored(3, 4), mirrored(5, 6)]);
    assert_eq!(fit(&[left, right, axis]), expected);
    assert_eq!(fit(&[axis, left, right]), expected);
}

#[test]
fn symmetric_finds_a_picked_point_its_mirror_line_runs_through() {
    let sketch = two_sides();
    let fit = |axis| {
        evaluate(
            ConstraintKind::Symmetric,
            &sketch,
            &[
                SketchPick::Point(Uuid::from_u128(5)),
                SketchPick::Point(Uuid::from_u128(6)),
                SketchPick::Entity(axis),
            ],
        )
    };
    let through = |fit: Fit| match fit {
        Fit::Complete(constraints) => on_mirror_line(&sketch, &constraints[0]),
        _ => None,
    };
    assert_eq!(through(fit(Uuid::from_u128(21))), Some(Uuid::from_u128(5)));
    assert_eq!(through(fit(Y_AXIS)), None);
}

#[test]
fn picking_completes_the_same_constraint_as_selecting() {
    let sketch = sketch();
    let mut picks = vec![];
    let kind = ConstraintKind::Perpendicular;
    assert_eq!(
        click(kind, &sketch, &mut picks, Some(LINE_A)),
        Click::Changed
    );
    assert_eq!(
        click(kind, &sketch, &mut picks, None),
        Click::Ignored,
        "empty canvas keeps the picks"
    );
    assert_eq!(
        click(kind, &sketch, &mut picks, Some(FREE_1)),
        Click::Rejected
    );
    let selected = evaluate(kind, &sketch, &[LINE_A, LINE_B]);
    let picked = click(kind, &sketch, &mut picks, Some(LINE_B));
    assert!(picks.is_empty());
    assert!(matches!(
        (picked, selected),
        (Click::Complete(picked), Fit::Complete(selected)) if picked == selected
    ));
}

#[test]
fn coincident_on_a_curve_becomes_point_on_entity() {
    let sketch = sketch();
    assert_eq!(
        evaluate(ConstraintKind::Coincident, &sketch, &[LINE_A, FREE_1]),
        Fit::Complete(vec![SketchConstraint::PointOnEntity {
            point: Uuid::from_u128(7),
            entity: Uuid::from_u128(11),
        }])
    );
}

#[test]
fn a_dimension_waits_for_placement_so_a_second_line_makes_an_angle() {
    let sketch = sketch();
    let mut picks = vec![];
    let kind = ConstraintKind::Dimension;
    assert_eq!(
        click(kind, &sketch, &mut picks, Some(LINE_A)),
        Click::Changed
    );
    assert_eq!(
        click(kind, &sketch, &mut picks, Some(LINE_B)),
        Click::Changed
    );
    assert!(matches!(
        click(kind, &sketch, &mut picks, None),
        Click::Place(constraints)
            if matches!(constraints[..], [SketchConstraint::Angle { .. }])
    ));
}

#[test]
fn placing_a_dimension_clears_the_picks_so_the_next_pick_starts_another() {
    let sketch = sketch();
    let mut picks = vec![LINE_A];
    let kind = ConstraintKind::Dimension;
    assert!(matches!(
        click(kind, &sketch, &mut picks, None),
        Click::Place(_)
    ));
    assert!(picks.is_empty());
}

#[test]
fn a_point_line_dimension_refuses_the_line_s_own_endpoint() {
    let sketch = sketch();
    let fit = |picks: &[SketchPick]| evaluate(ConstraintKind::Dimension, &sketch, picks);
    let end = SketchPick::Point(Uuid::from_u128(2));
    assert!(matches!(fit(&[LINE_A, end]), Fit::Invalid(_)));
    assert_eq!(
        fit(&[LINE_A, FREE_1]),
        Fit::Complete(vec![SketchConstraint::PointLineDistance {
            point: Uuid::from_u128(7),
            line: Uuid::from_u128(11),
            value: 2.0,
        }])
    );
}

#[test]
fn a_dimension_between_parallel_lines_measures_their_distance() {
    let mut sketch = sketch();
    for (id, x) in [(9, 2.5), (10, 0.5)] {
        sketch.points.push((
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, 3.0),
                fixed: false,
            },
        ));
    }
    sketch.entities.push((
        Uuid::from_u128(14),
        SketchEntity::Line {
            start: Uuid::from_u128(9),
            end: Uuid::from_u128(10),
        },
    ));
    assert_eq!(
        evaluate(
            ConstraintKind::Dimension,
            &sketch,
            &[LINE_A, SketchPick::Entity(Uuid::from_u128(14))]
        ),
        Fit::Complete(vec![SketchConstraint::PointLineDistance {
            point: Uuid::from_u128(10),
            line: Uuid::from_u128(11),
            value: 3.0,
        }])
    );
}

#[test]
fn horizontal_on_two_points_levels_them_or_their_line() {
    let sketch = sketch();
    let fit = |picks: &[SketchPick]| evaluate(ConstraintKind::Horizontal, &sketch, picks);
    assert_eq!(fit(&[FREE_1]), Fit::Prefix);
    assert_eq!(
        fit(&[FREE_1, FREE_2]),
        Fit::Complete(vec![SketchConstraint::HorizontalPoints {
            a: Uuid::from_u128(7),
            b: Uuid::from_u128(8),
        }])
    );
    assert_eq!(
        fit(&[
            SketchPick::Point(Uuid::from_u128(2)),
            SketchPick::Point(Uuid::from_u128(1))
        ]),
        Fit::Complete(vec![SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        }])
    );
}

#[test]
fn midpoint_of_three_points_puts_the_last_between_the_others_or_on_their_line() {
    let sketch = sketch();
    let fit = |picks: &[SketchPick]| evaluate(ConstraintKind::Midpoint, &sketch, picks);
    assert_eq!(fit(&[FREE_1, FREE_2]), Fit::Prefix);
    assert_eq!(
        fit(&[FREE_1, FREE_2, SketchPick::Point(ORIGIN)]),
        Fit::Complete(vec![SketchConstraint::MidpointBetween {
            point: ORIGIN,
            a: Uuid::from_u128(7),
            b: Uuid::from_u128(8),
        }])
    );
    assert_eq!(
        fit(&[
            SketchPick::Point(Uuid::from_u128(2)),
            SketchPick::Point(Uuid::from_u128(1)),
            FREE_1
        ]),
        Fit::Complete(vec![SketchConstraint::Midpoint {
            point: Uuid::from_u128(7),
            line: Uuid::from_u128(11),
        }])
    );
}

#[test]
fn a_line_can_be_made_parallel_to_an_axis_but_an_axis_not_horizontal() {
    use modeling_module::operation::sketch::X_AXIS;
    let sketch = sketch();
    let axis = SketchPick::Entity(X_AXIS);
    assert_eq!(
        evaluate(ConstraintKind::Parallel, &sketch, &[LINE_B, axis]),
        Fit::Complete(vec![SketchConstraint::Parallel {
            a: Uuid::from_u128(12),
            b: X_AXIS,
        }])
    );
    assert!(matches!(
        evaluate(ConstraintKind::Horizontal, &sketch, &[axis]),
        Fit::Invalid(_)
    ));
}

const BIG: SketchPick = SketchPick::Entity(Uuid::from_u128(31));
const INNER: SketchPick = SketchPick::Entity(Uuid::from_u128(32));
const OUTER: SketchPick = SketchPick::Entity(Uuid::from_u128(33));
const TWIN: SketchPick = SketchPick::Entity(Uuid::from_u128(34));

/// A big circle with one circle inside it, one beside it, and an equal one overlapping it.
fn circles() -> Sketch {
    let circle = |id, center: u128, x, radius| {
        (
            (
                Uuid::from_u128(center),
                SketchPoint {
                    pos: Point2D::new(x, 0.0),
                    fixed: false,
                },
            ),
            (
                Uuid::from_u128(id),
                SketchEntity::Circle {
                    center: Uuid::from_u128(center),
                    radius,
                },
            ),
        )
    };
    let (points, entities) = [
        circle(31, 5, 0.0, 10.0),
        circle(32, 6, 3.0, 4.0),
        circle(33, 9, 20.0, 5.0),
        circle(34, 10, 2.4, 10.0),
    ]
    .into_iter()
    .unzip();
    Sketch {
        points,
        entities,
        ..Sketch::default()
    }
}

#[test]
fn tangent_circles_touch_from_inside_when_one_lies_in_the_other() {
    let sketch = circles();
    let internal = |picks: &[SketchPick]| match evaluate(ConstraintKind::Tangent, &sketch, picks) {
        Fit::Complete(c) => match c[..] {
            [SketchConstraint::Tangent { internal, .. }] => internal,
            _ => panic!("{c:?}"),
        },
        fit => panic!("{fit:?}"),
    };
    assert!(internal(&[INNER, BIG]));
    assert!(!internal(&[BIG, OUTER]));
    assert!(
        !internal(&[BIG, TWIN]),
        "equal circles never touch from inside"
    );
}

#[test]
fn tangent_circles_keep_their_side_when_the_shared_point_goes() {
    let point = |id, x, y| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let circle = |id, center, radius| {
        (
            Uuid::from_u128(id),
            SketchEntity::Circle {
                center: Uuid::from_u128(center),
                radius,
            },
        )
    };
    let held = |id, entity| {
        (
            Uuid::from_u128(id),
            SketchConstraint::PointOnEntity {
                point: Uuid::from_u128(3),
                entity: Uuid::from_u128(entity),
            },
        )
    };
    // The radii meet at 85 degrees on the shared point, closer to touching from outside by distance.
    let (sin, cos) = 85f64.to_radians().sin_cos();
    let mut sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0),
            point(2, 4.0f64.mul_add(-cos, 10.0), -4.0 * sin),
            point(3, 10.0, 0.0),
        ],
        entities: vec![circle(41, 1, 10.0), circle(42, 2, 4.0)],
        constraints: vec![held(51, 41), held(52, 42)],
        ..Sketch::default()
    };
    let picks = [
        SketchPick::Entity(Uuid::from_u128(41)),
        SketchPick::Entity(Uuid::from_u128(42)),
    ];
    let Fit::Complete(tangent) = evaluate(ConstraintKind::Tangent, &sketch, &picks) else {
        panic!("two circles complete Tangent");
    };
    for constraint in tangent {
        sketch.apply_change(SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint,
        });
    }
    let solved = solve_sketch(&sketch, None);
    apply_solution(&mut sketch, &solved);
    sketch.apply_change(SketchChange::DeleteConstraint {
        id: Uuid::from_u128(52),
    });
    let solved = solve_sketch(&sketch, None);
    let (c1, c2) = (solved.positions[0].1, solved.positions[1].1);
    let (r1, r2) = (solved.radii[0].1, solved.radii[1].1);
    assert!(
        (c1.distance(c2) - (r1 - r2).abs()).abs() < 1e-6,
        "{c1:?} {c2:?} {r1} {r2}"
    );
}

#[test]
fn coincident_on_two_circles_makes_them_concentric() {
    let sketch = circles();
    let concentric = evaluate(ConstraintKind::Concentric, &sketch, &[INNER, BIG]);
    assert_eq!(
        concentric,
        Fit::Complete(vec![SketchConstraint::Concentric {
            a: Uuid::from_u128(32),
            b: Uuid::from_u128(31),
        }])
    );
    assert_eq!(
        evaluate(ConstraintKind::Coincident, &sketch, &[INNER, BIG]),
        concentric
    );
}

#[test]
fn applying_an_automatic_constraint_again_keeps_it() {
    use modeling_module::operation::sketch_commit::keep_changes;
    let mut sketch = sketch();
    let horizontal = SketchConstraint::Horizontal {
        line: Uuid::from_u128(11),
    };
    for change in [
        SketchChange::AddConstraint {
            id: Uuid::from_u128(21),
            constraint: horizontal.clone(),
        },
        SketchChange::SetAutomatic {
            id: Uuid::from_u128(21),
            snapped: Some(Uuid::from_u128(11)),
        },
    ] {
        sketch.apply_change(change);
    }
    assert_eq!(
        keep_changes(&sketch, &[horizontal]),
        [SketchChange::SetAutomatic {
            id: Uuid::from_u128(21),
            snapped: None,
        }]
    );
}

#[test]
fn a_placing_click_near_an_axis_places_the_dimension() {
    let sketch = sketch();
    let y_axis = Some(SketchPick::Entity(Y_AXIS));
    let pick = |picks: &[SketchPick], x: f64, touch: bool| {
        placing_pick(
            ConstraintKind::Dimension,
            &sketch,
            picks,
            y_axis,
            Point2D::new(x, 0.5),
            100.0,
            touch,
        )
    };
    assert_eq!(pick(&[LINE_A], 0.04, false), None);
    assert_eq!(pick(&[LINE_A], 0.01, false), y_axis);
    assert_eq!(pick(&[], 0.04, false), y_axis);
}

#[test]
fn a_placing_finger_takes_an_axis_from_farther_than_a_mouse() {
    let sketch = sketch();
    let y_axis = Some(SketchPick::Entity(Y_AXIS));
    let pick = |touch| {
        placing_pick(
            ConstraintKind::Dimension,
            &sketch,
            &[LINE_A],
            y_axis,
            Point2D::new(0.08, 0.5),
            100.0,
            touch,
        )
    };
    assert_eq!(pick(true), y_axis);
    assert_eq!(pick(false), None);
}

#[test]
fn a_placing_click_on_an_axis_upgrades_also_when_the_axis_adds_nothing() {
    let mut sketch = sketch();
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        },
    });
    let y_axis = Some(SketchPick::Entity(Y_AXIS));
    assert_eq!(
        placing_pick(
            ConstraintKind::Dimension,
            &sketch,
            &[LINE_A],
            y_axis,
            Point2D::new(0.0, 0.5),
            100.0,
            false,
        ),
        y_axis
    );
}

#[test]
fn a_placing_click_on_a_curve_the_dimension_cannot_take_places_it() {
    let sketch = sketch();
    let mut picks = vec![FREE_1, FREE_2];
    assert!(matches!(
        click(ConstraintKind::Dimension, &sketch, &mut picks, Some(LINE_A)),
        Click::Place(constraints)
            if matches!(constraints[..], [SketchConstraint::Distance { .. }])
    ));
}

#[test]
fn fix_takes_points_and_curves_together_and_leaves_the_ends_to_their_curve() {
    let sketch = sketch();
    let end = SketchPick::Point(Uuid::from_u128(2));
    assert_eq!(
        evaluate(ConstraintKind::Fix, &sketch, &[end, FREE_1, LINE_A]),
        Fit::Complete(vec![
            SketchConstraint::Fix {
                geometry: Uuid::from_u128(7)
            },
            SketchConstraint::Fix {
                geometry: Uuid::from_u128(11)
            },
        ])
    );
}

#[test]
fn fix_refuses_the_origin_the_axes_and_projected_geometry() {
    let mut sketch = sketch();
    let edge = Uuid::from_u128(30);
    let [start, end, _] = projected_point_ids(edge);
    for (id, x) in [(start, 5.0), (end, 6.0)] {
        let pos = Point2D::new(x, 5.0);
        sketch.points.push((id, SketchPoint { pos, fixed: true }));
    }
    sketch
        .entities
        .push((edge, SketchEntity::Line { start, end }));
    for pick in [
        SketchPick::Point(ORIGIN),
        SketchPick::Entity(Y_AXIS),
        SketchPick::Point(start),
        SketchPick::Entity(edge),
    ] {
        assert!(
            matches!(
                evaluate(ConstraintKind::Fix, &sketch, &[pick]),
                Fit::Invalid(_)
            ),
            "{pick:?}"
        );
    }
}

#[test]
fn collinear_takes_two_lines_or_a_line_and_an_axis() {
    let sketch = sketch();
    let kind = ConstraintKind::Collinear;
    let (SketchPick::Entity(a), SketchPick::Entity(b)) = (LINE_A, LINE_B) else {
        panic!("two lines");
    };
    let axis = SketchPick::Entity(Y_AXIS);
    assert_eq!(evaluate(kind, &sketch, &[LINE_A]), Fit::Prefix);
    assert_eq!(
        evaluate(kind, &sketch, &[LINE_A, LINE_B]),
        Fit::Complete(vec![SketchConstraint::Collinear { a, b }])
    );
    assert_eq!(
        evaluate(kind, &sketch, &[axis, LINE_B]),
        Fit::Complete(vec![SketchConstraint::Collinear { a: Y_AXIS, b }])
    );
    assert!(matches!(
        evaluate(kind, &sketch, &[LINE_A, FREE_1]),
        Fit::Invalid(_)
    ));
}
