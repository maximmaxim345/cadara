// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{
    projected_point_ids, DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchChange,
    SketchConstraint, SketchEntity, SketchPoint, ORIGIN, X_AXIS,
};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_commit::solve_edit;
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_transform::{
    copy_changes, move_changes, PickError, Transform, TransformError, Transformed,
};
use modeling_module::operation::Operation;
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

const DIALOG: Uuid = Uuid::from_u128(0xd1a106);

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn with(mut sketch: Sketch, changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

const fn point(n: u128, x: f64, y: f64) -> SketchChange {
    SketchChange::AddPoint {
        id: id(n),
        point: SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    }
}

const fn line(n: u128, start: Uuid, end: Uuid) -> SketchChange {
    SketchChange::AddEntity {
        id: id(n),
        entity: SketchEntity::Line { start, end },
    }
}

const fn arc(n: u128, center: Uuid, start: Uuid, end: Uuid) -> SketchChange {
    SketchChange::AddEntity {
        id: id(n),
        entity: SketchEntity::Arc { center, start, end },
    }
}

const fn held(n: u128, constraint: SketchConstraint) -> SketchChange {
    SketchChange::AddConstraint {
        id: id(n),
        constraint,
    }
}

const fn length(a: Uuid, b: Uuid, value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a,
        b,
        value,
        axis: DistanceAxis::Aligned,
    }
}

/// A 40 x 20 rectangle with its first corner at (10, 10): points 1 to 4, lines 11 to 14 from the
/// bottom counterclockwise, Horizontal 21 and 23, Vertical 22 and 24, width 25 and height 26.
fn rectangle() -> Sketch {
    with(
        Sketch::default(),
        [
            point(1, 10.0, 10.0),
            point(2, 50.0, 10.0),
            point(3, 50.0, 30.0),
            point(4, 10.0, 30.0),
            line(11, id(1), id(2)),
            line(12, id(2), id(3)),
            line(13, id(3), id(4)),
            line(14, id(4), id(1)),
            held(21, SketchConstraint::Horizontal { line: id(11) }),
            held(22, SketchConstraint::Vertical { line: id(12) }),
            held(23, SketchConstraint::Horizontal { line: id(13) }),
            held(24, SketchConstraint::Vertical { line: id(14) }),
            held(25, length(id(1), id(2), 40.0)),
            held(26, length(id(2), id(3), 20.0)),
        ],
    )
}

const SIDES: [Uuid; 4] = [id(11), id(12), id(13), id(14)];

fn shift(x: f64, y: f64) -> Transform {
    Transform {
        shift: Point2D::new(x, y),
        ..Transform::default()
    }
}

fn turn(center: Point2D, angle: f64) -> Transform {
    Transform {
        center,
        angle,
        ..Transform::default()
    }
}

fn scale(center: Point2D, factor: f64) -> Transform {
    Transform {
        center,
        factor,
        ..Transform::default()
    }
}

/// The value of length dimension `dimension`.
fn length_of(sketch: &Sketch, dimension: Uuid) -> Option<f64> {
    let (_, constraint) = sketch.constraints.iter().find(|(id, _)| *id == dimension)?;
    match constraint {
        SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
            Some(*value)
        }
        _ => None,
    }
}

/// The sketch after committing `transformed`, solver included.
fn committed(sketch: &Sketch, transformed: &Transformed) -> Sketch {
    let changes = solve_edit(sketch, None, transformed.changes.clone(), false)
        .expect("nothing is refused without keeping shape");
    with(sketch.clone(), changes)
}

fn moved(sketch: &Sketch, picks: &[Uuid], transform: Transform) -> (Sketch, Transformed) {
    let transformed = move_changes(sketch, picks, transform, &[], DIALOG).expect("the picks move");
    (committed(sketch, &transformed), transformed)
}

fn copied(sketch: &Sketch, picks: &[Uuid], transform: Transform) -> (Sketch, Transformed) {
    let transformed = copy_changes(sketch, picks, transform, DIALOG).expect("the picks copy");
    (committed(sketch, &transformed), transformed)
}

#[track_caller]
fn assert_at(sketch: &Sketch, point: Uuid, x: f64, y: f64) {
    let at = sketch.point_position(point).expect("the point exists");
    assert!(
        at.distance(Point2D::new(x, y)) < 1e-6,
        "{point} is at {at:?}, not at ({x}, {y})"
    );
}

fn copy_of(source: Uuid) -> Uuid {
    copy_id(DIALOG, source, 1)
}

#[test]
fn a_moved_rectangle_keeps_its_constraints_and_dimensions() {
    let before = rectangle();
    let (after, transformed) = moved(&before, &SIDES, shift(5.0, -3.0));

    assert_at(&after, id(1), 15.0, 7.0);
    assert_at(&after, id(3), 55.0, 27.0);
    assert_eq!(after.constraints, before.constraints);
    assert!(transformed.removed.is_empty());
}

#[test]
fn a_turn_removes_horizontal_and_vertical_and_keeps_the_dimensions() {
    let (after, transformed) = moved(&rectangle(), &SIDES, turn(Point2D::new(10.0, 10.0), 0.5));

    assert_eq!(transformed.removed, [id(21), id(22), id(23), id(24)]);
    assert_eq!(after.constraints.len(), 2);
    assert_at(&after, id(1), 10.0, 10.0);
    let (sin, cos) = 0.5f64.sin_cos();
    assert_at(
        &after,
        id(2),
        40.0f64.mul_add(cos, 10.0),
        40.0f64.mul_add(sin, 10.0),
    );
}

#[test]
fn the_turn_runs_before_the_shift() {
    let transform = Transform {
        center: Point2D::new(10.0, 10.0),
        shift: Point2D::new(5.0, 0.0),
        angle: FRAC_PI_2,
        ..Transform::default()
    };

    let (after, _) = moved(&rectangle(), &SIDES, transform);

    assert_at(&after, id(1), 15.0, 10.0);
    assert_at(&after, id(2), 15.0, 50.0);
}

#[test]
fn a_dimension_to_the_origin_goes_when_the_move_breaks_it_and_stays_along_it() {
    let sketch = with(
        rectangle(),
        [held(
            31,
            SketchConstraint::Distance {
                a: ORIGIN,
                b: id(1),
                value: 10.0,
                axis: DistanceAxis::Horizontal,
            },
        )],
    );

    let (_, across) = moved(&sketch, &SIDES, shift(5.0, 0.0));
    let (_, along) = moved(&sketch, &SIDES, shift(0.0, 5.0));

    assert_eq!(across.removed, [id(31)]);
    assert!(along.removed.is_empty());
}

