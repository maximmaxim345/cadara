// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use modeling_module::operation::sketch::{
    DistanceAxis, OwnedShape, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPoint, ORIGIN, X_AXIS,
};
use modeling_module::operation::sketch_fillet::{
    fillet_changes, CornerError, CornerSize, FilletError,
};
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{apply_solution, solve_sketch};
use modeling_module::operation::Operation;
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

const FILLET: Uuid = Uuid::from_u128(0xf111e7);

/// A fully defined 40 x 20 rectangle with its first corner fixed, points 1 to 4 and lines 11 to 14.
fn rectangle() -> Sketch {
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)];
    let mut sketch = Sketch::default();
    for (i, (x, y)) in (1u128..).zip(corners) {
        sketch.apply_change(SketchChange::AddPoint {
            id: Uuid::from_u128(i),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: i == 1,
            },
        });
    }
    for i in 0..4u128 {
        sketch.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(11 + i),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(1 + i),
                end: Uuid::from_u128(1 + (i + 1) % 4),
            },
        });
    }
    let constraints = [
        SketchConstraint::Horizontal {
            line: Uuid::from_u128(11),
        },
        SketchConstraint::Horizontal {
            line: Uuid::from_u128(13),
        },
        SketchConstraint::Vertical {
            line: Uuid::from_u128(12),
        },
        SketchConstraint::Vertical {
            line: Uuid::from_u128(14),
        },
        SketchConstraint::Distance {
            a: Uuid::from_u128(1),
            b: Uuid::from_u128(2),
            value: 40.0,
            axis: DistanceAxis::Aligned,
        },
        SketchConstraint::Distance {
            a: Uuid::from_u128(2),
            b: Uuid::from_u128(3),
            value: 20.0,
            axis: DistanceAxis::Aligned,
        },
    ];
    for (i, constraint) in (21u128..).zip(constraints) {
        sketch.apply_change(SketchChange::AddConstraint {
            id: Uuid::from_u128(i),
            constraint,
        });
    }
    sketch
}

fn corners(
    sketch: &Sketch,
    points: &[u128],
) -> Vec<modeling_module::operation::sketch_fillet::Corner> {
    points
        .iter()
        .map(|p| {
            sketch
                .corner_at(Uuid::from_u128(*p))
                .expect("a rectangle corner joins two lines")
        })
        .collect()
}

fn apply(sketch: &mut Sketch, changes: Vec<SketchChange>) {
    for change in changes {
        sketch.apply_change(change);
    }
    let solved = solve_sketch(sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    apply_solution(sketch, &solved);
}

fn filleted(size: CornerSize, points: &[u128]) -> Sketch {
    let mut sketch = rectangle();
    let changes = fillet_changes(&sketch, FILLET, &corners(&sketch, points), size)
        .expect("the size fits the rectangle");
    apply(&mut sketch, changes);
    sketch
}

fn constraint(sketch: &Sketch, id: Uuid) -> Option<&SketchConstraint> {
    sketch
        .constraints
        .iter()
        .find_map(|(cid, c)| (*cid == id).then_some(c))
}

fn pos(sketch: &Sketch, id: Uuid) -> Point2D {
    sketch.point_position(id).expect("the point is stored")
}

#[test]
fn filleting_every_corner_keeps_the_rectangle_fully_defined() {
    let sketch = filleted(CornerSize::Radius(3.0), &[1, 2, 3, 4]);
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.state, Some(ConstraintState::FullyConstrained));
    let fillet = sketch.fillet(FILLET).expect("the fillet is recorded");
    assert_eq!(fillet.corners.len(), 4);
    let radii = sketch
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c, SketchConstraint::Radius { .. }))
        .count();
    let equal = sketch
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c, SketchConstraint::EqualRadius { .. }))
        .count();
    assert_eq!((radii, equal), (1, 3));
    // The width still measures between the sharp corners.
    let width = pos(&sketch, Uuid::from_u128(1)).distance(pos(&sketch, Uuid::from_u128(2)));
    assert!((width - 40.0).abs() < 1e-7, "width {width}");
    for corner in &fillet.corners {
        let Some(SketchEntity::Arc { center, start, .. }) = sketch.entity(corner.curve) else {
            panic!("a fillet corner is an arc");
        };
        let radius = pos(&sketch, center).distance(pos(&sketch, start));
        assert!((radius - 3.0).abs() < 1e-7, "radius {radius}");
        let sharp = pos(&sketch, corner.sharp);
        for side in &corner.sides {
            let end = pos(&sketch, side.end);
            assert!((sharp.distance(end) - 3.0).abs() < 1e-7);
        }
    }
}

#[test]
fn a_fillet_opens_from_its_arc_and_its_sharp() {
    let sketch = filleted(CornerSize::Radius(3.0), &[1]);
    let corner = &sketch
        .fillet(FILLET)
        .expect("the fillet is recorded")
        .corners[0];
    let fillet = Some(OwnedShape::Fillet(FILLET));
    assert_eq!(sketch.shape_owning(corner.curve), fillet);
    assert_eq!(sketch.shape_owning(corner.sharp), fillet);
    assert_eq!(sketch.shape_owning(Uuid::from_u128(3)), None);
}

