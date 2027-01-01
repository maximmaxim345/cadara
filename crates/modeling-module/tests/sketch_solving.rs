// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{
    DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPlane, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_solve::{
    apply_solution, classify_addition, classify_typed, defining_driven, driving_changes,
    sketch_definition, solve_sketch, solve_typed, takes_freedom, Addition,
};
use modeling_module::operation::Operation;
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

/// Fully constrained unit square: fixed origin corner, horizontal and
/// vertical sides, both side lengths dimensioned.
fn constrained_square() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let points = corners
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            (
                Uuid::from_u128(1 + i as u128),
                SketchPoint {
                    pos: Point2D::new(*x, *y),
                    fixed: i == 0,
                },
            )
        })
        .collect();
    let entities = (0..4u128)
        .map(|i| {
            (
                Uuid::from_u128(11 + i),
                SketchEntity::Line {
                    start: Uuid::from_u128(1 + i),
                    end: Uuid::from_u128(1 + (i + 1) % 4),
                },
            )
        })
        .collect();
    let constraints = vec![
        (
            Uuid::from_u128(21),
            SketchConstraint::Horizontal {
                line: Uuid::from_u128(11),
            },
        ),
        (
            Uuid::from_u128(22),
            SketchConstraint::Horizontal {
                line: Uuid::from_u128(13),
            },
        ),
        (
            Uuid::from_u128(23),
            SketchConstraint::Vertical {
                line: Uuid::from_u128(12),
            },
        ),
        (
            Uuid::from_u128(24),
            SketchConstraint::Vertical {
                line: Uuid::from_u128(14),
            },
        ),
        (
            Uuid::from_u128(25),
            SketchConstraint::Distance {
                a: Uuid::from_u128(1),
                b: Uuid::from_u128(2),
                value: 1.0,
                axis: DistanceAxis::Aligned,
            },
        ),
        (
            Uuid::from_u128(26),
            SketchConstraint::Distance {
                a: Uuid::from_u128(1),
                b: Uuid::from_u128(4),
                value: 1.0,
                axis: DistanceAxis::Aligned,
            },
        ),
    ];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points,
        entities,
        constraints,
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

#[test]
fn solve_restores_perturbed_fully_constrained_square() {
    let mut sketch = constrained_square();
    sketch.apply_change(SketchChange::MovePoint {
        id: Uuid::from_u128(3),
        pos: Point2D::new(1.4, 0.7),
    });

    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    assert_eq!(solved.state, Some(ConstraintState::FullyConstrained));

    let expected = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for (i, (x, y)) in expected.iter().enumerate() {
        let id = Uuid::from_u128(1 + i as u128);
        let (_, pos) = solved
            .positions
            .iter()
            .find(|(pid, _)| *pid == id)
            .expect("solved position for every point");
        assert!(
            (pos.x - x).abs() < 1e-8 && (pos.y - y).abs() < 1e-8,
            "point {i} off after solve: ({}, {})",
            pos.x,
            pos.y
        );
    }
}

#[test]
fn equal_radius_copies_the_dimensioned_circle() {
    let point = |id, x| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, 0.0),
                fixed: true,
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
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![point(1, 0.0), point(2, 5.0)],
        entities: vec![circle(11, 1, 1.0), circle(12, 2, 2.0)],
        constraints: vec![
            (
                Uuid::from_u128(21),
                SketchConstraint::Radius {
                    entity: Uuid::from_u128(11),
                    value: 1.5,
                },
            ),
            (
                Uuid::from_u128(22),
                SketchConstraint::EqualRadius {
                    a: Uuid::from_u128(11),
                    b: Uuid::from_u128(12),
                },
            ),
        ],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    for (_, radius) in solved.radii {
        assert!((radius - 1.5).abs() < 1e-6, "radius {radius}");
    }
}

#[test]
fn coincident_with_the_origin_pins_a_point_to_zero() {
    let sketch = Sketch {
        points: vec![(
            Uuid::from_u128(1),
            SketchPoint {
                pos: Point2D::new(0.3, -0.2),
                fixed: false,
            },
        )],
        constraints: vec![(
            Uuid::from_u128(2),
            SketchConstraint::Coincident {
                a: Uuid::from_u128(1),
                b: ORIGIN,
            },
        )],
        ..Sketch::default()
    };
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.state, Some(ConstraintState::FullyConstrained));
    let (_, pos) = solved.positions[0];
    assert!(pos.x.abs() < 1e-9 && pos.y.abs() < 1e-9, "{pos:?}");
}