#[test]
fn one_moved_side_stretches_its_neighbors_and_drops_the_broken_dimension() {
    let (after, transformed) = moved(&rectangle(), &[id(13)], shift(0.0, 5.0));

    assert_at(&after, id(3), 50.0, 35.0);
    assert_at(&after, id(4), 10.0, 35.0);
    assert_at(&after, id(1), 10.0, 10.0);
    assert_eq!(transformed.removed, [id(26)]);
}

#[test]
fn a_line_drawn_from_the_origin_lets_go_of_it_and_keeps_its_length() {
    let sketch = with(
        Sketch::default(),
        [
            point(2, 30.0, 0.0),
            line(11, ORIGIN, id(2)),
            held(21, SketchConstraint::Horizontal { line: id(11) }),
            held(22, length(ORIGIN, id(2), 30.0)),
        ],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], shift(3.0, 4.0));

    assert_eq!(transformed.let_go, [ORIGIN]);
    assert!(transformed.removed.is_empty());
    assert_eq!(
        after.entity(id(11)),
        Some(SketchEntity::Line {
            start: copy_of(ORIGIN),
            end: id(2),
        })
    );
    assert_at(&after, copy_of(ORIGIN), 3.0, 4.0);
    assert_eq!(after.constraints[1].1, length(copy_of(ORIGIN), id(2), 30.0));
}

#[test]
fn a_turn_about_the_origin_keeps_a_line_on_it() {
    let sketch = with(
        Sketch::default(),
        [point(2, 30.0, 0.0), line(11, ORIGIN, id(2))],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], turn(Point2D::default(), FRAC_PI_2));

    assert!(transformed.let_go.is_empty());
    assert_at(&after, id(2), 0.0, 30.0);
}

#[test]
fn a_fixed_point_refuses_the_move() {
    let sketch = with(
        rectangle(),
        [SketchChange::SetPointFixed {
            id: id(1),
            fixed: true,
        }],
    );

    let refused = move_changes(&sketch, &[id(11)], shift(1.0, 0.0), &[], DIALOG);

    assert_eq!(refused, Err(TransformError::Fixed(id(1))));
}

/// The rectangle with geometry `n` held by a Fix.
fn rectangle_fixed_at(n: u128) -> Sketch {
    with(
        rectangle(),
        [held(90, SketchConstraint::Fix { geometry: id(n) })],
    )
}

#[test]
fn what_a_fix_holds_refuses_the_move_picked_or_dragged_along() {
    for (fixed, picks) in [(1, 1), (1, 11), (11, 11), (11, 1), (11, 14)] {
        let sketch = rectangle_fixed_at(fixed);
        let refused = move_changes(&sketch, &[id(picks)], shift(1.0, 2.0), &[], DIALOG);
        assert_eq!(
            refused,
            Err(TransformError::Fixed(id(fixed))),
            "{picks} moves while {fixed} is fixed"
        );
    }
}

#[test]
fn a_fix_leaves_the_move_of_other_geometry_and_a_copy_alone() {
    let sketch = rectangle_fixed_at(11);
    move_changes(&sketch, &[id(13)], shift(0.0, 5.0), &[], DIALOG).expect("the far side moves");
    let copied = copy_changes(&sketch, &[id(11)], shift(1.0, 2.0), DIALOG).expect("it copies");
    let after = with(sketch.clone(), copied.changes);
    assert_eq!(after.point_position(id(1)), sketch.point_position(id(1)));
}

#[test]
fn a_fixed_circle_refuses_a_scale_about_its_center() {
    let circle = SketchEntity::Circle {
        center: id(1),
        radius: 5.0,
    };
    let sketch = with(
        Sketch::default(),
        [
            point(1, 3.0, 4.0),
            SketchChange::AddEntity {
                id: id(11),
                entity: circle,
            },
            held(90, SketchConstraint::Fix { geometry: id(11) }),
        ],
    );
    let scale = Transform {
        factor: 2.0,
        ..turn(Point2D::new(3.0, 4.0), 0.0)
    };
    let refused = move_changes(&sketch, &[id(11)], scale, &[], DIALOG);
    assert_eq!(refused, Err(TransformError::Fixed(id(11))));
}

#[test]
fn a_move_onto_the_opposite_side_is_refused() {
    let refused = move_changes(&rectangle(), &[id(13)], shift(0.0, -20.0), &[], DIALOG);

    assert!(matches!(refused, Err(TransformError::Collapses(_))));
}

/// Lines 11 at y = 5 and 12 at y = -5 joined by the arcs 13 and 14, tangent at every joint.
fn slot() -> Sketch {
    let tangent = |a, b| SketchConstraint::Tangent {
        a: id(a),
        b: id(b),
        internal: false,
    };
    with(
        Sketch::default(),
        [
            point(1, 0.0, 0.0),
            point(2, 30.0, 0.0),
            point(3, 0.0, 5.0),
            point(4, 30.0, 5.0),
            point(5, 0.0, -5.0),
            point(6, 30.0, -5.0),
            line(11, id(3), id(4)),
            line(12, id(5), id(6)),
            arc(13, id(1), id(3), id(5)),
            arc(14, id(2), id(6), id(4)),
            held(21, tangent(11, 13)),
            held(22, tangent(13, 12)),
            held(23, tangent(12, 14)),
            held(24, tangent(14, 11)),
        ],
    )
}

#[test]
fn arcs_beside_a_moved_line_stay_round() {
    let (after, _) = moved(&slot(), &[id(11)], shift(0.0, 4.0));

    assert_at(&after, id(3), 0.0, 9.0);
    assert_at(&after, id(4), 30.0, 9.0);
    for (center, a, b) in [(1, 3, 5), (2, 6, 4)] {
        let at = |n| after.point_position(id(n)).expect("the point exists");
        let gap = at(center).distance(at(a)) - at(center).distance(at(b));
        assert!(gap.abs() < 1e-6, "arc about {center} is off by {gap}");
    }
}

#[test]
fn an_arc_between_two_moved_lines_goes_along() {
    let (after, transformed) = moved(&slot(), &[id(11), id(12)], shift(7.0, 1.0));

    assert_at(&after, id(1), 7.0, 1.0);
    assert_at(&after, id(2), 37.0, 1.0);
    assert!(transformed.removed.is_empty());
}

#[test]
fn an_arc_no_constraint_holds_keeps_its_radius_between_two_moved_lines() {
    let mut sketch = slot();
    sketch.constraints.clear();

    let (after, _) = moved(&sketch, &[id(11), id(12)], shift(7.0, 1.0));

    assert_at(&after, id(1), 7.0, 1.0);
    assert_at(&after, id(2), 37.0, 1.0);
}