#[test]
fn deleting_the_fillet_puts_the_corners_back() {
    let original = rectangle();
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2, 3, 4]);
    sketch.apply_change(SketchChange::DeleteFillet { id: FILLET });
    assert_eq!(sketch.entities, original.entities);
    assert_eq!(sketch.constraints, original.constraints);
    assert_eq!(sketch.points.len(), original.points.len());
    assert!(sketch.fillets.is_empty());
}

#[test]
fn taking_control_keeps_the_arcs_and_drops_unused_sharps() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 4]);
    let fillet = sketch
        .fillet(FILLET)
        .cloned()
        .expect("the fillet is recorded");
    let constraints = sketch.constraints.len();
    sketch.apply_change(SketchChange::ReleaseFillet { id: FILLET });
    assert!(sketch.fillets.is_empty());
    assert!(fillet
        .corners
        .iter()
        .all(|c| sketch.entity(c.curve).is_some()));
    // Corner 4 held nothing else, corner 1 keeps the width dimension and its anchor.
    assert!(sketch.point_position(Uuid::from_u128(4)).is_none());
    assert!(sketch.point_position(Uuid::from_u128(1)).is_some());
    assert_eq!(sketch.constraints.len(), constraints - 2);
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::FullyConstrained)
    );
}

#[test]
fn taking_control_of_a_corner_of_two_coincident_points_drops_both() {
    let mut sketch = Sketch::default();
    for (i, (x, y)) in (1u128..).zip([(0.0, 0.0), (20.0, 0.0), (20.0, 0.0), (20.0, 20.0)]) {
        sketch.apply_change(SketchChange::AddPoint {
            id: Uuid::from_u128(i),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    for (id, start, end) in [(11, 1, 2), (12, 3, 4)] {
        sketch.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(id),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        });
    }
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(21),
        constraint: SketchConstraint::Coincident {
            a: Uuid::from_u128(3),
            b: Uuid::from_u128(2),
        },
    });
    let corner = sketch.corner_at(Uuid::from_u128(2)).expect("a corner");
    let changes =
        fillet_changes(&sketch, FILLET, &[corner], CornerSize::Radius(3.0)).expect("fits");
    apply(&mut sketch, changes);
    sketch.apply_change(SketchChange::ReleaseFillet { id: FILLET });
    for point in [2, 3] {
        assert!(sketch.point_position(Uuid::from_u128(point)).is_none());
    }
}

#[test]
fn deleting_a_trimmed_line_releases_its_corner() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[2, 3]);
    let arc = sketch.fillet(FILLET).expect("recorded").corners[0].curve;
    sketch.apply_change(SketchChange::DeleteEntity {
        id: Uuid::from_u128(11),
    });
    let fillet = sketch.fillet(FILLET).expect("corner 3 stays");
    assert_eq!(fillet.corners.len(), 1);
    assert!(sketch.entity(arc).is_some());
}

#[test]
fn a_radius_past_the_line_is_refused() {
    let sketch = rectangle();
    let result = fillet_changes(
        &sketch,
        FILLET,
        &corners(&sketch, &[2, 3]),
        CornerSize::Radius(12.0),
    );
    assert_eq!(result, Err(FilletError::TooLarge(Uuid::from_u128(12))));
}

#[test]
fn chamfer_angle_sets_the_corner_at_the_first_line() {
    let mut sketch = rectangle();
    let corner = sketch
        .corner_at(Uuid::from_u128(2))
        .expect("a rectangle corner");
    let changes = fillet_changes(
        &sketch,
        FILLET,
        &[corner],
        CornerSize::DistanceAngle(4.0, 30f64.to_radians()),
    )
    .expect("fits");
    apply(&mut sketch, changes);
    let fillet = sketch.fillet(FILLET).expect("recorded");
    let corner = &fillet.corners[0];
    let sharp = pos(&sketch, corner.sharp);
    let first = pos(&sketch, corner.sides[0].end);
    let second = pos(&sketch, corner.sides[1].end);
    assert!((sharp.distance(first) - 4.0).abs() < 1e-7);
    let back = (sharp.x - first.x, sharp.y - first.y);
    let across = (second.x - first.x, second.y - first.y);
    let angle =
        (back.0 * across.0 + back.1 * across.1) / (back.0.hypot(back.1) * across.0.hypot(across.1));
    assert!(
        (angle.acos().to_degrees() - 30.0).abs() < 1e-6,
        "angle {}",
        angle.acos().to_degrees()
    );
}

