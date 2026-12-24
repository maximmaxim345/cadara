use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_commit::{
    add_constraints, drive_dimension, solve_edit, with_lost_polygons, AddError, Adding, EditError,
};
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{sketch_definition, solve_drag, solve_sketch};
use modeling_module::operation::Operation;
use modeling_module::profile::build_profile;
use modeling_module::session_data::ConstraintKind;
use sketch_solver::SolveStatus;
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

/// [`one_line`] with line 12 from its end to point 3, which the sketch does not hold.
fn a_line_without_its_end() -> Sketch {
    with(
        one_line(),
        [SketchChange::AddEntity {
            id: id(12),
            entity: line(12, 2, 3).1,
        }],
    )
}

#[test]
fn a_curve_on_a_point_the_sketch_lost_is_refused() {
    let onto_missing = |n| {
        vec![SketchChange::AddEntity {
            id: id(n),
            entity: line(n, 1, 3).1,
        }]
    };
    assert_eq!(
        solve_edit(&one_line(), None, onto_missing(12), false),
        Err(EditError::MissingPoint)
    );
    assert_eq!(
        solve_edit(&a_line_without_its_end(), None, onto_missing(13), false),
        Err(EditError::MissingPoint),
        "also in a sketch that holds one already"
    );

    let with_its_end = vec![
        SketchChange::AddPoint {
            id: id(3),
            point: point(3, 10.0, 8.0).1,
        },
        onto_missing(12).remove(0),
    ];
    assert!(solve_edit(&one_line(), None, with_its_end, false).is_ok());
}

#[test]
fn a_stored_line_without_its_end_replays_and_goes_with_the_next_edit() {
    let stored = a_line_without_its_end();
    assert_eq!(
        stored.entities,
        [line(11, 1, 2), line(12, 2, 3)],
        "a saved change applies as it did"
    );
    let edit = SketchChange::SetConstruction {
        id: id(11),
        construction: true,
    };

    let changes = solve_edit(&stored, None, vec![edit], false).expect("the edit is taken");

    let edited = with(stored, changes);
    assert_eq!(edited.entities, [line(11, 1, 2)]);
    assert_eq!(edited.construction, [id(11)]);
}

#[test]
fn a_sketch_with_curves_missing_a_point_still_solves_drags_and_finds_its_regions() {
    let curve = |n, entity| SketchChange::AddEntity { id: id(n), entity };
    let closed = with(
        one_line(),
        [
            SketchChange::AddPoint {
                id: id(3),
                point: point(3, 4.0, 9.0).1,
            },
            curve(12, line(12, 2, 3).1),
            curve(13, line(13, 3, 1).1),
        ],
    );
    let missing = with(
        closed.clone(),
        [
            curve(14, line(14, 2, 9).1),
            curve(
                15,
                SketchEntity::Circle {
                    center: id(9),
                    radius: 3.0,
                },
            ),
            curve(
                16,
                SketchEntity::Arc {
                    center: id(1),
                    start: id(2),
                    end: id(9),
                },
            ),
        ],
    );
    assert_eq!(missing.missing_a_point(), [id(14), id(15), id(16)]);
    let row = |direction| PatternRow {
        direction,
        count: 3,
        spacing: 20.0,
    };
    let patterns = [
        PatternKind::Mirror { axis: X_AXIS },
        PatternKind::Linear {
            first: row(X_AXIS),
            second: Some(row(Y_AXIS)),
        },
        PatternKind::Circular {
            center: ORIGIN,
            count: 3,
            angle: 1.0,
            spread: AngleSpread::Step,
        },
    ];

    assert_eq!(
        build_profile(id(100), &missing).regions.len(),
        build_profile(id(100), &closed).regions.len()
    );
    for (n, kind) in (30..).zip(patterns) {
        let sketch = with(
            missing.clone(),
            [SketchChange::SetPattern {
                id: id(n),
                pattern: SketchPattern {
                    sources: (11..=16).map(id).collect(),
                    kind,
                    mixed_ids: false,
                },
            }],
        );
        assert_eq!(
            solve_sketch(&sketch, None).status,
            SolveStatus::Converged,
            "pattern {n}"
        );
        let _ = sketch_definition(&sketch);
        let _ = build_profile(id(100), &sketch);
        for point in [1, 2, 3].map(id) {
            assert!(
                solve_drag(&sketch, point, Point2D::new(5.0, 5.0), &[], &[]).is_some(),
                "pattern {n}"
            );
        }
        let mut more = sketch.patterns[0].1.clone();
        match &mut more.kind {
            PatternKind::Linear { first, .. } => first.count = 5,
            PatternKind::Circular { count, .. } => *count = 5,
            _ => {}
        }
        let edit = SketchChange::SetPattern {
            id: id(n),
            pattern: more,
        };
        let changes = solve_edit(&sketch, None, vec![edit], true).expect("the edit is taken");
        let edited = with(sketch, changes);
        assert_eq!(edited.missing_a_point(), Vec::<Uuid>::new());
        assert_eq!(edited.patterns[0].1.sources, [id(11), id(12), id(13)]);
    }
}

