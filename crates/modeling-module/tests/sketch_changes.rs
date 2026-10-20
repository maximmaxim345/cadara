use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::Operation;
use uuid::Uuid;

fn point(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// Square with points 1-4, lines 11-14, and a distance constraint 21 on the
/// bottom line's endpoints.
fn square() -> Sketch {
    let mut s = Sketch::default();
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for (i, (x, y)) in corners.iter().enumerate() {
        s.apply_change(SketchChange::AddPoint {
            id: Uuid::from_u128(1 + i as u128),
            point: point(*x, *y),
        });
    }
    for i in 0..4u128 {
        s.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(11 + i),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(1 + i),
                end: Uuid::from_u128(1 + (i + 1) % 4),
            },
        });
    }
    s.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(2),
            value: 1.0,
            axis: DistanceAxis::Aligned,
        },
    });
    s
}

#[test]
fn set_plane_updates_plane() {
    let mut s = Sketch::default();
    assert_eq!(s.plane, SketchPlane::World(Plane::XY));
    s.apply_change(SketchChange::SetPlane(SketchPlane::World(Plane::YZ)));
    assert_eq!(s.plane, SketchPlane::World(Plane::YZ));
}

#[test]
fn move_point_updates_position() {
    let mut s = square();
    s.apply_change(SketchChange::MovePoint {
        id: Uuid::from_u128(2),
        pos: Point2D::new(2.0, 0.5),
    });
    let p = s
        .points
        .iter()
        .find(|(i, _)| *i == Uuid::from_u128(2))
        .unwrap();
    assert_eq!(p.1.pos, Point2D::new(2.0, 0.5));
}

#[test]
fn duplicate_adds_are_ignored() {
    let mut s = square();
    s.apply_change(SketchChange::AddPoint {
        id: Uuid::from_u128(1),
        point: point(9.0, 9.0),
    });
    s.apply_change(SketchChange::AddEntity {
        id: Uuid::from_u128(11),
        entity: SketchEntity::Circle {
            center: Uuid::from_u128(1),
            radius: 5.0,
        },
    });
    s.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        },
    });
    let reference = square();
    assert_eq!(s, reference);
}

#[test]
fn delete_point_cascades_to_entities_and_constraints() {
    let mut s = square();
    // Corner 2 belongs to lines 11 and 12; constraint 21 references point 2.
    s.apply_change(SketchChange::DeletePoint {
        id: Uuid::from_u128(2),
    });
    assert_eq!(s.points.len(), 3);
    assert_eq!(
        s.entities.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        vec![Uuid::from_u128(13), Uuid::from_u128(14)]
    );
    assert!(s.constraints.is_empty());
}

#[test]
fn delete_entity_cascades_to_constraints() {
    let mut s = square();
    s.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(22),
        constraint: SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        },
    });
    s.apply_change(SketchChange::DeleteEntity {
        id: Uuid::from_u128(11),
    });
    assert_eq!(s.entities.len(), 3);
    // The distance constraint references points only and survives.
    assert_eq!(
        s.constraints.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        vec![Uuid::from_u128(21)]
    );
}

#[test]
fn set_constraint_value_updates_distance() {
    let mut s = square();
    s.apply_change(SketchChange::SetConstraintValue {
        id: Uuid::from_u128(21),
        value: 2.5,
    });
    let (_, SketchConstraint::Distance { value, .. }) = &s.constraints[0] else {
        panic!("expected the distance constraint");
    };
    assert!((value - 2.5).abs() < 1e-12);
}

#[test]
fn set_constraint_value_on_non_dimension_is_noop() {
    let mut s = square();
    s.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(22),
        constraint: SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        },
    });
    let before = s.clone();
    s.apply_change(SketchChange::SetConstraintValue {
        id: Uuid::from_u128(22),
        value: 9.0,
    });
    assert_eq!(s, before);
}

#[test]
fn set_circle_radius_updates_circle() {
    let mut s = square();
    s.apply_change(SketchChange::AddEntity {
        id: Uuid::from_u128(15),
        entity: SketchEntity::Circle {
            center: Uuid::from_u128(1),
            radius: 1.0,
        },
    });
    s.apply_change(SketchChange::SetCircleRadius {
        id: Uuid::from_u128(15),
        radius: 3.0,
    });
    let (_, SketchEntity::Circle { radius, .. }) = s
        .entities
        .iter()
        .find(|(i, _)| *i == Uuid::from_u128(15))
        .unwrap()
    else {
        panic!("expected a circle");
    };
    assert!((radius - 3.0).abs() < 1e-12);
}

#[test]
fn a_dimension_label_goes_with_its_dimension() {
    let mut s = square();
    let at = DimensionPlacement {
        along: Some(0.5),
        across: -0.3,
    };
    s.apply_change(SketchChange::PlaceDimension {
        id: Uuid::from_u128(21),
        at,
    });
    assert_eq!(s.dimension_labels, [(Uuid::from_u128(21), at)]);
    s.apply_change(SketchChange::DeletePoint {
        id: Uuid::from_u128(1),
    });
    assert!(
        s.dimension_labels.is_empty(),
        "deleting the dimensioned point drops the label"
    );
}

#[test]
fn an_automatic_flag_goes_with_its_constraint() {
    let mut s = square();
    s.apply_change(SketchChange::SetAutomatic {
        id: Uuid::from_u128(21),
        snapped: Some(Uuid::from_u128(1)),
    });
    assert!(s.is_automatic(Uuid::from_u128(21)));
    s.apply_change(SketchChange::DeletePoint {
        id: Uuid::from_u128(1),
    });
    assert!(
        s.automatic.is_empty(),
        "deleting the constrained point drops the flag"
    );
}