#[test]
fn a_fillet_between_a_line_and_an_arc_touches_both() {
    let mut sketch = Sketch::default();
    let point = |sketch: &mut Sketch, id: u128, x: f64, y: f64| {
        sketch.apply_change(SketchChange::AddPoint {
            id: Uuid::from_u128(id),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    };
    point(&mut sketch, 1, -20.0, 0.0);
    point(&mut sketch, 2, 0.0, 0.0);
    point(&mut sketch, 3, 10.0, 0.0);
    point(&mut sketch, 4, 10.0, 10.0);
    sketch.apply_change(SketchChange::AddEntity {
        id: Uuid::from_u128(11),
        entity: SketchEntity::Line {
            start: Uuid::from_u128(1),
            end: Uuid::from_u128(2),
        },
    });
    // A quarter circle around (10, 0) from the corner up to (10, 10).
    sketch.apply_change(SketchChange::AddEntity {
        id: Uuid::from_u128(12),
        entity: SketchEntity::Arc {
            center: Uuid::from_u128(3),
            start: Uuid::from_u128(4),
            end: Uuid::from_u128(2),
        },
    });
    let corner = sketch.corner_at(Uuid::from_u128(2)).expect("a corner");
    let changes =
        fillet_changes(&sketch, FILLET, &[corner], CornerSize::Radius(2.0)).expect("fits");
    apply(&mut sketch, changes);
    let corner = &sketch.fillet(FILLET).expect("recorded").corners[0];
    let Some(SketchEntity::Arc { center, start, .. }) = sketch.entity(corner.curve) else {
        panic!("a fillet corner is an arc");
    };
    let c = pos(&sketch, center);
    assert!((c.distance(pos(&sketch, start)) - 2.0).abs() < 1e-7);
    // Tangent to the line y = 0 and to the circle of radius 10.
    assert!((c.y.abs() - 2.0).abs() < 1e-7);
    let to_arc_center = c.distance(Point2D::new(10.0, 0.0));
    assert!(
        (to_arc_center - 12.0).abs() < 1e-7 || (to_arc_center - 8.0).abs() < 1e-7,
        "{to_arc_center}"
    );
}

#[test]
fn losing_the_first_corner_hands_its_radius_on() {
    let mut sketch = filleted(CornerSize::Radius(5.0), &[2, 3]);
    let (radius, released) = {
        let first = &sketch.fillet(FILLET).expect("recorded").corners[0];
        let radius = first
            .constraints
            .iter()
            .copied()
            .find(|c| {
                matches!(
                    constraint(&sketch, *c),
                    Some(SketchConstraint::Radius { .. })
                )
            })
            .expect("the first corner holds the radius");
        (radius, first.curve)
    };
    sketch.apply_change(SketchChange::DeleteEntity {
        id: Uuid::from_u128(11),
    });
    let first = &sketch.fillet(FILLET).expect("corner 3 stays").corners[0];
    assert!(first.constraints.contains(&radius));
    assert_eq!(
        constraint(&sketch, radius),
        Some(&SketchConstraint::Radius {
            entity: first.curve,
            value: 5.0,
        })
    );
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    apply_solution(&mut sketch, &solved);
    let Some(SketchEntity::Arc { center, start, .. }) = sketch.entity(released) else {
        panic!("the released corner keeps its arc");
    };
    let size = pos(&sketch, center).distance(pos(&sketch, start));
    assert!((size - 5.0).abs() < 1e-7, "radius {size}");
}

#[test]
fn a_polygon_corner_is_refused_naming_the_polygon() {
    let id = Uuid::from_u128(77);
    let mut sketch = Sketch::default();
    sketch.apply_change(SketchChange::AddPoint {
        id: polygon_part(id, PolygonPart::Corner(0)),
        point: SketchPoint {
            pos: Point2D::new(20.0, 0.0),
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::SetPolygon {
        id,
        polygon: SketchPolygon {
            center: ORIGIN,
            sides: 6,
            fit: PolygonFit::Inscribed,
        },
    });
    for corner in [0, 3] {
        assert_eq!(
            sketch.corner_at(polygon_part(id, PolygonPart::Corner(corner))),
            Err(CornerError::Polygon(id))
        );
    }
    assert_eq!(
        sketch.corner_of(
            polygon_part(id, PolygonPart::Side(0)),
            polygon_part(id, PolygonPart::Side(1))
        ),
        Err(CornerError::Polygon(id))
    );
}

/// The dialog's corners of a stored fillet, as editing it finds them.
fn stored_corners(
    sketch: &Sketch,
    points: &[u128],
) -> Vec<modeling_module::operation::sketch_fillet::Corner> {
    let base = sketch.without_fillet(FILLET);
    points
        .iter()
        .map(|p| {
            let sharp = Uuid::from_u128(*p);
            sketch
                .stored_corner(FILLET, sharp)
                .or_else(|| base.corner_at(sharp).ok())
                .expect("a rectangle corner joins two lines")
        })
        .collect()
}

fn edited(sketch: &mut Sketch, points: &[u128], size: CornerSize) -> Vec<SketchChange> {
    let changes =
        fillet_changes(sketch, FILLET, &stored_corners(sketch, points), size).expect("fits");
    apply(sketch, changes.clone());
    changes
}

/// A circle around the center of the fillet's first arc, sharing its point.
fn circle_on_first_center(sketch: &mut Sketch) -> Uuid {
    let arc = sketch.fillet(FILLET).expect("recorded").corners[0].curve;
    let Some(SketchEntity::Arc { center, .. }) = sketch.entity(arc) else {
        panic!("a fillet corner is an arc");
    };
    let circle = Uuid::from_u128(99);
    sketch.apply_change(SketchChange::AddEntity {
        id: circle,
        entity: SketchEntity::Circle {
            center,
            radius: 1.0,
        },
    });
    circle
}

#[test]
fn every_edit_keeps_the_ids_of_the_corners_it_keeps() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2, 3]);
    let circle = circle_on_first_center(&mut sketch);
    let before = sketch.fillet(FILLET).cloned().expect("recorded");
    let changes = edited(&mut sketch, &[1, 2, 4], CornerSize::Radius(5.0));
    assert!(!changes.iter().any(|c| matches!(
        c,
        SketchChange::DeleteEntity { id } if before.corners[..2].iter().any(|k| k.curve == *id)
    )));
    let after = sketch.fillet(FILLET).expect("still recorded");
    for (old, new) in before.corners[..2].iter().zip(&after.corners) {
        assert_eq!((old.curve, old.sides), (new.curve, new.sides));
        assert_eq!(old.constraints, new.constraints);
    }
    assert!(sketch.entity(circle).is_some());
    assert!(sketch.entity(before.corners[2].curve).is_none());
    assert_eq!(after.corners[2].sharp, Uuid::from_u128(4));
}

#[test]
fn dropping_the_first_corner_hands_its_radius_dimension_to_the_new_first() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2]);
    let radius = |sketch: &Sketch| {
        sketch
            .fillet(FILLET)
            .expect("recorded")
            .corners
            .iter()
            .flat_map(|c| c.constraints.iter().copied())
            .find(|c| {
                matches!(
                    constraint(sketch, *c),
                    Some(SketchConstraint::Radius { .. })
                )
            })
            .expect("the fillet keeps one radius")
    };
    let first = radius(&sketch);
    edited(&mut sketch, &[2], CornerSize::Radius(4.0));
    assert_eq!(radius(&sketch), first);
    // Corner 1 is sharp again: both its lines end at it.
    for line in [11, 14] {
        let entity = sketch.entity(Uuid::from_u128(line)).expect("kept");
        assert!(entity.points().contains(&Uuid::from_u128(1)));
    }
}