#[test]
fn a_side_of_a_polygon_moves_all_of_it() {
    let polygon = id(77);
    let part = |part| polygon_part(polygon, part);
    let sketch = with(
        Sketch::default(),
        [
            SketchChange::AddPoint {
                id: part(PolygonPart::Corner(0)),
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: polygon,
                polygon: SketchPolygon {
                    center: ORIGIN,
                    sides: 6,
                    fit: PolygonFit::Inscribed,
                },
            },
        ],
    );

    let (after, transformed) = moved(&sketch, &[part(PolygonPart::Side(2))], shift(20.0, 5.0));

    assert_eq!(transformed.let_go, [ORIGIN]);
    assert_eq!(
        after.polygon(polygon).map(|p| p.center),
        Some(part(PolygonPart::Center))
    );
    assert_at(&after, part(PolygonPart::Center), 20.0, 5.0);
    assert_at(&after, part(PolygonPart::Corner(0)), 30.0, 5.0);
    assert_at(&after, part(PolygonPart::Corner(3)), 10.0, 5.0);
}

#[test]
fn a_polygon_picked_by_its_center_moves_whole() {
    let polygon = id(77);
    let corner = polygon_part(polygon, PolygonPart::Corner(0));
    let sketch = with(
        Sketch::default(),
        [
            point(1, 0.0, 0.0),
            SketchChange::AddPoint {
                id: corner,
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: polygon,
                polygon: SketchPolygon {
                    center: id(1),
                    sides: 6,
                    fit: PolygonFit::Inscribed,
                },
            },
        ],
    );

    let (after, _) = moved(&sketch, &[id(1)], shift(20.0, 5.0));

    assert_at(&after, id(1), 20.0, 5.0);
    assert_at(&after, corner, 30.0, 5.0);
}

#[test]
fn the_middle_point_of_a_rectangle_follows_it() {
    let sketch = with(
        rectangle(),
        [
            point(5, 30.0, 20.0),
            held(
                31,
                SketchConstraint::MidpointBetween {
                    point: id(5),
                    a: id(1),
                    b: id(3),
                },
            ),
        ],
    );

    let (after, transformed) = moved(&sketch, &SIDES, shift(1.0, 2.0));

    assert_at(&after, id(5), 31.0, 22.0);
    assert!(transformed.removed.is_empty());
}

#[test]
fn a_filleted_rectangle_moves_with_its_fillet() {
    let sketch = rectangle();
    let corner = sketch.corner_at(id(3)).expect("two lines meet there");
    let fillet = id(0xf111e7);
    let changes = fillet_changes(&sketch, fillet, &[corner], CornerSize::Radius(4.0))
        .expect("the fillet fits");
    let sketch = with(sketch, changes);

    let (after, transformed) = moved(&sketch, &SIDES, shift(5.0, 5.0));

    assert!(transformed.removed.is_empty(), "{:?}", transformed.removed);
    assert_eq!(after.fillet(fillet), sketch.fillet(fillet));
    assert_at(&after, id(3), 55.0, 35.0);
}

#[test]
fn a_mirror_copy_follows_its_moved_source() {
    let mirror = id(88);
    let sketch = with(
        rectangle(),
        [SketchChange::SetPattern {
            id: mirror,
            pattern: SketchPattern {
                sources: SIDES.to_vec(),
                kind: PatternKind::Mirror { axis: X_AXIS },
            },
        }],
    );

    let (after, _) = moved(&sketch, &SIDES, shift(0.0, 5.0));

    assert_at(&after, copy_id(mirror, id(1), 1), 10.0, -15.0);
}

#[test]
fn a_copy_leaves_the_original_and_takes_its_constraints_along() {
    let before = with(
        rectangle(),
        [
            SketchChange::SetConstruction {
                id: id(12),
                construction: true,
            },
            held(
                31,
                SketchConstraint::Distance {
                    a: ORIGIN,
                    b: id(1),
                    value: 10.0,
                    axis: DistanceAxis::Horizontal,
                },
            ),
        ],
    );
    let (after, transformed) = copied(&before, &SIDES, shift(60.0, 0.0));

    assert_eq!(after.points[..4], before.points);
    assert_eq!(after.entities[..4], before.entities);
    assert_eq!(after.constraints[..7], before.constraints);
    assert_eq!(after.entities.len(), 8);
    assert_eq!(after.constraints.len(), 13);
    assert_at(&after, copy_of(id(3)), 110.0, 30.0);
    assert_eq!(after.construction, [id(12), copy_of(id(12))]);
    assert!(transformed.removed.is_empty());
    assert!(transformed.copied.contains(&(id(25), copy_of(id(25)))));
}

#[test]
fn a_turned_copy_goes_without_horizontal_and_vertical() {
    let (after, transformed) = copied(&rectangle(), &SIDES, turn(Point2D::default(), 0.3));

    assert_eq!(transformed.removed, [id(21), id(22), id(23), id(24)]);
    assert_eq!(after.constraints.len(), 8);
}

#[test]
fn a_copied_polygon_is_a_polygon() {
    let polygon = id(77);
    let sketch = with(
        Sketch::default(),
        [
            SketchChange::AddPoint {
                id: polygon_part(polygon, PolygonPart::Corner(0)),
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: polygon,
                polygon: SketchPolygon {
                    center: ORIGIN,
                    sides: 5,
                    fit: PolygonFit::Circumscribed,
                },
            },
        ],
    );

    let (after, _) = copied(
        &sketch,
        &[polygon_part(polygon, PolygonPart::Side(0))],
        shift(50.0, 0.0),
    );

    let copy = after
        .polygon(copy_of(polygon))
        .expect("the polygon is copied");
    assert_eq!((copy.sides, copy.fit), (5, PolygonFit::Circumscribed));
    assert_at(&after, copy.center, 50.0, 0.0);
    assert_at(
        &after,
        polygon_part(copy_of(polygon), PolygonPart::Corner(0)),
        60.0,
        0.0,
    );
    assert_eq!(after.entities.len(), 12);
}

#[test]
fn a_copied_fillet_is_a_fillet_with_its_size() {
    let sketch = rectangle();
    let corner = sketch.corner_at(id(3)).expect("two lines meet there");
    let fillet = id(0xf111e7);
    let changes = fillet_changes(&sketch, fillet, &[corner], CornerSize::Radius(4.0))
        .expect("the fillet fits");
    let sketch = with(sketch, changes);
    let mut picks = SIDES.to_vec();
    picks.push(sketch.fillet(fillet).expect("it was added").corners[0].curve);

    let (after, transformed) = copied(&sketch, &picks, shift(60.0, 0.0));

    let copy = after.fillet(copy_of(fillet)).expect("the fillet is copied");
    let original = after.fillet(fillet).expect("the original stays");
    assert!(transformed.removed.is_empty());
    assert_eq!(copy.corners.len(), 1);
    assert_eq!(
        copy.corners[0].constraints.len(),
        original.corners[0].constraints.len()
    );
}

