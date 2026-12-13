use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_commit::{
    add_constraints, drive_dimension, solve_edit, AddError, Adding, EditError,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::ConstraintKind;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn point(n: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    (
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    )
}

fn line(n: u128, start: u128, end: u128) -> (Uuid, SketchEntity) {
    (
        id(n),
        SketchEntity::Line {
            start: id(start),
            end: id(end),
        },
    )
}

fn with(mut sketch: Sketch, changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

fn constrained(n: u128, constraint: SketchConstraint) -> SketchChange {
    SketchChange::AddConstraint {
        id: id(n),
        constraint,
    }
}

/// Line 11 from (0, 0) to (10, 0).
fn one_line() -> Sketch {
    Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 10.0, 0.0)],
        entities: vec![line(11, 1, 2)],
        ..Sketch::default()
    }
}

#[test]
fn an_edit_solves_from_the_walk_of_the_same_stored_sketch_only() {
    let stored = one_line();
    let walked = with(
        stored.clone(),
        [SketchChange::MovePoint {
            id: id(2),
            pos: Point2D::new(20.0, 0.0),
        }],
    );
    let edit = SketchChange::SetConstruction {
        id: id(11),
        construction: true,
    };

    let followed = solve_edit(&stored, Some((&stored, &walked)), vec![edit.clone()], false);
    let older = with(stored.clone(), [edit.clone()]);
    let stale = solve_edit(&stored, Some((&older, &walked)), vec![edit.clone()], false);

    let moved = SketchChange::MovePoint {
        id: id(2),
        pos: Point2D::new(20.0, 0.0),
    };
    assert_eq!(followed, Ok(vec![moved, edit.clone()]));
    assert_eq!(stale, Ok(vec![edit]));
}

#[test]
fn an_edit_collapsing_a_line_is_refused_only_while_keeping_shape() {
    let sketch = with(
        one_line(),
        [constrained(
            21,
            SketchConstraint::Horizontal { line: id(11) },
        )],
    );
    let vertical = constrained(22, SketchConstraint::Vertical { line: id(11) });

    assert_eq!(
        solve_edit(&sketch, None, vec![vertical.clone()], true),
        Err(EditError::Collapses(Collapse::Curve(id(11))))
    );
    assert!(solve_edit(&sketch, None, vec![vertical], false).is_ok());
}

#[test]
fn a_collapse_the_sketch_had_before_refuses_nothing() {
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0),
            point(2, 0.0, 0.0),
            point(3, 5.0, 5.0),
            point(4, 9.0, 5.0),
        ],
        entities: vec![line(11, 1, 2), line(12, 3, 4)],
        ..Sketch::default()
    };
    let horizontal = constrained(21, SketchConstraint::Horizontal { line: id(12) });

    assert!(solve_edit(&sketch, None, vec![horizontal], true).is_ok());
}

#[test]
fn constraints_added_together_leave_out_those_the_others_imply() {
    let sketch = with(
        Sketch {
            points: vec![
                point(1, 0.0, 0.0),
                point(2, 10.0, 0.0),
                point(3, 0.0, 5.0),
                point(4, 10.0, 5.0),
                point(5, 0.0, 10.0),
                point(6, 10.0, 14.0),
            ],
            entities: vec![line(11, 1, 2), line(12, 3, 4), line(13, 5, 6)],
            ..Sketch::default()
        },
        [
            constrained(21, SketchConstraint::Horizontal { line: id(11) }),
            constrained(
                22,
                SketchConstraint::Parallel {
                    a: id(11),
                    b: id(12),
                },
            ),
        ],
    );
    let horizontal = |n| SketchConstraint::Horizontal { line: id(n) };

    let adding = add_constraints(
        &sketch,
        ConstraintKind::Horizontal,
        vec![horizontal(12), horizontal(13)],
        None,
        false,
    );

    let Ok(Adding::Constrains { changes, added }) = adding else {
        panic!("expected the slanted line's Horizontal, got {adding:?}");
    };
    let constraints: Vec<&SketchConstraint> = changes
        .iter()
        .filter_map(|c| match c {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint),
            _ => None,
        })
        .collect();
    assert_eq!(constraints, [&horizontal(13)]);
    assert!(added.is_some());
}

#[test]
fn a_symmetric_whose_mirror_line_ends_at_its_point_is_refused() {
    let sketch = Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 0.0, 10.0), point(3, 5.0, 5.0)],
        entities: vec![line(11, 1, 2)],
        ..Sketch::default()
    };
    let symmetric = SketchConstraint::Symmetric {
        a: id(1),
        b: id(3),
        axis: id(11),
    };

    assert_eq!(
        add_constraints(
            &sketch,
            ConstraintKind::Symmetric,
            vec![symmetric],
            None,
            false
        ),
        Err(AddError::OnMirrorLine(id(1)))
    );
}

#[test]
fn a_typed_first_length_scales_its_placed_value_with_the_sketch() {
    let width = SketchConstraint::Distance {
        a: id(1),
        b: id(2),
        value: 5.0,
        axis: DistanceAxis::Aligned,
    };
    let placement = DimensionPlacement {
        along: Some(2.0),
        across: -4.0,
    };

    let adding = add_constraints(
        &one_line(),
        ConstraintKind::Dimension,
        vec![width],
        Some(placement),
        true,
    );

    let Ok(Adding::Constrains {
        changes,
        added: Some(added),
    }) = adding
    else {
        panic!("expected the width, got {adding:?}");
    };
    assert!(changes.contains(&SketchChange::PlaceDimension {
        id: added,
        at: DimensionPlacement {
            along: Some(1.0),
            across: -2.0,
        },
    }));
}

#[test]
fn a_driven_dimension_drives_once_nothing_else_defines_it() {
    let length = SketchConstraint::Distance {
        a: id(1),
        b: id(2),
        value: 10.0,
        axis: DistanceAxis::Aligned,
    };
    let sketch = with(
        one_line(),
        [
            constrained(21, length),
            SketchChange::SetDriven {
                id: id(21),
                driven: true,
            },
        ],
    );

    assert_eq!(
        drive_dimension(&sketch, id(21), 15.0),
        Ok(vec![
            SketchChange::SetConstraintValue {
                id: id(21),
                value: 15.0,
            },
            SketchChange::SetDriven {
                id: id(21),
                driven: false,
            },
        ])
    );
}