#[test]
fn moving_the_first_corner_last_keeps_its_radius_dimension_first() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2, 3]);
    let radius = |sketch: &Sketch| {
        sketch
            .constraints
            .iter()
            .find_map(|(id, c)| matches!(c, SketchConstraint::Radius { .. }).then_some(*id))
            .expect("the fillet keeps one radius")
    };
    let first = radius(&sketch);
    edited(&mut sketch, &[2, 3, 1], CornerSize::Radius(4.0));
    let fillet = sketch.fillet(FILLET).expect("recorded");
    assert_eq!(radius(&sketch), first);
    assert!(fillet.corners[0].constraints.contains(&first));
    for id in fillet.corners.iter().flat_map(|c| &c.constraints) {
        assert!(constraint(&sketch, *id).is_some());
    }
}

#[test]
fn flipping_a_chamfer_keeps_each_end_on_its_line() {
    let mut sketch = rectangle();
    let corner = sketch.corner_at(Uuid::from_u128(2)).expect("a corner");
    let changes = fillet_changes(
        &sketch,
        FILLET,
        &[corner],
        CornerSize::TwoDistances(4.0, 2.0),
    )
    .expect("fits");
    apply(&mut sketch, changes);
    let before = sketch.fillet(FILLET).expect("recorded").corners[0].clone();
    let mut flipped = stored_corners(&sketch, &[2]);
    flipped[0].sides.swap(0, 1);
    let changes = fillet_changes(
        &sketch,
        FILLET,
        &flipped,
        CornerSize::TwoDistances(4.0, 2.0),
    )
    .expect("fits");
    apply(&mut sketch, changes);
    let after = &sketch.fillet(FILLET).expect("recorded").corners[0];
    assert_eq!(after.sides, [before.sides[1], before.sides[0]]);
    assert_eq!(after.curve, before.curve);
    let first = pos(&sketch, after.sides[0].end);
    assert!((pos(&sketch, after.sharp).distance(first) - 4.0).abs() < 1e-7);
}

#[test]
fn an_edit_keeps_the_stored_side_order_of_a_corner() {
    let mut sketch = rectangle();
    let mut corner = sketch.corner_at(Uuid::from_u128(2)).expect("a corner");
    corner.sides.swap(0, 1);
    let changes = fillet_changes(
        &sketch,
        FILLET,
        &[corner],
        CornerSize::TwoDistances(4.0, 2.0),
    )
    .expect("fits");
    apply(&mut sketch, changes);
    let before = sketch.fillet(FILLET).expect("recorded").corners[0].sides;
    edited(&mut sketch, &[2], CornerSize::TwoDistances(5.0, 2.0));
    let after = &sketch.fillet(FILLET).expect("recorded").corners[0];
    assert_eq!(after.sides, before);
    let first = pos(&sketch, after.sides[0].end);
    assert!((pos(&sketch, after.sharp).distance(first) - 5.0).abs() < 1e-7);
}