#[test]
fn projected_edges_copies_and_the_axes_take_no_move() {
    let projected = id(40);
    let [start, end, _] = projected_point_ids(projected);
    let fixed = |id, x| SketchChange::AddPoint {
        id,
        point: SketchPoint {
            pos: Point2D::new(x, 0.0),
            fixed: true,
        },
    };
    let mirror = id(88);
    let sketch = with(
        rectangle(),
        [
            fixed(start, 0.0),
            fixed(end, 9.0),
            line(40, start, end),
            SketchChange::SetPattern {
                id: mirror,
                pattern: SketchPattern {
                    sources: vec![id(11)],
                    kind: PatternKind::Mirror { axis: X_AXIS },
                },
            },
        ],
    );

    assert_eq!(sketch.takes_transform(X_AXIS), Err(PickError::Origin));
    assert_eq!(sketch.takes_transform(ORIGIN), Err(PickError::Origin));
    assert_eq!(sketch.takes_transform(projected), Err(PickError::Projected));
    assert_eq!(sketch.takes_transform(start), Err(PickError::Projected));
    assert_eq!(
        sketch.takes_transform(copy_id(mirror, id(11), 1)),
        Err(PickError::Copy)
    );
    assert_eq!(sketch.takes_transform(id(11)), Ok(()));
}

#[test]
fn the_middle_of_a_half_circle_is_the_middle_of_its_box() {
    let sketch = with(
        Sketch::default(),
        [
            point(1, 0.0, 0.0),
            point(2, 10.0, 0.0),
            point(3, -10.0, 0.0),
            arc(11, id(1), id(2), id(3)),
        ],
    );

    let middle = sketch.middle_of(&[id(11)]).expect("the arc has a middle");

    assert!(middle.distance(Point2D::new(0.0, 5.0)) < 1e-9);
    assert_eq!(sketch.middle_of(&[]), None);
}

const ROW: Uuid = id(88);
const HEXAGON: Uuid = id(77);
/// The corner of [`HEXAGON`] at (10, 0).
const CORNER: Uuid = polygon_part(HEXAGON, PolygonPart::Corner(0));

/// Hexagon [`HEXAGON`] about the origin with its first corner at (10, 0).
fn hexagon() -> Sketch {
    with(
        Sketch::default(),
        [
            SketchChange::AddPoint {
                id: CORNER,
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: HEXAGON,
                polygon: SketchPolygon {
                    center: ORIGIN,
                    sides: 6,
                    fit: PolygonFit::Circumscribed,
                },
            },
        ],
    )
}

const fn corner(k: u32) -> Uuid {
    polygon_part(HEXAGON, PolygonPart::Corner(k))
}

#[test]
fn copied_curves_on_corners_of_a_polygon_that_stays_get_points_of_their_own() {
    let small = id(78);
    let sketch = with(
        hexagon(),
        [
            point(1, 60.0, 0.0),
            line(11, corner(2), id(1)),
            line(12, corner(1), corner(4)),
            SketchChange::AddEntity {
                id: id(13),
                entity: SketchEntity::Circle {
                    center: corner(3),
                    radius: 2.0,
                },
            },
            arc(14, ORIGIN, corner(4), corner(5)),
            SketchChange::AddPoint {
                id: polygon_part(small, PolygonPart::Corner(0)),
                point: SketchPoint {
                    pos: Point2D::new(8.0, 10.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: small,
                polygon: SketchPolygon {
                    center: corner(5),
                    sides: 3,
                    fit: PolygonFit::Circumscribed,
                },
            },
        ],
    );
    let length = |a: Uuid, b: Uuid| {
        let at = |p| sketch.point_position(p).expect("the point is drawn");
        length(a, b, at(a).distance(at(b)))
    };
    let sketch = with(sketch.clone(), [held(21, length(corner(2), id(1)))]);
    let picks = [
        id(11),
        id(12),
        id(13),
        id(14),
        polygon_part(small, PolygonPart::Circle),
    ];

    let (after, transformed) = copied(&sketch, &picks, shift(40.0, 5.0));

    assert!(transformed.removed.is_empty());
    for pick in picks {
        let was = sketch.entity(pick).expect("the pick is drawn").points();
        let source = |pick| match sketch.polygon_of(pick) {
            Some((polygon, part)) => polygon_part(copy_of(polygon), part),
            None => copy_of(pick),
        };
        let now = after.entity(source(pick)).expect("it is copied").points();
        assert_eq!(was.len(), now.len());
        for (was, now) in was.into_iter().zip(now) {
            let at = sketch.point_position(was).expect("the point is drawn");
            assert_ne!(was, now);
            assert_at(&after, now, at.x + 40.0, at.y + 5.0);
        }
    }
    assert!(constraints(&after).contains(&copy_of(id(21))));
    assert_eq!(after.polygons.len(), 3);
}

#[test]
fn a_curve_copied_with_its_polygon_ends_on_the_copied_corner() {
    let sketch = with(hexagon(), [point(1, 60.0, 0.0), line(11, corner(2), id(1))]);

    let (after, _) = copied(
        &sketch,
        &[id(11), polygon_part(HEXAGON, PolygonPart::Circle)],
        shift(0.0, 40.0),
    );

    assert_eq!(
        after.entity(copy_of(id(11))),
        Some(SketchEntity::Line {
            start: polygon_part(copy_of(HEXAGON), PolygonPart::Corner(2)),
            end: copy_of(id(1)),
        })
    );
}

/// A place whose double is no finite number.
const FAR: f64 = 1.5e308;

#[test]
fn a_place_too_far_for_a_number_refuses_the_move_and_the_copy() {
    let sketch = with(Sketch::default(), [point(1, FAR, 0.0)]);

    assert_eq!(
        move_changes(&sketch, &[id(1)], shift(FAR, 0.0), &[], DIALOG),
        Err(TransformError::TooFar)
    );
    assert_eq!(
        copy_changes(&sketch, &[id(1)], shift(FAR, 0.0), DIALOG),
        Err(TransformError::TooFar)
    );
}

#[test]
fn a_shift_beyond_a_kilometer_is_refused() {
    for x in [1e6, 1e13, 1e308] {
        assert_eq!(
            move_changes(&rectangle(), &SIDES, shift(x, 0.0), &[], DIALOG),
            Err(TransformError::TooFar)
        );
        assert_eq!(
            copy_changes(&rectangle(), &SIDES, shift(x, 0.0), DIALOG),
            Err(TransformError::TooFar)
        );
    }
    assert!(move_changes(&rectangle(), &SIDES, shift(9e5, 0.0), &[], DIALOG).is_ok());
    assert!(copy_changes(&rectangle(), &SIDES, shift(9e5, 0.0), DIALOG).is_ok());
}

#[test]
fn geometry_beyond_a_kilometer_still_moves() {
    let sketch = with(Sketch::default(), [point(1, 5e6, 0.0)]);

    let (after, _) = moved(&sketch, &[id(1)], shift(10.0, 0.0));

    assert_at(&after, id(1), 5e6 + 10.0, 0.0);
}

#[test]
fn a_copy_so_far_off_that_it_loses_its_size_is_refused_like_the_move() {
    let sketch = with(rectangle(), [point(9, 1e20, 0.0)]);
    let collapsed = Err(TransformError::Collapses(Collapse::Curve(id(11))));

    assert_eq!(
        move_changes(&sketch, &SIDES, shift(1e20, 0.0), &[], DIALOG),
        collapsed
    );
    assert_eq!(
        copy_changes(&sketch, &SIDES, shift(1e20, 0.0), DIALOG),
        collapsed
    );
}

#[test]
fn a_line_without_length_copies_like_any_other() {
    let sketch = with(
        rectangle(),
        [
            point(5, 0.0, 0.0),
            point(6, 0.0, 0.0),
            line(15, id(5), id(6)),
        ],
    );

    let (after, _) = copied(&sketch, &[id(11), id(15)], shift(0.0, 50.0));

    assert!(after.entity(copy_of(id(15))).is_some());
}

const fn row(sources: Vec<Uuid>, spacing: f64) -> SketchPattern {
    SketchPattern {
        sources,
        kind: PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count: 2,
                spacing,
            },
            second: None,
        },
    }
}