#[test]
fn only_curves_with_pinned_ends_are_defined() {
    let mut sketch = constrained_square();
    assert_eq!(sketch_definition(&sketch).defined.len(), 4);
    sketch.apply_change(SketchChange::DeleteConstraint {
        id: Uuid::from_u128(26),
    });
    assert_eq!(
        sketch_definition(&sketch).defined,
        [Uuid::from_u128(11)],
        "only the dimensioned bottom side keeps both ends in place"
    );
}

#[test]
fn contradicting_constraints_mark_their_curves() {
    let mut sketch = constrained_square();
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(27),
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(2),
            b: Uuid::from_u128(3),
            value: 2.0,
            axis: DistanceAxis::Aligned,
        },
    });
    let definition = sketch_definition(&sketch);
    assert!(definition.defined.is_empty());
    assert!(definition.conflicting.contains(&Uuid::from_u128(12)));
    // The right Vertical resolves it too by letting that side tilt, which the search tries only when no suspect resolves it.
    assert_eq!(definition.conflicts, [22, 26, 27].map(Uuid::from_u128));
}

#[test]
fn parallel_on_two_horizontal_sides_is_implied() {
    let sketch = constrained_square();
    let parallel = SketchChange::AddConstraint {
        id: Uuid::from_u128(30),
        constraint: SketchConstraint::Parallel {
            a: Uuid::from_u128(11),
            b: Uuid::from_u128(13),
        },
    };
    assert_eq!(classify_addition(&sketch, &[parallel]), Addition::Implied);
}

#[test]
fn a_contradicting_dimension_names_what_it_conflicts_with() {
    let sketch = constrained_square();
    let longer = SketchChange::AddConstraint {
        id: Uuid::from_u128(30),
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(2),
            value: 3.0,
            axis: DistanceAxis::Aligned,
        },
    };
    let Addition::Conflicts(conflicts) = classify_addition(&sketch, &[longer]) else {
        panic!("a second length for the bottom side contradicts the first");
    };
    assert!(conflicts.contains(&Uuid::from_u128(25)), "{conflicts:?}");
}

#[test]
fn a_refused_constraint_names_no_repeat_of_unrelated_geometry() {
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
    let (dx, dy) = (
        20.0 * 10_f64.to_radians().cos(),
        20.0 * 10_f64.to_radians().sin(),
    );
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![
            point(1, 10.0, 20.0),
            point(2, 10.0 + dx, 20.0 + dy),
            point(3, -10.0, -20.0),
            point(4, 10.0, -20.0),
        ],
        entities: vec![line(11, 1, 2), line(12, 3, 4)],
        constraints: vec![
            (
                Uuid::from_u128(21),
                SketchConstraint::Angle {
                    a: Uuid::from_u128(11),
                    b: Y_AXIS,
                    radians: 80_f64.to_radians(),
                    reversed: false,
                },
            ),
            // Symmetric about the Y axis already holds the other line horizontal.
            (
                Uuid::from_u128(22),
                SketchConstraint::Horizontal {
                    line: Uuid::from_u128(12),
                },
            ),
            (
                Uuid::from_u128(23),
                SketchConstraint::Symmetric {
                    a: Uuid::from_u128(3),
                    b: Uuid::from_u128(4),
                    axis: Y_AXIS,
                },
            ),
        ],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let vertical = SketchChange::AddConstraint {
        id: Uuid::from_u128(30),
        constraint: SketchConstraint::Vertical {
            line: Uuid::from_u128(11),
        },
    };
    assert_eq!(
        classify_addition(&sketch, &[vertical]),
        Addition::Conflicts(vec![Uuid::from_u128(21)])
    );
}

#[test]
fn a_dimension_on_a_free_side_constrains() {
    let mut sketch = constrained_square();
    sketch.apply_change(SketchChange::DeleteConstraint {
        id: Uuid::from_u128(26),
    });
    let height = SketchChange::AddConstraint {
        id: Uuid::from_u128(30),
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(4),
            value: 2.0,
            axis: DistanceAxis::Aligned,
        },
    };
    assert_eq!(classify_addition(&sketch, &[height]), Addition::Constrains);
}

#[test]
fn a_rectangle_dimensioned_from_the_origin_is_fully_defined() {
    let mut sketch = constrained_square();
    sketch.points[0].1.fixed = false;
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(30),
        constraint: SketchConstraint::Coincident {
            a: Uuid::from_u128(1),
            b: ORIGIN,
        },
    });
    let definition = sketch_definition(&sketch);
    assert_eq!(definition.defined.len(), 4);
    assert!(definition.conflicting.is_empty());
}