#[test]
fn a_corner_added_again_leaves_a_circle_on_its_old_center_alone() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2]);
    let circle = circle_on_first_center(&mut sketch);
    let Some(SketchEntity::Circle { center: old, .. }) = sketch.entity(circle) else {
        panic!("the circle was added");
    };
    edited(&mut sketch, &[2], CornerSize::Radius(3.0));
    edited(&mut sketch, &[2, 1], CornerSize::Radius(3.0));
    let fillet = sketch.fillet(FILLET).cloned().expect("recorded");
    let again = fillet
        .corners
        .iter()
        .find(|c| c.sharp == Uuid::from_u128(1))
        .expect("the corner is filleted again");
    let Some(SketchEntity::Arc { center, .. }) = sketch.entity(again.curve) else {
        panic!("a fillet corner is an arc");
    };
    assert_ne!(center, old);
    assert!(sketch.point_position(old).is_some());
}

#[test]
fn deleting_the_fillet_keeps_geometry_on_its_points_and_hands_on_end_constraints() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2]);
    let circle = circle_on_first_center(&mut sketch);
    let end = sketch.fillet(FILLET).expect("recorded").corners[1].sides[0].end;
    let dimension = Uuid::from_u128(98);
    sketch.apply_change(SketchChange::AddConstraint {
        id: dimension,
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(4),
            b: end,
            value: 30.0,
            axis: DistanceAxis::Aligned,
        },
    });
    sketch.apply_change(SketchChange::DeleteFillet { id: FILLET });
    assert!(sketch.entity(circle).is_some());
    assert!(sketch.point_position(end).is_none());
    let Some(SketchConstraint::Distance { b, .. }) = constraint(&sketch, dimension) else {
        panic!("the dimension stays");
    };
    assert_eq!(*b, Uuid::from_u128(2));
}

#[test]
fn a_pattern_and_an_offset_of_the_fillet_keep_their_sources_through_an_edit() {
    use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2, 3, 4]);
    let fillet = sketch.fillet(FILLET).cloned().expect("recorded");
    let chain: Vec<Uuid> = (11..15)
        .map(Uuid::from_u128)
        .chain(fillet.corners.iter().map(|c| c.curve))
        .collect();
    let linear = SketchPattern::new(
        chain.clone(),
        PatternKind::Linear {
            first: PatternRow {
                direction: Uuid::from_u128(11),
                count: 2,
                spacing: 60.0,
            },
            second: None,
        },
    );
    let mut offset = SketchPattern::new(
        chain.clone(),
        PatternKind::Offset {
            distance: 2.0,
            right: Vec::new(),
        },
    );
    offset.resolve_offset_sides(&sketch, None);
    for (n, pattern) in [(201u128, linear), (202, offset)] {
        sketch.apply_change(SketchChange::SetPattern {
            id: Uuid::from_u128(n),
            pattern,
        });
    }
    edited(&mut sketch, &[1, 2, 3, 4], CornerSize::Radius(5.0));
    for n in [201u128, 202] {
        let pattern = sketch
            .pattern(Uuid::from_u128(n))
            .expect("the pattern stays");
        assert_eq!(pattern.sources, chain);
    }
}

#[test]
fn a_line_folded_past_its_chamfer_collapses() {
    use modeling_module::operation::sketch_collapse::Collapse;
    let before = filleted(CornerSize::Equal(2.0), &[2, 3]);
    let mut after = before.clone();
    after.apply_change(SketchChange::SetConstraintValue {
        id: Uuid::from_u128(26),
        value: 3.0,
    });
    let solved = solve_sketch(&after, None);
    apply_solution(&mut after, &solved);
    assert_eq!(
        after.new_collapse(&before),
        Some(Collapse::Folded {
            curve: Uuid::from_u128(12),
            fillet: FILLET,
        })
    );
}

#[test]
fn a_corner_dropped_with_its_line_leaves_no_lone_sharp() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[3, 4]);
    sketch.apply_change(SketchChange::DeleteEntity {
        id: Uuid::from_u128(13),
    });
    assert!(sketch.fillets.is_empty());
    assert!(sketch.point_position(Uuid::from_u128(4)).is_none());
    // Corner 3 keeps its sharp, the height dimension measures to it.
    assert!(sketch.point_position(Uuid::from_u128(3)).is_some());
}

#[test]
fn a_chamfer_corner_dropped_with_its_line_takes_its_size_links_along() {
    let mut sketch = filleted(CornerSize::TwoDistances(4.0, 2.0), &[1, 2, 3, 4]);
    sketch.apply_change(SketchChange::DeleteEntity {
        id: Uuid::from_u128(13),
    });
    assert_eq!(sketch.fillet(FILLET).map(|f| f.corners.len()), Some(2));
    assert!(sketch.point_position(Uuid::from_u128(4)).is_none());
    assert!(sketch.point_position(Uuid::from_u128(3)).is_some());
}

#[test]
fn chamfer_distances_start_on_the_side_nearer_horizontal() {
    let sketch = rectangle();
    for corner in corners(&sketch, &[1, 2, 3, 4]) {
        assert!(
            [11, 13].map(Uuid::from_u128).contains(&corner.sides[0].0),
            "{corner:?}"
        );
    }
}