const fn pattern(pattern: SketchPattern) -> SketchChange {
    SketchChange::SetPattern { id: ROW, pattern }
}

/// The copy of `source` in [`ROW`].
fn patterned(source: Uuid) -> Uuid {
    copy_id(ROW, source, 1)
}

/// How far the start and the end of arc `arc` lie from its center.
fn radii(sketch: &Sketch, arc: Uuid) -> (f64, f64) {
    let Some(SketchEntity::Arc { center, start, end }) = sketch.entity(arc) else {
        panic!("{arc} is an arc");
    };
    let at = |point| {
        sketch
            .point_position(point)
            .expect("the arc has its points")
    };
    (at(center).distance(at(start)), at(center).distance(at(end)))
}

/// Line 11 from (0, 10) to (30, 10) copied by `kind`, and arc 31 around `center` from the copy of
/// the line's end to `end`.
fn arc_on_a_copy(kind: PatternKind, center: (f64, f64), end: (f64, f64)) -> Sketch {
    with(
        Sketch::default(),
        [
            point(1, 0.0, 10.0),
            point(2, 30.0, 10.0),
            line(11, id(1), id(2)),
            pattern(SketchPattern {
                sources: vec![id(11)],
                kind,
            }),
            point(5, center.0, center.1),
            point(6, end.0, end.1),
            arc(31, id(5), patterned(id(2)), id(6)),
        ],
    )
}

#[test]
fn an_arc_on_a_copy_follows_it_round_and_leaves_the_move_as_typed() {
    let cases = [
        (row(vec![], 50.0).kind, (80.0, 20.0), (90.0, 20.0)),
        (
            PatternKind::Mirror { axis: X_AXIS },
            (30.0, 0.0),
            (40.0, 0.0),
        ),
        (
            PatternKind::Offset {
                distance: 5.0,
                right: vec![],
            },
            (30.0, 25.0),
            (40.0, 25.0),
        ),
    ];
    for (kind, center, end) in cases {
        let sketch = arc_on_a_copy(kind, center, end);
        let (before, _) = radii(&sketch, id(31));
        assert!((before - 10.0).abs() < 1e-9, "the arc starts on the copy");

        let (after, transformed) = moved(&sketch, &[id(11)], shift(0.0, 5.0));

        assert_at(&after, id(1), 0.0, 15.0);
        assert_at(&after, id(2), 30.0, 15.0);
        let (start, end) = radii(&after, id(31));
        assert!((start - end).abs() < 1e-7, "{start} and {end}");
        assert!(transformed.removed.is_empty());
    }
}

#[test]
fn an_arc_on_a_copy_of_a_copy_follows_it_round() {
    let second = id(89);
    let sketch = with(
        Sketch::default(),
        [
            point(1, 0.0, 10.0),
            point(2, 30.0, 10.0),
            line(11, id(1), id(2)),
            pattern(row(vec![id(11)], 50.0)),
            point(3, 80.0, 40.0),
            line(12, patterned(id(2)), id(3)),
            SketchChange::SetPattern {
                id: second,
                pattern: row(vec![id(12)], 100.0),
            },
            point(5, 180.0, 20.0),
            point(6, 190.0, 20.0),
            arc(31, id(5), copy_id(second, patterned(id(2)), 1), id(6)),
        ],
    );

    let (after, _) = moved(&sketch, &[id(11)], shift(0.0, 5.0));

    // The stored copy of a copy waits for the walk to place it.
    let walked = after.with_projections(&after);
    assert_at(&walked, id(2), 30.0, 15.0);
    assert_at(&walked, copy_id(second, patterned(id(2)), 1), 180.0, 15.0);
    let (start, end) = radii(&walked, id(31));
    assert!((start - end).abs() < 1e-7, "{start} and {end}");
}

#[test]
fn letting_go_of_a_corner_keeps_the_constraints_of_the_copied_curve() {
    let sketch = with(
        drawn_on_a_copy_of_a_corner(),
        [
            SketchChange::DeleteEntity { id: id(12) },
            SketchChange::DeleteConstraint { id: id(21) },
            SketchChange::DeleteConstraint { id: id(23) },
            point(9, 80.0, 40.0),
            held(
                24,
                SketchConstraint::VerticalPoints {
                    a: patterned(id(2)),
                    b: id(9),
                },
            ),
            held(
                25,
                SketchConstraint::Horizontal {
                    line: patterned(id(11)),
                },
            ),
        ],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], shift(0.0, 5.0));

    assert!(transformed.removed.is_empty());
    assert_eq!(constraints(&after), constraints(&sketch));
}

#[test]
fn an_arc_on_a_copy_that_cannot_follow_refuses_the_move() {
    let hold = |n| SketchChange::SetPointFixed {
        id: id(n),
        fixed: true,
    };
    let sketch = with(
        arc_on_a_copy(row(vec![], 50.0).kind, (80.0, 20.0), (90.0, 20.0)),
        [hold(5), hold(6)],
    );

    assert_eq!(
        move_changes(&sketch, &[id(11)], shift(0.0, 5.0), &[], DIALOG),
        Err(TransformError::ArcStays(id(31)))
    );
}