#[test]
fn a_point_on_the_line_moves_off_it_to_the_dimensioned_distance() {
    let point = |id, x, y, fixed| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed,
            },
        )
    };
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, true),
            point(2, 4.0, 0.0, true),
            point(3, 1.0, 0.0, false),
        ],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        constraints: vec![(
            Uuid::from_u128(21),
            SketchConstraint::PointLineDistance {
                point: Uuid::from_u128(3),
                line: Uuid::from_u128(11),
                value: 2.0,
            },
        )],
        ..Sketch::default()
    };
    let solved = solve_sketch(&sketch, None);
    let (_, p) = solved
        .positions
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(3))
        .unwrap();
    assert!((p.y.abs() - 2.0).abs() < 1e-6, "{p:?}");
}

#[test]
fn a_point_dimensioned_to_the_y_axis_moves_to_that_distance() {
    use modeling_module::operation::sketch::Y_AXIS;
    let point = Uuid::from_u128(1);
    let sketch = Sketch {
        points: vec![(
            point,
            SketchPoint {
                pos: Point2D::new(3.0, 2.0),
                fixed: false,
            },
        )],
        constraints: vec![(
            Uuid::from_u128(2),
            SketchConstraint::PointLineDistance {
                point,
                line: Y_AXIS,
                value: 7.0,
            },
        )],
        ..Sketch::default()
    };
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    let (_, pos) = solved
        .positions
        .iter()
        .find(|(id, _)| *id == point)
        .unwrap();
    assert!((pos.x - 7.0).abs() < 1e-9, "{pos:?}");
    assert!((pos.y - 2.0).abs() < 1e-6, "{pos:?}");
}

/// The square with a driven diagonal from the fixed corner, stored at `value`.
fn with_driven_diagonal(mut sketch: Sketch, value: f64) -> Sketch {
    let id = Uuid::from_u128(30);
    sketch.apply_change(SketchChange::AddConstraint {
        id,
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(3),
            value,
            axis: DistanceAxis::Aligned,
        },
    });
    sketch.apply_change(SketchChange::SetDriven { id, driven: true });
    sketch
}

fn diagonal(sketch: &Sketch) -> f64 {
    let (_, constraint) = sketch
        .constraints
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(30))
        .expect("the diagonal is stored");
    match constraint.measured(sketch) {
        Some(SketchConstraint::Distance { value, .. }) => value,
        other => panic!("a distance measures a distance, got {other:?}"),
    }
}

#[test]
fn a_driven_dimension_takes_no_freedom() {
    let mut sketch = constrained_square();
    sketch.apply_change(SketchChange::DeleteConstraint {
        id: Uuid::from_u128(26),
    });
    let free = solve_sketch(&sketch, None).state;
    assert_eq!(free, Some(ConstraintState::UnderConstrained { dof: 1 }));
    let sketch = with_driven_diagonal(sketch, 2f64.sqrt());
    assert_eq!(solve_sketch(&sketch, None).state, free);
}

#[test]
fn a_driven_dimension_follows_the_geometry() {
    let mut sketch = with_driven_diagonal(constrained_square(), 2f64.sqrt());
    sketch.apply_change(SketchChange::SetConstraintValue {
        id: Uuid::from_u128(25),
        value: 2.0,
    });
    let solved = solve_sketch(&sketch, None);
    apply_solution(&mut sketch, &solved);
    assert!((diagonal(&sketch) - 5f64.sqrt()).abs() < 1e-8);
}

#[test]
fn a_driven_dimension_drives_again_once_it_takes_freedom() {
    let sketch = with_driven_diagonal(constrained_square(), 2f64.sqrt());
    let id = Uuid::from_u128(30);
    assert_eq!(
        driving_changes(&sketch, id, 1.6),
        None,
        "both sides define it"
    );

    let mut sketch = sketch;
    sketch.apply_change(SketchChange::DeleteConstraint {
        id: Uuid::from_u128(26),
    });
    assert_eq!(
        driving_changes(&sketch, id, 0.5),
        None,
        "shorter than a side"
    );
    for change in driving_changes(&sketch, id, 1.6).expect("the height is free") {
        sketch.apply_change(change);
    }
    assert!(!sketch.is_driven(id));
    let solved = solve_sketch(&sketch, None);
    apply_solution(&mut sketch, &solved);
    assert!((diagonal(&sketch) - 1.6).abs() < 1e-8);
}