/// Mirrors `sources` about line `axis` as pattern `n`.
fn mirror(n: u128, sources: Vec<Uuid>, axis: u128) -> SketchChange {
    SketchChange::SetPattern {
        id: id(n),
        pattern: SketchPattern {
            sources,
            kind: PatternKind::Mirror { axis: id(axis) },
            mixed_ids: false,
        },
    }
}

/// The changes drawing hexagon `n` of radius 3 around the point `center` at (`x`, `y`).
fn hexagon(n: u128, center: Uuid, (x, y): (f64, f64)) -> Vec<SketchChange> {
    let polygon = SketchPolygon {
        center,
        sides: 6,
        fit: PolygonFit::Inscribed,
    };
    let corner = polygon_part(id(n), PolygonPart::Corner(0));
    vec![
        SketchChange::AddPoint {
            id: corner,
            point: SketchPoint {
                pos: Point2D::new(x + 3.0, y),
                fixed: false,
            },
        },
        SketchChange::SetPolygon { id: id(n), polygon },
    ]
}

/// Line 12 from (10, 0) to (10, 5) mirrored about the vertical line 11 as pattern 21, and
/// hexagon 31 around the copy of its lower end at (-10, 0).
fn hexagon_on_a_copy() -> Sketch {
    let drawn = Sketch {
        points: vec![
            point(1, 0.0, -10.0),
            point(2, 0.0, 30.0),
            point(3, 10.0, 0.0),
            point(4, 10.0, 5.0),
        ],
        entities: vec![line(11, 1, 2), line(12, 3, 4)],
        ..Sketch::default()
    };
    let mirrored = with(drawn, [mirror(21, vec![id(12)], 11)]);
    let center = copy_id(id(21), id(3), 1);
    let sketch = with(mirrored, hexagon(31, center, (-10.0, 0.0)));
    assert_eq!(sketch.entities.len(), 2 + 1 + 6 + 1);
    sketch
}

const DROP: SketchChange = SketchChange::DeletePattern {
    id: Uuid::from_u128(21),
};

#[test]
fn an_edit_dropping_the_copy_under_a_polygon_deletes_the_polygon_with_it() {
    let sketch = hexagon_on_a_copy();
    let changes = solve_edit(&sketch, None, vec![DROP], false).expect("nothing collapses");
    assert!(
        changes.contains(&SketchChange::DeletePolygon { id: id(31) }),
        "{changes:?}"
    );
    let after = with(sketch, changes);
    assert_eq!(after.polygons, []);
    let left: Vec<Uuid> = after.entities.iter().map(|(i, _)| *i).collect();
    assert_eq!(left, [id(11), id(12)]);
    assert_eq!(after.points.len(), 4);
}

#[test]
fn a_saved_edit_without_the_delete_replays_with_the_sides_until_the_next_change() {
    let replayed = with(hexagon_on_a_copy(), [DROP]);
    assert_eq!(replayed.polygons.len(), 1);
    assert_eq!(
        replayed.entities.len(),
        2 + 6,
        "the sides without the circle"
    );

    let marked = SketchChange::SetConstruction {
        id: id(12),
        construction: true,
    };
    let kept = with_lost_polygons(&replayed, vec![marked.clone()]);
    assert_eq!(
        kept,
        std::slice::from_ref(&marked),
        "an edit of today adds nothing"
    );
    let next = with(replayed, [marked]);
    assert_eq!(next.polygons, []);
    assert_eq!(next.entities.len(), 2);
}

#[test]
fn a_mirror_of_the_lost_polygon_and_a_polygon_on_its_copy_go_too() {
    let sketch = hexagon_on_a_copy();
    let sides = sketch.polygon_curves(id(31));
    let corner = polygon_part(id(31), PolygonPart::Corner(0));
    let with_axis = with(
        sketch,
        [
            SketchChange::AddPoint {
                id: id(5),
                point: point(5, -30.0, -20.0).1,
            },
            SketchChange::AddPoint {
                id: id(6),
                point: point(6, 10.0, -20.0).1,
            },
            SketchChange::AddEntity {
                id: id(13),
                entity: line(13, 5, 6).1,
            },
            mirror(22, sides, 13),
        ],
    );
    let on_corner = copy_id(id(22), corner, 1);
    let sketch = with(with_axis, hexagon(32, on_corner, (-7.0, -40.0)));
    assert_eq!((sketch.polygons.len(), sketch.patterns.len()), (2, 2));

    let after = with(
        sketch.clone(),
        solve_edit(&sketch, None, vec![DROP], false).expect("nothing collapses"),
    );
    assert_eq!(after.polygons, []);
    assert_eq!(after.patterns, []);
    let left: Vec<Uuid> = after.entities.iter().map(|(i, _)| *i).collect();
    assert_eq!(left, [id(11), id(12), id(13)]);
}

#[test]
fn an_edit_keeping_the_copy_adds_no_delete() {
    let sketch = hexagon_on_a_copy();
    let changes = vec![SketchChange::SetConstruction {
        id: id(12),
        construction: true,
    }];
    assert_eq!(with_lost_polygons(&sketch, changes.clone()), changes);
}