/// Line 11 from a corner of a hexagon to (30, 0), copied 50 mm along X, with line 12 drawn 20 mm up
/// from the copy's start: Distance 21 on the copy, Vertical 22 and Distance 23 on the drawn line.
fn drawn_on_a_copy_of_a_corner() -> Sketch {
    let start = patterned(CORNER);
    with(
        Sketch::default(),
        [
            point(4, 0.0, 0.0),
            SketchChange::AddPoint {
                id: CORNER,
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: HEXAGON,
                polygon: SketchPolygon {
                    center: id(4),
                    sides: 6,
                    fit: PolygonFit::Circumscribed,
                },
            },
            point(2, 30.0, 0.0),
            line(11, CORNER, id(2)),
            pattern(row(vec![id(11)], 50.0)),
            point(3, 60.0, 20.0),
            line(12, start, id(3)),
            held(21, length(start, patterned(id(2)), 20.0)),
            held(22, SketchConstraint::Vertical { line: id(12) }),
            held(23, length(start, id(3), 20.0)),
        ],
    )
}

fn drawn(sketch: &Sketch) -> Vec<Uuid> {
    let ids = sketch.entities.iter().map(|(id, _)| *id);
    ids.filter(|id| sketch.pattern_copy(*id).is_none())
        .collect()
}

fn constraints(sketch: &Sketch) -> Vec<Uuid> {
    sketch.constraints.iter().map(|(id, _)| *id).collect()
}

#[test]
fn letting_go_of_a_corner_keeps_what_hangs_on_its_copy() {
    let sketch = with(
        drawn_on_a_copy_of_a_corner(),
        [SketchChange::SetAutomatic {
            id: id(23),
            snapped: Some(patterned(CORNER)),
        }],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], shift(0.0, 5.0));

    assert_eq!(transformed.let_go, [CORNER]);
    assert_eq!(drawn(&after), drawn(&sketch));
    assert_eq!(transformed.removed, [id(23)], "it is named");
    assert_eq!(constraints(&after), [id(21), id(22)]);
    let start = patterned(copy_of(CORNER));
    assert_eq!(
        after.entity(id(12)),
        Some(SketchEntity::Line { start, end: id(3) })
    );
    assert_at(&after, start, 60.0, 5.0);
    assert_at(&after, id(3), 60.0, 20.0);
    assert_eq!(
        after.pattern(ROW).expect("the pattern stays").sources,
        [id(11)]
    );
}

#[test]
fn a_line_picked_with_the_one_it_hangs_on_a_copy_of_moves_whole() {
    let sketch = drawn_on_a_copy_of_a_corner();

    let (after, _) = moved(&sketch, &[id(11), id(12)], shift(0.0, 5.0));

    assert_eq!(drawn(&after), drawn(&sketch));
    let Some(SketchEntity::Line { start, end }) = after.entity(id(12)) else {
        panic!("line 12 stays");
    };
    assert_at(&after, start, 60.0, 5.0);
    assert_at(&after, end, 60.0, 25.0);
}