#[test]
fn deleting_what_defines_a_driven_dimension_lets_it_drive() {
    let mut sketch = with_driven_diagonal(constrained_square(), 2f64.sqrt());
    let id = Uuid::from_u128(30);
    let defining = defining_driven(&sketch, id, 1.6);
    assert!(!defining.is_empty() && !defining.contains(&id));
    for constraint in defining {
        sketch.apply_change(SketchChange::DeleteConstraint { id: constraint });
    }
    assert!(driving_changes(&sketch, id, 1.6).is_some());
}

fn at(id: u128, x: f64, y: f64, fixed: bool) -> (Uuid, SketchPoint) {
    (
        Uuid::from_u128(id),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed,
        },
    )
}

fn arc(id: u128, center: u128, start: u128, end: u128) -> (Uuid, SketchEntity) {
    (
        Uuid::from_u128(id),
        SketchEntity::Arc {
            center: Uuid::from_u128(center),
            start: Uuid::from_u128(start),
            end: Uuid::from_u128(end),
        },
    )
}

fn tangent(a: u128, b: u128) -> SketchConstraint {
    SketchConstraint::Tangent {
        a: Uuid::from_u128(a),
        b: Uuid::from_u128(b),
        internal: false,
    }
}

fn radius(entity: u128, value: f64) -> SketchConstraint {
    SketchConstraint::Radius {
        entity: Uuid::from_u128(entity),
        value,
    }
}

#[test]
fn an_arc_ending_exactly_tangent_on_a_line_reads_fully_defined() {
    let sketch = Sketch {
        points: vec![
            at(1, 0.0, 0.0, true),
            at(2, 50.0, 0.0, true),
            at(3, 10.0, 10.0, true),
            at(4, 20.0, 0.0, false),
            at(5, 20.0, 10.0, false),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            arc(12, 5, 3, 4),
        ],
        constraints: vec![
            (
                Uuid::from_u128(21),
                SketchConstraint::PointOnEntity {
                    point: Uuid::from_u128(4),
                    entity: Uuid::from_u128(11),
                },
            ),
            (Uuid::from_u128(22), tangent(12, 11)),
            (Uuid::from_u128(23), radius(12, 10.0)),
        ],
        ..Sketch::default()
    };
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::FullyConstrained)
    );
}

#[test]
fn a_coincident_a_tangent_touches_through_is_named_only_when_removing_it_resolves() {
    let line = |id: u128, start: u128, end: u128| {
        (
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        )
    };
    let sketch = Sketch {
        points: vec![
            at(1, 0.0, 0.0, true),
            at(2, 5.0, 0.0, false),
            at(3, 0.0, 5.0, false),
            at(4, 0.0, 5.0, false),
            at(5, 4.0, 5.0, false),
        ],
        entities: vec![arc(11, 1, 2, 3), line(12, 4, 5)],
        constraints: vec![
            (
                Uuid::from_u128(21),
                SketchConstraint::Coincident {
                    a: Uuid::from_u128(3),
                    b: Uuid::from_u128(4),
                },
            ),
            (Uuid::from_u128(22), tangent(12, 11)),
            (Uuid::from_u128(23), radius(11, 5.0)),
            (
                Uuid::from_u128(24),
                SketchConstraint::Distance {
                    a: Uuid::from_u128(1),
                    b: Uuid::from_u128(5),
                    value: 3.0,
                    axis: DistanceAxis::Aligned,
                },
            ),
        ],
        automatic: vec![
            (Uuid::from_u128(21), Uuid::from_u128(3)),
            (Uuid::from_u128(22), Uuid::from_u128(11)),
        ],
        ..Sketch::default()
    };
    // Without the Coincident the line still touches the circle, so its far end stays 5 from the center.
    assert_eq!(
        sketch_definition(&sketch).conflicts,
        [22, 23, 24].map(Uuid::from_u128)
    );
}

#[test]
fn two_arcs_joined_exactly_tangent_read_fully_defined() {
    let sketch = Sketch {
        points: vec![
            at(1, 0.0, 0.0, true),
            at(2, -10.0, 0.0, true),
            at(3, 10.0, 0.0, false),
            at(4, 15.0, 0.0, false),
            at(5, 15.0, 5.0, true),
        ],
        entities: vec![arc(11, 1, 2, 3), arc(12, 4, 3, 5)],
        constraints: vec![
            (Uuid::from_u128(21), tangent(11, 12)),
            (Uuid::from_u128(22), radius(12, 5.0)),
        ],
        ..Sketch::default()
    };
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::FullyConstrained)
    );
}