/// The rectangle with lines 15 and 16 from corner to corner, construction when `construction` is set.
fn with_diagonals(construction: bool) -> Sketch {
    let mut sketch = rectangle();
    for (id, start, end) in [(15, 1, 3), (16, 2, 4)] {
        sketch.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(id),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        });
        sketch.apply_change(SketchChange::SetConstruction {
            id: Uuid::from_u128(id),
            construction,
        });
    }
    sketch
}

#[test]
fn construction_diagonals_stay_on_the_sharp_corners_of_a_fillet() {
    let original = with_diagonals(true);
    let mut sketch = original.clone();
    let corners = corners(&sketch, &[1, 2, 3, 4]);
    let changes = fillet_changes(&sketch, FILLET, &corners, CornerSize::Radius(3.0)).expect("fits");
    apply(&mut sketch, changes);
    for (id, start, end) in [(15, 1, 3), (16, 2, 4)] {
        assert_eq!(
            sketch.entity(Uuid::from_u128(id)),
            Some(SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            })
        );
    }
    let mut deleted = sketch.clone();
    deleted.apply_change(SketchChange::DeleteFillet { id: FILLET });
    assert_eq!(deleted.entities, original.entities);
    sketch.apply_change(SketchChange::ReleaseFillet { id: FILLET });
    for point in 1..=4 {
        assert!(sketch.point_position(Uuid::from_u128(point)).is_some());
    }
}

#[test]
fn a_corner_of_three_drawn_curves_is_refused() {
    let sketch = with_diagonals(false);
    assert_eq!(
        sketch.corner_at(Uuid::from_u128(1)),
        Err(CornerError::Branch)
    );
}

#[test]
fn filleted_sharp_corners_are_not_lone_points() {
    let sketch = filleted(CornerSize::Radius(3.0), &[1, 2, 3, 4]);
    assert!(sketch.lone_points().is_empty());
}

#[test]
fn an_arc_folded_past_its_fillet_collapses() {
    use modeling_module::operation::sketch_collapse::Collapse;
    let rim = std::f64::consts::FRAC_1_SQRT_2 * 10.0;
    // A line into the corner and an eighth of a circle around (10, 0) ending at it, then mirrored to start at it.
    for side in [1.0, -1.0] {
        let mut before = Sketch::default();
        for (id, (x, y)) in [
            (1u128, (-40.0, 0.0)),
            (2, (0.0, 0.0)),
            (3, (10.0, 0.0)),
            (4, (10.0 - rim, side * rim)),
        ] {
            before.apply_change(SketchChange::AddPoint {
                id: Uuid::from_u128(id),
                point: SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: true,
                },
            });
        }
        before.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(11),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        });
        let (start, end) = if side > 0.0 { (4, 2) } else { (2, 4) };
        before.apply_change(SketchChange::AddEntity {
            id: Uuid::from_u128(12),
            entity: SketchEntity::Arc {
                center: Uuid::from_u128(3),
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        });
        let corner = before.corner_at(Uuid::from_u128(2)).expect("a corner");
        let changes =
            fillet_changes(&before, FILLET, &[corner], CornerSize::Radius(2.0)).expect("fits");
        apply(&mut before, changes);
        let radius = before
            .constraints
            .iter()
            .find_map(|(id, c)| matches!(c, SketchConstraint::Radius { .. }).then_some(*id))
            .expect("the fillet holds its radius");
        let mut after = before.clone();
        after.apply_change(SketchChange::SetConstraintValue {
            id: radius,
            value: 30.0,
        });
        let solved = solve_sketch(&after, None);
        apply_solution(&mut after, &solved);
        assert_eq!(
            after.new_collapse(&before),
            Some(Collapse::Folded {
                curve: Uuid::from_u128(12),
                fillet: FILLET,
            }),
            "arc on side {side}"
        );
    }
}

/// The points the entities of `sketch` name without the sketch holding them.
fn missing_points(sketch: &Sketch) -> Vec<Uuid> {
    sketch
        .entities
        .iter()
        .flat_map(|(_, entity)| entity.points())
        .filter(|id| sketch.point_position(*id).is_none())
        .collect()
}

const SIZES: [CornerSize; 4] = [
    CornerSize::Radius(3.0),
    CornerSize::Equal(3.0),
    CornerSize::TwoDistances(4.0, 2.0),
    CornerSize::DistanceAngle(3.0, 0.6),
];