#[test]
fn letting_go_of_a_corner_carries_shapes_and_patterns_on_its_copy() {
    let second = id(89);
    let square = id(78);
    let on_square = polygon_part(square, PolygonPart::Corner(0));
    let start = patterned(CORNER);
    let sketch = with(
        drawn_on_a_copy_of_a_corner(),
        [
            // Line 12 is copied too, with line 13 on the copy of its start.
            SketchChange::SetPattern {
                id: second,
                pattern: row(vec![id(12)], 100.0),
            },
            point(7, 160.0, -20.0),
            line(13, copy_id(second, start, 1), id(7)),
            SketchChange::AddPoint {
                id: on_square,
                point: SketchPoint {
                    pos: Point2D::new(64.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: square,
                polygon: SketchPolygon {
                    center: start,
                    sides: 4,
                    fit: PolygonFit::Circumscribed,
                },
            },
        ],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], shift(0.0, 5.0));

    assert_eq!(drawn(&after), drawn(&sketch));
    assert_eq!(after.polygons.len(), 2);
    assert_eq!(after.patterns.len(), 2);
    assert_eq!(transformed.removed, [id(23)]);
    let start = patterned(copy_of(CORNER));
    assert_eq!(after.polygon(square).map(|p| p.center), Some(start));
    let Some(SketchEntity::Line { start: hung, end }) = after.entity(id(13)) else {
        panic!("line 13 stays");
    };
    assert_eq!(hung, copy_id(second, start, 1));
    assert_at(&after, hung, 160.0, 5.0);
    assert_at(&after, end, 160.0, -20.0);
}

/// A hexagon with circle 11 on its corner, copied 50 mm along X, and lines 12 and 14 drawn from the
/// center of the copy with a fillet between them.
fn fillet_on_a_copied_center(fillet: Uuid) -> Sketch {
    let center = patterned(CORNER);
    let sketch = with(
        Sketch::default(),
        [
            point(4, 0.0, 0.0),
            SketchChange::AddPoint {
                id: CORNER,
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: HEXAGON,
                polygon: SketchPolygon {
                    center: id(4),
                    sides: 6,
                    fit: PolygonFit::Circumscribed,
                },
            },
            SketchChange::AddEntity {
                id: id(11),
                entity: SketchEntity::Circle {
                    center: CORNER,
                    radius: 3.0,
                },
            },
            pattern(row(vec![id(11)], 50.0)),
            point(3, 60.0, 30.0),
            line(12, center, id(3)),
            point(8, 90.0, 0.0),
            line(14, center, id(8)),
        ],
    );
    let corner = sketch.corner_at(center).expect("two lines meet there");
    let changes = fillet_changes(&sketch, fillet, &[corner], CornerSize::Radius(2.0))
        .expect("the fillet fits");
    with(sketch, changes)
}

#[test]
fn letting_go_of_a_corner_keeps_the_fillet_at_its_copy() {
    let fillet = id(0xf111e7);
    let sketch = fillet_on_a_copied_center(fillet);

    let (after, transformed) = moved(&sketch, &[id(11)], shift(0.0, 1.0));

    assert_eq!(drawn(&after), drawn(&sketch));
    let kept: Vec<Uuid> = constraints(&after)
        .into_iter()
        .chain(transformed.removed.clone())
        .collect();
    assert_eq!(kept.len(), sketch.constraints.len(), "none goes unnamed");
    assert!(after.fillet(fillet).is_some());
}

#[test]
fn a_pattern_about_a_copied_corner_goes_on_about_the_new_copy() {
    let around = id(89);
    let sketch = with(
        drawn_on_a_copy_of_a_corner(),
        [
            point(7, 65.0, 0.0),
            SketchChange::AddEntity {
                id: id(13),
                entity: SketchEntity::Circle {
                    center: id(7),
                    radius: 1.0,
                },
            },
            SketchChange::SetPattern {
                id: around,
                pattern: SketchPattern {
                    sources: vec![id(13)],
                    kind: PatternKind::Circular {
                        center: patterned(CORNER),
                        count: 4,
                        angle: std::f64::consts::TAU,
                        spread: AngleSpread::Total,
                    },
                },
            },
        ],
    );

    let (after, _) = moved(&sketch, &[id(11)], shift(0.0, 5.0));

    let center = patterned(copy_of(CORNER));
    let kind = &after.pattern(around).expect("the pattern stays").kind;
    assert!(matches!(kind, PatternKind::Circular { center: c, .. } if *c == center));
    // A quarter turn about (60, 5).
    assert_at(&after, copy_id(around, id(7), 1), 65.0, 10.0);
}

#[test]
fn picks_that_all_stay_in_place_are_no_move() {
    let circle = with(
        Sketch::default(),
        [
            point(1, 5.0, 0.0),
            SketchChange::AddEntity {
                id: id(11),
                entity: SketchEntity::Circle {
                    center: id(1),
                    radius: 4.0,
                },
            },
        ],
    );
    let middle = Point2D::new(5.0, 0.0);
    for copy in [false, true] {
        let stays = |sketch: &Sketch, picks: &[Uuid], by| sketch.stays_under(picks, by, copy);
        assert!(stays(&circle, &[id(11)], turn(middle, 1.0)));
        assert!(!stays(&circle, &[id(11)], turn(Point2D::default(), 1.0)));
        assert!(!stays(&circle, &[id(11)], shift(1.0, 0.0)));
        assert!(!stays(
            &rectangle(),
            &SIDES,
            turn(Point2D::new(30.0, 20.0), 1.0)
        ));
        assert!(stays(&rectangle(), &SIDES, shift(0.0, 0.0)));
        assert!(!stays(&circle, &[id(11)], scale(middle, 2.0)));
        assert!(stays(&circle, &[id(1)], scale(middle, 2.0)));
    }
}

#[test]
fn a_scaled_rectangle_scales_its_dimensions_about_the_center() {
    let (after, transformed) = moved(&rectangle(), &SIDES, scale(Point2D::new(10.0, 10.0), 1.5));

    assert_at(&after, id(1), 10.0, 10.0);
    assert_at(&after, id(3), 70.0, 40.0);
    assert_eq!(length_of(&after, id(25)), Some(60.0));
    assert_eq!(length_of(&after, id(26)), Some(30.0));
    assert!(transformed.removed.is_empty());
}

#[test]
fn a_scaled_circle_scales_its_radius_and_the_dimension_of_it() {
    let sketch = with(
        Sketch::default(),
        [
            point(1, 5.0, 0.0),
            SketchChange::AddEntity {
                id: id(11),
                entity: SketchEntity::Circle {
                    center: id(1),
                    radius: 4.0,
                },
            },
            held(
                21,
                SketchConstraint::Radius {
                    entity: id(11),
                    value: 4.0,
                },
            ),
        ],
    );

    let (after, _) = moved(&sketch, &[id(11)], scale(Point2D::new(5.0, 0.0), 0.5));

    assert_eq!(length_of(&after, id(21)), Some(2.0));
    assert_eq!(
        after.entity(id(11)),
        Some(SketchEntity::Circle {
            center: id(1),
            radius: 2.0
        })
    );
}

#[test]
fn a_dimension_drawn_from_the_origin_scales_about_it() {
    let sketch = with(
        Sketch::default(),
        [
            point(2, 30.0, 0.0),
            line(11, ORIGIN, id(2)),
            held(22, length(ORIGIN, id(2), 30.0)),
        ],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], scale(Point2D::default(), 2.0));

    assert_at(&after, id(2), 60.0, 0.0);
    assert_eq!(length_of(&after, id(22)), Some(60.0));
    assert!(transformed.let_go.is_empty());
}

#[test]
fn a_scaled_side_removes_the_dimension_reaching_outside_and_keeps_its_own() {
    let (after, transformed) = moved(
        &rectangle(),
        &[id(11)],
        scale(Point2D::new(10.0, 10.0), 2.0),
    );

    assert_eq!(length_of(&after, id(25)), Some(80.0));
    assert_eq!(length_of(&after, id(26)), None, "the right side now slants");
    assert_eq!(transformed.removed, [id(22), id(26)]);
}

#[test]
fn a_dimension_following_an_expression_refuses_the_scaling_and_not_the_move() {
    let to = |transform| move_changes(&rectangle(), &SIDES, transform, &[id(26)], DIALOG);

    assert_eq!(
        to(scale(Point2D::default(), 2.0)),
        Err(TransformError::Expression(id(26)))
    );
    assert!(to(shift(5.0, 0.0)).is_ok());
}

#[test]
fn a_scaled_copy_takes_scaled_dimensions_of_its_own() {
    let (after, transformed) = copied(
        &rectangle(),
        &SIDES,
        Transform {
            shift: Point2D::new(0.0, 50.0),
            ..scale(Point2D::new(10.0, 10.0), 2.0)
        },
    );

    assert_eq!(length_of(&after, id(25)), Some(40.0));
    assert_eq!(length_of(&after, copy_of(id(25))), Some(80.0));
    assert_at(&after, copy_of(id(3)), 90.0, 100.0);
    assert!(
        !transformed
            .copied
            .iter()
            .any(|(source, _)| *source == id(25)),
        "a scaled dimension follows no expression of the original"
    );
}

#[test]
fn a_scaled_polygon_scales_the_dimension_of_its_circle() {
    let polygon = id(77);
    let circle = polygon_part(polygon, PolygonPart::Circle);
    let sketch = with(
        Sketch::default(),
        [
            point(1, 0.0, 0.0),
            SketchChange::AddPoint {
                id: polygon_part(polygon, PolygonPart::Corner(0)),
                point: SketchPoint {
                    pos: Point2D::new(10.0, 0.0),
                    fixed: false,
                },
            },
            SketchChange::SetPolygon {
                id: polygon,
                polygon: SketchPolygon {
                    center: id(1),
                    sides: 6,
                    fit: PolygonFit::Inscribed,
                },
            },
            held(
                21,
                SketchConstraint::Radius {
                    entity: circle,
                    value: 10.0,
                },
            ),
        ],
    );

    let (after, transformed) = moved(&sketch, &[circle], scale(Point2D::default(), 2.0));

    assert_at(
        &after,
        polygon_part(polygon, PolygonPart::Corner(3)),
        -20.0,
        0.0,
    );
    assert_eq!(length_of(&after, id(21)), Some(20.0));
    assert!(transformed.removed.is_empty());
}