#[test]
fn an_internally_tangent_circle_solves_inside() {
    let circle = |id, center| {
        (
            Uuid::from_u128(id),
            SketchEntity::Circle {
                center: Uuid::from_u128(center),
                radius: 1.0,
            },
        )
    };
    let sketch = Sketch {
        points: vec![at(1, 0.0, 0.0, true), at(2, 3.0, 0.0, false)],
        entities: vec![circle(11, 1), circle(12, 2)],
        constraints: vec![
            (Uuid::from_u128(21), radius(11, 10.0)),
            (Uuid::from_u128(22), radius(12, 4.0)),
            (
                Uuid::from_u128(23),
                SketchConstraint::Tangent {
                    a: Uuid::from_u128(11),
                    b: Uuid::from_u128(12),
                    internal: true,
                },
            ),
        ],
        ..Sketch::default()
    };
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    let (_, center) = solved.positions[1];
    assert!((center.x.hypot(center.y) - 6.0).abs() < 1e-8, "{center:?}");
}

#[test]
fn equal_circles_tangent_at_a_shared_point_stay_outside_each_other() {
    use modeling_module::operation::sketch_commit::{add_constraints, solve_edit, Adding};
    use modeling_module::operation::sketch_solve::touches_inside;
    use modeling_module::session_data::ConstraintKind;

    let id = Uuid::from_u128;
    let circle = |center| SketchEntity::Circle {
        center: id(center),
        radius: 5.0,
    };
    let through_origin = |entity| SketchConstraint::PointOnEntity {
        point: ORIGIN,
        entity: id(entity),
    };
    let mut sketch = Sketch {
        points: vec![at(1, -3.0, -4.0, false), at(2, 3.0, -4.0, false)],
        entities: vec![(id(11), circle(1)), (id(12), circle(2))],
        constraints: vec![
            (id(21), radius(11, 5.0)),
            (id(22), radius(12, 5.0)),
            (id(23), through_origin(11)),
            (id(24), through_origin(12)),
        ],
        ..Sketch::default()
    };
    assert!(!touches_inside(&sketch, id(11), id(12)));
    // A rebuild of an older sketch still uses the side its positions chose.
    let mut stored = sketch.clone();
    stored.constraints.push((id(25), tangent(11, 12)));
    let old = solve_sketch(&stored, None);
    assert_eq!(old.status, SolveStatus::Converged);
    assert!(old.positions[0].1.distance(old.positions[1].1) < 1e-7);

    let added = add_constraints(
        &sketch,
        ConstraintKind::Tangent,
        vec![tangent(11, 12)],
        None,
        false,
    );
    let Ok(Adding::Constrains { changes, .. }) = added else {
        panic!("the circles take Tangent, got {added:?}");
    };
    for changes in [changes, vec![SketchChange::DeleteConstraint { id: id(24) }]] {
        for change in solve_edit(&sketch, None, changes, true).unwrap() {
            sketch.apply_change(change);
        }
        let a = sketch.point_position(id(1)).unwrap();
        let b = sketch.point_position(id(2)).unwrap();
        assert!((a.distance(b) - 10.0).abs() < 1e-7, "{a:?} {b:?}");
    }
}

#[test]
fn a_new_tangent_lets_equal_arcs_run_on_around_one_center() {
    use modeling_module::operation::sketch_commit::{add_constraints, solve_edit, Adding};
    use modeling_module::operation::sketch_solve::touches_inside;
    use modeling_module::session_data::ConstraintKind;

    let id = Uuid::from_u128;
    // The second arc starts where the first ends, its center a little off the first one's.
    let mut sketch = Sketch {
        points: vec![
            at(1, 0.0, 0.0, false),
            at(2, 5.0, 0.0, false),
            at(3, 3.0, 4.0, false),
            at(4, 0.7, -0.4, false),
            at(5, -3.0, 3.0, false),
        ],
        entities: vec![arc(11, 1, 2, 3), arc(12, 4, 3, 5)],
        constraints: vec![(id(21), radius(11, 5.0)), (id(22), radius(12, 5.0))],
        ..Sketch::default()
    };
    for change in solve_edit(&sketch, None, vec![], true).unwrap() {
        sketch.apply_change(change);
    }
    let internal = touches_inside(&sketch, id(11), id(12));
    let added = add_constraints(
        &sketch,
        ConstraintKind::Tangent,
        vec![SketchConstraint::Tangent {
            a: id(11),
            b: id(12),
            internal,
        }],
        None,
        false,
    );
    let Ok(Adding::Constrains { changes, .. }) = added else {
        panic!("the arcs take Tangent, got {added:?}");
    };
    for change in solve_edit(&sketch, None, changes, true).unwrap() {
        sketch.apply_change(change);
    }
    let a = sketch.point_position(id(1)).unwrap();
    let b = sketch.point_position(id(4)).unwrap();
    assert!(a.distance(b) < 1e-7, "{a:?} {b:?}");
}