#[test]
fn a_corner_changed_to_another_kind_holds_what_a_new_one_holds() {
    for from in SIZES {
        for to in SIZES {
            for kept in [&[1, 2, 3][..], &[3, 1]] {
                let mut sketch = filleted(from, &[1, 2, 3]);
                edited(&mut sketch, kept, to);
                let new = filleted(to, kept);
                let case = format!("{from:?} to {to:?} on {kept:?}");
                assert_eq!(missing_points(&sketch), Vec::<Uuid>::new(), "{case}");
                assert_eq!(sketch.points.len(), new.points.len(), "{case}");
                assert_eq!(sketch.entities.len(), new.entities.len(), "{case}");
                assert_eq!(sketch.constraints.len(), new.constraints.len(), "{case}");
                for (id, point) in &new.points {
                    let near = sketch
                        .points
                        .iter()
                        .any(|(_, p)| p.pos.distance(point.pos) < 1e-6);
                    assert!(near, "{case}: no point where {id} lies");
                }
                assert_eq!(
                    solve_sketch(&sketch, None).state,
                    Some(ConstraintState::FullyConstrained),
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn deleting_a_fillet_after_changes_of_its_kind_leaves_the_sharp_sketch() {
    let sorted = |sketch: &Sketch| {
        let mut ids: Vec<Uuid> = (sketch.points.iter().map(|(id, _)| *id))
            .chain(sketch.entities.iter().map(|(id, _)| *id))
            .chain(sketch.constraints.iter().map(|(id, _)| *id))
            .collect();
        ids.sort_unstable();
        ids
    };
    for from in SIZES {
        for to in SIZES {
            for back in SIZES {
                let mut sketch = filleted(from, &[1, 2, 3, 4]);
                edited(&mut sketch, &[1, 2, 3, 4], to);
                edited(&mut sketch, &[2, 3, 4], back);
                sketch.apply_change(SketchChange::DeleteFillet { id: FILLET });
                let case = format!("{from:?} to {to:?} to {back:?}");
                assert_eq!(sorted(&sketch), sorted(&rectangle()), "{case}");
                assert_eq!(sketch.entities, rectangle().entities, "{case}");
            }
        }
    }
}

#[test]
fn a_fillet_changed_to_a_chamfer_leaves_the_circle_on_its_center() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2]);
    let circle = circle_on_first_center(&mut sketch);
    let Some(SketchEntity::Circle { center, .. }) = sketch.entity(circle) else {
        panic!("the circle is stored");
    };
    let at = pos(&sketch, center);
    edited(&mut sketch, &[1, 2], CornerSize::Equal(3.0));
    assert!(sketch.entity(circle).is_some());
    assert!(pos(&sketch, center).distance(at) < 1e-9);

    // Rounded again, the corner gets a center of its own.
    edited(&mut sketch, &[1, 2], CornerSize::Radius(5.0));
    assert_eq!(missing_points(&sketch), Vec::<Uuid>::new());
    let curve = sketch.fillet(FILLET).expect("recorded").corners[0].curve;
    let Some(SketchEntity::Arc { center: new, .. }) = sketch.entity(curve) else {
        panic!("a fillet corner is an arc");
    };
    assert_ne!(new, center);
    assert!(pos(&sketch, center).distance(at) < 1e-9);
}

#[test]
fn a_patterned_corner_leaves_nothing_behind_in_the_pattern() {
    let ids = |sketch: &Sketch| {
        let mut ids: Vec<Uuid> = (sketch.points.iter().map(|(id, _)| *id))
            .chain(sketch.entities.iter().map(|(id, _)| *id))
            .chain(sketch.constraints.iter().map(|(id, _)| *id))
            .collect();
        ids.sort_unstable();
        ids
    };
    let patterned = |mut sketch: Sketch| {
        let sources = sketch.entities.iter().map(|(id, _)| *id).collect();
        sketch.apply_change(SketchChange::SetPattern {
            id: Uuid::from_u128(0x9a77),
            pattern: SketchPattern {
                sources,
                kind: PatternKind::Linear {
                    first: PatternRow {
                        direction: X_AXIS,
                        count: 3,
                        spacing: 50.0,
                    },
                    second: None,
                },
                mixed_ids: false,
            },
        });
        sketch
    };
    let sharp = patterned(rectangle());
    for from in SIZES {
        for to in SIZES {
            let case = format!("{from:?} to {to:?}");
            let mut sketch = patterned(filleted(from, &[1, 2, 3]));
            edited(&mut sketch, &[1, 2, 3], to);
            assert_eq!(missing_points(&sketch), Vec::<Uuid>::new(), "{case}");
            let new = patterned(filleted(to, &[1, 2, 3]));
            assert_eq!(sketch.points.len(), new.points.len(), "{case}");
            assert_eq!(sketch.entities.len(), new.entities.len(), "{case}");

            edited(&mut sketch, &[1, 3], to);
            sketch.apply_change(SketchChange::DeleteFillet { id: FILLET });
            assert_eq!(ids(&sketch), ids(&sharp), "{case}");
        }
    }
}

/// The arc centers of the fillet, `None` for a center the sketch does not hold.
fn centers(sketch: &Sketch) -> Vec<Option<Point2D>> {
    let fillet = sketch.fillet(FILLET).expect("recorded");
    fillet
        .corners
        .iter()
        .filter_map(|c| match sketch.entity(c.curve) {
            Some(SketchEntity::Arc { center, .. }) => Some(sketch.point_position(center)),
            _ => None,
        })
        .collect()
}

/// The positions of the points of `sketch`, sorted.
fn positions(sketch: &Sketch) -> Vec<(i64, i64)> {
    let rounded = |v: f64| (v * 1e6).round() as i64;
    let mut points: Vec<(i64, i64)> = sketch
        .points
        .iter()
        .map(|(_, p)| (rounded(p.pos.x), rounded(p.pos.y)))
        .collect();
    points.sort_unstable();
    points
}

const CHAMFERS: [CornerSize; 3] = [
    CornerSize::Equal(3.0),
    CornerSize::TwoDistances(3.0, 4.0),
    CornerSize::DistanceAngle(3.0, 0.5),
];

#[test]
fn a_chamfer_turned_into_a_fillet_is_the_fillet_made_at_once() {
    for corners in [&[1][..], &[1, 2, 3, 4]] {
        let fillet = filleted(CornerSize::Radius(3.0), corners);
        for chamfer in CHAMFERS {
            let mut sketch = filleted(chamfer, corners);
            edited(&mut sketch, corners, CornerSize::Radius(3.0));
            assert_eq!(centers(&sketch), centers(&fillet), "{chamfer:?}");
            assert_eq!(positions(&sketch), positions(&fillet), "{chamfer:?}");
            assert_eq!(sketch.constraints.len(), fillet.constraints.len());
            assert_eq!(
                solve_sketch(&sketch, None).state,
                Some(ConstraintState::FullyConstrained)
            );
        }
    }
}

#[test]
fn a_fillet_turned_into_a_chamfer_leaves_no_center() {
    for corners in [&[1][..], &[1, 2, 3, 4]] {
        for size in CHAMFERS {
            let chamfer = filleted(size, corners);
            let mut sketch = filleted(CornerSize::Radius(3.0), corners);
            edited(&mut sketch, corners, size);
            assert_eq!(positions(&sketch), positions(&chamfer), "{size:?}");
            assert_eq!(sketch.constraints.len(), chamfer.constraints.len());
        }
    }
}

#[test]
fn a_fillet_turned_into_a_chamfer_and_back_leaves_a_circle_on_its_old_center_alone() {
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2]);
    let circle = circle_on_first_center(&mut sketch);
    let Some(SketchEntity::Circle { center: old, .. }) = sketch.entity(circle) else {
        panic!("the circle was added");
    };
    let at = sketch.point_position(old);
    edited(&mut sketch, &[1, 2], CornerSize::Equal(5.0));
    assert_eq!(sketch.point_position(old), at);
    edited(&mut sketch, &[1, 2], CornerSize::Radius(5.0));
    assert_eq!(sketch.point_position(old), at);
    assert_eq!(centers(&sketch).len(), 2);
    assert!(centers(&sketch).iter().all(|c| c.is_some() && *c != at));
}