#[test]
fn a_scaled_label_keeps_its_place_beside_the_geometry() {
    let label = DimensionPlacement {
        along: Some(4.0),
        across: -10.0,
    };
    let scaled = Some(DimensionPlacement {
        along: Some(8.0),
        across: -20.0,
    });
    let sketch = with(
        rectangle(),
        [SketchChange::PlaceDimension {
            id: id(25),
            at: label,
        }],
    );
    let twice = scale(Point2D::default(), 2.0);

    let (after, _) = moved(&sketch, &SIDES, twice);
    let (beside, _) = copied(&sketch, &SIDES, twice);

    assert_eq!(after.dimension_label(id(25)), scaled);
    assert_eq!(beside.dimension_label(id(25)), Some(label));
    assert_eq!(beside.dimension_label(copy_of(id(25))), scaled);
}

#[test]
fn a_scaled_copy_of_a_circle_has_the_scaled_radius() {
    let sketch = with(
        Sketch::default(),
        [
            point(1, 5.0, 0.0),
            SketchChange::AddEntity {
                id: id(11),
                entity: SketchEntity::Circle {
                    center: id(1),
                    radius: 4.0,
                },
            },
        ],
    );

    let (after, _) = copied(&sketch, &[id(11)], scale(Point2D::default(), 3.0));

    assert_eq!(
        after.entity(copy_of(id(11))),
        Some(SketchEntity::Circle {
            center: copy_of(id(1)),
            radius: 12.0,
        })
    );
}

#[test]
fn a_scale_leaves_the_spacing_of_a_pattern_alone() {
    let sketch = with(rectangle(), [pattern(row(SIDES.to_vec(), 100.0))]);

    let (after, _) = moved(&sketch, &SIDES, scale(Point2D::new(10.0, 10.0), 2.0));

    assert_at(&after, id(2), 90.0, 10.0);
    assert_at(&after, patterned(id(1)), 110.0, 10.0);
    assert_at(&after, patterned(id(2)), 190.0, 10.0);
}

#[test]
fn an_arc_on_a_copy_follows_a_scale_round() {
    let sketch = arc_on_a_copy(row(vec![], 50.0).kind, (80.0, 20.0), (90.0, 20.0));

    let (after, _) = moved(&sketch, &[id(11)], scale(Point2D::new(0.0, 10.0), 1.2));

    assert_at(&after, id(2), 36.0, 10.0);
    assert_at(&after, patterned(id(2)), 86.0, 10.0);
    let (start, end) = radii(&after, id(31));
    assert!((start - end).abs() < 1e-7, "{start} and {end}");
}

/// Corners 0 and 1 of the hexagon held 10 mm apart by 21, line 11 from corner 0 to (30, 0) and line
/// 12 from corner 1 to (20, 30).
fn lines_on_a_held_side() -> Sketch {
    with(
        hexagon(),
        [
            point(1, 30.0, 0.0),
            point(2, 20.0, 30.0),
            line(11, corner(0), id(1)),
            line(12, corner(1), id(2)),
            held(21, length(corner(0), corner(1), 10.0)),
        ],
    )
}

#[test]
fn a_scale_leaves_the_dimension_of_a_polygon_that_stays_alone() {
    let sketch = lines_on_a_held_side();
    let twice = scale(Point2D::new(50.0, 50.0), 2.0);

    for expressions in [&[][..], &[id(21)]] {
        let transformed = move_changes(&sketch, &[id(11), id(12)], twice, expressions, DIALOG)
            .expect("the dimension is no part of the selection");
        let after = committed(&sketch, &transformed);

        assert!(transformed.removed.is_empty());
        assert_eq!(transformed.let_go, [corner(0), corner(1)]);
        assert_eq!(
            after.constraints, sketch.constraints,
            "the side keeps its dimension"
        );
        assert_at(&after, corner(0), 10.0, 0.0);
        assert_at(&after, id(1), 10.0, -50.0);
    }
}

#[test]
fn a_scale_takes_the_length_of_a_line_off_the_corner_it_ends_on() {
    let sketch = with(
        lines_on_a_held_side(),
        [held(22, length(corner(0), id(1), 20.0))],
    );

    let (after, transformed) = moved(&sketch, &[id(11)], scale(Point2D::new(50.0, 50.0), 2.0));

    assert!(transformed.removed.is_empty());
    assert_eq!(length_of(&after, id(21)), Some(10.0));
    assert_eq!(length_of(&after, id(22)), Some(40.0));
    assert_at(&after, id(1), 10.0, -50.0);
    assert_at(&after, corner(0), 10.0, 0.0);
}

#[test]
fn a_scale_beyond_a_kilometer_is_refused() {
    let circle = with(
        Sketch::default(),
        [
            point(1, 5.0, 0.0),
            SketchChange::AddEntity {
                id: id(11),
                entity: SketchEntity::Circle {
                    center: id(1),
                    radius: 4.0,
                },
            },
        ],
    );
    let refused = Err(TransformError::TooLarge);
    for (sketch, picks) in [(&rectangle(), &SIDES[..]), (&circle, &[id(11)])] {
        // The circle scales about its own middle, so only its radius grows.
        let by = |factor| scale(Point2D::new(5.0, 0.0), factor);
        for factor in [3e5, 1e100, 1e308] {
            assert_eq!(
                move_changes(sketch, picks, by(factor), &[], DIALOG),
                refused
            );
            assert_eq!(copy_changes(sketch, picks, by(factor), DIALOG), refused);
        }
        assert!(move_changes(sketch, picks, by(1e4), &[], DIALOG).is_ok());
        assert!(copy_changes(sketch, picks, by(1e4), DIALOG).is_ok());
    }
}

#[test]
fn geometry_beyond_a_kilometer_scales_down() {
    let sketch = with(
        Sketch::default(),
        [
            point(1, 0.0, 0.0),
            point(2, 5e6, 0.0),
            line(11, id(1), id(2)),
        ],
    );

    let (after, _) = moved(&sketch, &[id(11)], scale(Point2D::default(), 0.5));

    assert_at(&after, id(2), 2.5e6, 0.0);
}

#[test]
fn a_copy_scaled_to_nothing_is_refused_like_the_move() {
    let tiny = scale(Point2D::default(), 1e-8);
    let collapsed = Err(TransformError::Collapses(Collapse::Curve(id(11))));

    assert_eq!(
        move_changes(&rectangle(), &SIDES, tiny, &[], DIALOG),
        collapsed
    );
    assert_eq!(copy_changes(&rectangle(), &SIDES, tiny, DIALOG), collapsed);
}
