use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::session_data::ConstraintKind;
use modeling_workspace::viewport::constrain::{click, evaluate, Click, Fit};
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