#[test]
fn concentric_circles_share_a_center_and_take_two_freedoms() {
    let circle = |id, center| {
        (
            Uuid::from_u128(id),
            SketchEntity::Circle {
                center: Uuid::from_u128(center),
                radius: 1.0,
            },
        )
    };
    let mut sketch = Sketch {
        points: vec![at(1, 0.0, 0.0, false), at(2, 3.0, 1.0, false)],
        entities: vec![circle(11, 1), circle(12, 2)],
        ..Sketch::default()
    };
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: SketchConstraint::Concentric {
            a: Uuid::from_u128(11),
            b: Uuid::from_u128(12),
        },
    });
    let solved = solve_sketch(&sketch, None);
    assert_eq!(
        solved.state,
        Some(ConstraintState::UnderConstrained { dof: 4 })
    );
    let (a, b) = (solved.positions[0].1, solved.positions[1].1);
    assert!(a.distance(b) < 1e-8, "{a:?} {b:?}");
}

#[test]
fn a_contradiction_elsewhere_does_not_stop_judging_an_addition() {
    let mut sketch = constrained_square();
    let free = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    sketch.points.push((Uuid::from_u128(31), free(5.0, 0.0)));
    sketch.points.push((Uuid::from_u128(32), free(6.0, 0.0)));
    for (id, value) in [(41, 1.0), (42, 2.0)] {
        sketch.constraints.push((
            Uuid::from_u128(id),
            SketchConstraint::Distance {
                a: Uuid::from_u128(31),
                b: Uuid::from_u128(32),
                value,
                axis: DistanceAxis::Aligned,
            },
        ));
    }
    let longer = SketchChange::AddConstraint {
        id: Uuid::from_u128(50),
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(2),
            value: 2.0,
            axis: DistanceAxis::Aligned,
        },
    };
    assert_eq!(takes_freedom(&sketch, &longer), Some(false));
}

#[test]
fn a_horizontal_distance_holds_only_the_x_gap() {
    let point = |id, x, y, fixed| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed,
            },
        )
    };
    for (start, solved_x) in [(4.0, 6.0), (-4.0, -6.0)] {
        let sketch = Sketch {
            points: vec![point(1, 0.0, 0.0, true), point(2, start, 3.0, false)],
            constraints: vec![(
                Uuid::from_u128(20),
                SketchConstraint::Distance {
                    a: Uuid::from_u128(1),
                    b: Uuid::from_u128(2),
                    value: 6.0,
                    axis: DistanceAxis::Horizontal,
                },
            )],
            ..Sketch::default()
        };
        let solved = solve_sketch(&sketch, None);
        assert_eq!(solved.status, SolveStatus::Converged);
        let (_, pos) = solved.positions[1];
        assert!(
            (pos.x - solved_x).abs() < 1e-8 && (pos.y - 3.0).abs() < 1e-8,
            "starting at x {start}, solved to {pos:?}"
        );
    }
}