#[test]
fn a_new_radius_gives_a_saved_arc_without_a_center_its_center() {
    let fillet = filleted(CornerSize::Radius(4.0), &[1, 2]);
    let mut sketch = filleted(CornerSize::Radius(3.0), &[1, 2]);
    let curves: Vec<Uuid> = sketch
        .fillet(FILLET)
        .expect("recorded")
        .corners
        .iter()
        .map(|c| c.curve)
        .collect();
    for curve in curves {
        let Some(SketchEntity::Arc { center, .. }) = sketch.entity(curve) else {
            panic!("a fillet corner is an arc");
        };
        sketch.points.retain(|(id, _)| *id != center);
    }
    assert_eq!(centers(&sketch), [None, None]);
    edited(&mut sketch, &[1, 2], CornerSize::Radius(4.0));
    assert_eq!(centers(&sketch), centers(&fillet));
    assert_eq!(positions(&sketch), positions(&fillet));
}

#[test]
fn trimming_the_first_arc_keeps_the_radius_formula_on_both_remaining_corners() {
    use modeling_module::expression::{Expression, Parameter, Units};
    use modeling_module::number::Input;
    use modeling_module::operation::sketch_edit::trim_changes;
    use modeling_module::operation::ModelingOperation;
    use modeling_module::persistent_data::PersistentData;

    let sketch = filleted(CornerSize::Radius(5.0), &[2, 3, 4]);
    let first = &sketch.fillet(FILLET).unwrap().corners[0];
    let radius = sketch
        .constraints
        .iter()
        .find_map(|(id, c)| matches!(c, SketchConstraint::Radius { .. }).then_some(*id))
        .unwrap();
    let at = Point2D::new(38.5, 1.5);
    let changes = trim_changes(&sketch, first.curve, at, Uuid::new_v4).unwrap();
    let formula = (
        Input::Dimension(radius),
        Expression::new("R", Units::default()),
    );
    let step = common::dialog::sketch_edit(&sketch, changes, vec![formula.clone()]);
    assert_eq!(step.expressions, [formula]);
    let resized = PersistentData::default()
        .resolve(&step, &[Parameter::new("R", "3 mm")])
        .unwrap();
    let ModelingOperation::Sketch(mut after) = resized.operation else {
        panic!("the step stays a sketch");
    };
    apply(&mut after, vec![]);
    let corners = &after.fillet(FILLET).unwrap().corners;
    assert_eq!(corners.len(), 2);
    assert!(corners[0].constraints.contains(&radius));
    for corner in corners {
        let Some(SketchEntity::Arc { center, start, .. }) = after.entity(corner.curve) else {
            panic!("the corner stays round");
        };
        let size = pos(&after, center).distance(pos(&after, start));
        assert!((size - 3.0).abs() < 1e-7, "radius {size}");
    }
}