#[test]
fn two_points_line_up_horizontally_and_vertically_with_the_origin() {
    let (level, above) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let point = |id, x, y| {
        (
            id,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let sketch = Sketch {
        points: vec![point(level, 3.0, 2.0), point(above, 1.5, 4.0)],
        constraints: vec![
            (
                Uuid::from_u128(3),
                SketchConstraint::HorizontalPoints {
                    a: level,
                    b: ORIGIN,
                },
            ),
            (
                Uuid::from_u128(4),
                SketchConstraint::VerticalPoints {
                    a: above,
                    b: ORIGIN,
                },
            ),
        ],
        ..Sketch::default()
    };
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    let at = |id| solved.positions.iter().find(|(i, _)| *i == id).unwrap().1;
    assert!(at(level).y.abs() < 1e-9, "{:?}", at(level));
    assert!(at(above).x.abs() < 1e-9, "{:?}", at(above));
}

/// A line on the X axis, a tangent arc of radius `start` turning `sweep` left and a tangent line, the radius set to `typed`.
fn tangent_chain(first: f64, start: f64, sweep: f64, second: f64, typed: f64) -> Sketch {
    let line = |id, start, end| {
        (
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        )
    };
    let (sin, cos) = sweep.sin_cos();
    let end = (start.mul_add(sin, first), start.mul_add(-cos, start));
    Sketch {
        points: vec![
            at(1, 0.0, 0.0, false),
            at(2, first, 0.0, false),
            at(3, first, start, false),
            at(4, end.0, end.1, false),
            at(
                5,
                second.mul_add(cos, end.0),
                second.mul_add(sin, end.1),
                false,
            ),
        ],
        entities: vec![line(11, 1, 2), arc(12, 3, 2, 4), line(13, 4, 5)],
        constraints: vec![
            (
                Uuid::from_u128(21),
                SketchConstraint::Coincident {
                    a: Uuid::from_u128(1),
                    b: ORIGIN,
                },
            ),
            (
                Uuid::from_u128(22),
                SketchConstraint::PointOnEntity {
                    point: Uuid::from_u128(2),
                    entity: X_AXIS,
                },
            ),
            (Uuid::from_u128(23), tangent(11, 12)),
            (Uuid::from_u128(24), tangent(13, 12)),
            (Uuid::from_u128(25), radius(12, typed)),
        ],
        ..Sketch::default()
    }
}

#[test]
fn a_tangent_chain_stays_smooth_when_its_arc_grows() {
    let sketch = tangent_chain(6.0, 7.0, std::f64::consts::FRAC_PI_2, 7.0, 20.0);
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    let at = |id| {
        let id = Uuid::from_u128(id);
        solved.positions.iter().find(|(i, _)| *i == id).unwrap().1
    };
    let (start, joint, center, end, far) = (at(1), at(2), at(3), at(4), at(5));
    assert!(joint.x > start.x, "the first line turned back: {joint:?}");
    // The arc runs counterclockwise, so the line leaving its end turns the radius a quarter left.
    let (rx, ry) = (end.x - center.x, end.y - center.y);
    let (dx, dy) = (far.x - end.x, far.y - end.y);
    assert!(
        (-ry).mul_add(dx, rx * dy) > 0.0,
        "the last line folds back over the arc: {end:?} to {far:?}"
    );
}

#[test]
fn a_typed_radius_resizes_a_tangent_chain_and_its_lines_follow() {
    for first in [2.0, 6.0, 15.0] {
        for start in [4.0, 7.0, 20.0] {
            for sweep in [0.5, 1.5, 2.5] {
                for second in [3.0, 10.0] {
                    for typed in [1.0, 4.0, 10.0, 20.0, 40.0] {
                        let sketch = tangent_chain(first, start, sweep, second, typed);
                        let solved = solve_typed(&sketch);
                        let case = (first, start, sweep, second, typed);
                        assert_eq!(solved.status, SolveStatus::Converged, "{case:?}");
                        let mut undimensioned = sketch.clone();
                        let (id, constraint) = undimensioned.constraints.pop().unwrap();
                        let add = SketchChange::AddConstraint { id, constraint };
                        assert_eq!(
                            classify_typed(&undimensioned, &[add]),
                            Addition::Constrains,
                            "{case:?}: the new dimension was refused"
                        );
                        let at = |id| {
                            let id = Uuid::from_u128(id);
                            let before = sketch.points.iter().find(|(i, _)| *i == id).unwrap();
                            let after = solved.positions.iter().find(|(i, _)| *i == id).unwrap();
                            (before.1.pos, after.1)
                        };
                        for (a, b) in [(1, 2), (4, 5)] {
                            let ((a0, a1), (b0, b1)) = (at(a), at(b));
                            let (before, after) =
                                ((b0.x - a0.x, b0.y - a0.y), (b1.x - a1.x, b1.y - a1.y));
                            let turn = (before.0.mul_add(after.1, -before.1 * after.0))
                                .atan2(before.0.mul_add(after.0, before.1 * after.1));
                            assert!(
                                turn.abs() < std::f64::consts::FRAC_PI_4,
                                "{case:?}: the line from {a} to {b} turned {turn}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_typed_radius_that_resizes_a_chain_leaves_free_geometry_in_place() {
    let mut sketch = tangent_chain(6.0, 7.0, 2.5, 3.0, 40.0);
    let corners = [(31, 30.0, -20.0), (32, 40.0, -20.0), (33, 35.0, -12.0)];
    for (id, x, y) in corners {
        sketch.points.push(at(id, x, y, false));
    }
    for (id, start, end) in [(41, 31, 32), (42, 32, 33), (43, 33, 31)] {
        sketch.entities.push((
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        ));
    }
    let solved = solve_typed(&sketch);
    assert_eq!(solved.status, SolveStatus::Converged);
    for (id, x, y) in corners {
        let id = Uuid::from_u128(id);
        let p = solved.positions.iter().find(|(i, _)| *i == id).unwrap().1;
        assert!(p.distance(Point2D::new(x, y)) < 1e-9, "{id} moved to {p:?}");
    }
}

/// The tangent chain's arc, its center held, and a tangent arc of radius `other` turning `turn` right after it.
fn arc_chain(start: f64, sweep: f64, other: f64, turn: f64, typed: f64) -> Sketch {
    let mut sketch = tangent_chain(6.0, start, sweep, 0.0, typed);
    let (sin, cos) = sweep.sin_cos();
    let (end, out) = (sketch.points[3].1.pos, (sin, -cos));
    let center = (other.mul_add(out.0, end.x), other.mul_add(out.1, end.y));
    let (sin, cos) = turn.sin_cos();
    let back = (-other * out.0, -other * out.1);
    sketch.points[4] = at(5, center.0, center.1, false);
    sketch.points.push(at(
        6,
        back.0.mul_add(cos, back.1 * sin) + center.0,
        back.1.mul_add(cos, -back.0 * sin) + center.1,
        false,
    ));
    sketch.entities[2] = arc(13, 5, 6, 4);
    sketch.constraints[3] = (Uuid::from_u128(24), tangent(12, 13));
    sketch.points[2].1.fixed = true;
    sketch.entities.remove(0);
    sketch.constraints.drain(0..3);
    sketch
}

#[test]
fn two_arcs_tangent_at_their_shared_end_keep_their_sides_at_any_radius() {
    for start in [4.0, 7.0, 20.0] {
        for sweep in [1.5, 2.5] {
            for (other, turn) in [(3.0, 1.0), (10.0, 2.0)] {
                for typed in [1.0, 10.0, 20.0, 40.0] {
                    let sketch = arc_chain(start, sweep, other, turn, typed);
                    let solved = solve_sketch(&sketch, None);
                    let case = (start, sweep, other, turn, typed);
                    assert_eq!(solved.status, SolveStatus::Converged, "{case:?}");
                    let at = |id| {
                        let id = Uuid::from_u128(id);
                        solved.positions.iter().find(|(i, _)| *i == id).unwrap().1
                    };
                    let (center, end, beyond) = (at(3), at(4), at(5));
                    let (out, on) = (
                        (end.x - center.x, end.y - center.y),
                        (beyond.x - end.x, beyond.y - end.y),
                    );
                    assert!(
                        out.0.mul_add(on.0, out.1 * on.1) > 0.0,
                        "{case:?}: the second arc turned to the inside of the first"
                    );
                }
            }
        }
    }
}

#[test]
fn a_point_between_two_points_holds_their_middle() {
    let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let point = |id, x, y| {
        (
            id,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    let sketch = Sketch {
        points: vec![point(a, 1.0, 1.0), point(b, 5.0, 3.0)],
        constraints: vec![(
            Uuid::from_u128(3),
            SketchConstraint::MidpointBetween {
                point: ORIGIN,
                a,
                b,
            },
        )],
        ..Sketch::default()
    };
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    let at = |id| solved.positions.iter().find(|(i, _)| *i == id).unwrap().1;
    let (a, b) = (at(a), at(b));
    assert!(
        (a.x + b.x).abs() < 1e-9 && (a.y + b.y).abs() < 1e-9,
        "{a:?} {b:?}"
    );
}

/// Another device may name two lines, or a curve that is gone.
#[test]
fn a_tangent_no_curve_can_keep_solves_as_if_it_were_not_there() {
    let square = constrained_square();
    let solved = solve_sketch(&square, None);
    for b in [Uuid::from_u128(12), Uuid::from_u128(99)] {
        let mut sketch = square.clone();
        let tangent = SketchConstraint::Tangent {
            a: Uuid::from_u128(11),
            b,
            internal: false,
        };
        sketch.constraints.push((Uuid::from_u128(98), tangent));
        assert_eq!(solve_sketch(&sketch, None).status, solved.status);
    }
}
