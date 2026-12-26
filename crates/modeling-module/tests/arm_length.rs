//! The dimension on the other side of a spline's arm: what it holds, when it goes and what stays free without it.

use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_commit::{
    add_constraints, set_dimension_value, solve_edit, AddError, Adding, ValueError,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_freedom::Slide;
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_solve::{sketch_definition, sketch_freedom, solve_sketch};
use modeling_module::operation::sketch_spline::{back_end, SplinePoint};
use modeling_module::operation::sketch_transform::{
    copy_changes, move_changes, Transform, TransformError,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::ConstraintKind;
use sketch_solver::ConstraintState;
use std::collections::HashSet;
use uuid::Uuid;

const SPLINE: Uuid = Uuid::from_u128(0x5b);
/// The stored end of the arm at the third point.
const ARM: Uuid = Uuid::from_u128(31);
const LENGTH: Uuid = Uuid::from_u128(0xd1);

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

const fn at(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// A spline through five points, with an arm at the third that reaches 5 ahead and 4 behind.
fn wave(closed: bool) -> Sketch {
    let mut sketch = Sketch::default();
    let places = [
        (0.0, 0.0),
        (10.0, 8.0),
        (22.0, 5.0),
        (30.0, 12.0),
        (41.0, 0.0),
    ];
    let through = (1..)
        .zip(places)
        .map(|(n, (x, y))| {
            sketch.points.push((id(n), at(x, y)));
            SplinePoint::new(id(n))
        })
        .collect();
    sketch
        .entities
        .push((SPLINE, SketchEntity::Spline { through, closed }));
    sketch.points.push((ARM, at(25.0, 9.0)));
    applied(&sketch, [shaped(Some(ARM), Some(4.0))])
}

fn shaped(handle: Option<Uuid>, back: Option<f64>) -> SketchChange {
    SketchChange::SetSplineHandle {
        entity: SPLINE,
        point: id(3),
        handle,
        back,
    }
}

const fn length(value: f64) -> SketchConstraint {
    SketchConstraint::ArmLength { arm: ARM, value }
}

const fn holds(value: f64) -> SketchChange {
    SketchChange::AddConstraint {
        id: LENGTH,
        constraint: length(value),
    }
}

fn applied(sketch: &Sketch, changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    let mut sketch = sketch.clone();
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

fn anchored(sketch: &Sketch) -> Sketch {
    let mut sketch = sketch.clone();
    for (_, p) in &mut sketch.points {
        p.fixed = true;
    }
    sketch
}

fn behind(sketch: &Sketch) -> f64 {
    sketch
        .other_side(ARM)
        .expect("the arm has two sides")
        .length
}

fn stored(sketch: &Sketch) -> Option<f64> {
    sketch.spline_points(SPLINE).expect("the spline is there")[2].back
}

#[test]
fn a_used_arm_leaves_its_other_side_free_until_a_dimension_holds_it() {
    let sketch = anchored(&wave(false));
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::UnderConstrained { dof: 1 })
    );
    let definition = sketch_definition(&sketch);
    assert_eq!(definition.free_points, [back_end(ARM)]);
    assert!(!definition.defined.contains(&SPLINE));
    let freedom = sketch_freedom(&sketch);
    let [(end, Slide::Along(way))] = freedom.slides[..] else {
        panic!("one end slides one way, not {:?}", freedom.slides);
    };
    assert_eq!(end, back_end(ARM));
    assert!((way.x - 0.6).abs() < 1e-9 && (way.y - 0.8).abs() < 1e-9);
    let end = sketch.point_position(end).expect("the side ends somewhere");
    assert!(end.distance(Point2D::new(19.6, 1.8)) < 1e-9, "{end:?}");

    let held = applied(&sketch, [holds(4.0)]);
    assert_eq!(
        solve_sketch(&held, None).state,
        Some(ConstraintState::FullyConstrained)
    );
    let definition = sketch_definition(&held);
    assert!(definition.defined.contains(&SPLINE));
    assert!(definition.free_points.is_empty());
    assert!(sketch_freedom(&held).slides.is_empty());
}

#[test]
fn an_arm_that_can_turn_takes_its_other_side_along() {
    let mut sketch = anchored(&wave(false));
    let free = |sketch: &mut Sketch, free: Uuid| {
        for (_, p) in sketch.points.iter_mut().filter(|(id, _)| *id == free) {
            p.fixed = false;
        }
    };
    free(&mut sketch, ARM);
    let slide = |sketch: &Sketch, of: Uuid| {
        let freedom = sketch_freedom(sketch);
        freedom
            .slides
            .iter()
            .find(|(id, _)| *id == of)
            .map(|(_, s)| *s)
    };
    assert_eq!(slide(&sketch, back_end(ARM)), Some(Slide::Anywhere));
    // Held at its length the side only turns with the arm, which the stored end shows.
    let held = applied(&sketch, [holds(4.0)]);
    assert_eq!(slide(&held, back_end(ARM)), None);
    assert_eq!(slide(&held, ARM), Some(Slide::Anywhere));
}

#[test]
fn both_sides_at_a_free_end_are_one() {
    let mut sketch = wave(false);
    let ends = [(1, 32, at(-3.0, 4.0)), (5, 33, at(47.0, -8.0))];
    for (point, handle, place) in ends {
        sketch.points.push((id(handle), place));
        let used = SketchChange::SetSplineHandle {
            entity: SPLINE,
            point: id(point),
            handle: Some(id(handle)),
            back: Some(9.0),
        };
        sketch = applied(&sketch, [used]);
    }
    for (point, handle, _) in ends {
        assert_eq!(sketch.other_side(id(handle)), None, "{point}");
        let constraint = SketchConstraint::ArmLength {
            arm: id(handle),
            value: 5.0,
        };
        let refused = SketchChange::AddConstraint {
            id: LENGTH,
            constraint,
        };
        assert_eq!(applied(&sketch, [refused]).constraints, [], "{point}");
    }
    assert_eq!(
        solve_sketch(&anchored(&sketch), None).state,
        Some(ConstraintState::UnderConstrained { dof: 1 }),
        "only the arm in the middle has a side of its own"
    );
}

#[test]
fn a_dimension_holds_the_other_side_against_every_edit() {
    let sketch = applied(&wave(false), [holds(6.0)]);
    assert_eq!(stored(&sketch), Some(6.0));
    let pulled = applied(&sketch, [shaped(Some(ARM), Some(9.0))]);
    assert_eq!(stored(&pulled), Some(6.0), "a pull does nothing");
    let typed = applied(
        &sketch,
        [SketchChange::SetConstraintValue {
            id: LENGTH,
            value: 7.5,
        }],
    );
    assert_eq!(stored(&typed), Some(7.5));
    let turned = applied(
        &sketch,
        [SketchChange::MovePoint {
            id: ARM,
            pos: Point2D::new(22.0, 10.0),
        }],
    );
    let end = turned.other_side(ARM).expect("the arm has two sides").end;
    assert!(end.distance(Point2D::new(22.0, -1.0)) < 1e-9, "{end:?}");
    let mut computed = sketch;
    computed.set_dimension(LENGTH, 3.25);
    assert_eq!(stored(&computed), Some(3.25), "an expression sets it too");
}

#[test]
fn a_dimension_in_parentheses_shows_the_side_and_holds_it_once_it_drives() {
    let sketch = applied(
        &wave(false),
        [
            holds(4.0),
            SketchChange::SetDriven {
                id: LENGTH,
                driven: true,
            },
            shaped(Some(ARM), Some(9.0)),
        ],
    );
    assert_eq!(stored(&sketch), Some(9.0));
    assert_eq!(length(0.0).measured(&sketch), Some(length(9.0)));
    let drives = applied(
        &sketch,
        [
            SketchChange::SetConstraintValue {
                id: LENGTH,
                value: 2.5,
            },
            SketchChange::SetDriven {
                id: LENGTH,
                driven: false,
            },
        ],
    );
    assert_eq!(stored(&drives), Some(2.5));
}

#[test]
fn an_arm_stored_without_the_other_side_takes_a_dimension() {
    let sketch = applied(&wave(false), [shaped(Some(ARM), None)]);
    let shown = behind(&sketch);
    assert!(shown > 0.0);
    let measured = length(0.0).measured(&sketch).expect("it measures");
    assert_eq!(measured, length(shown));
    let held = applied(&sketch, [holds(shown)]);
    assert_eq!(stored(&held), Some(shown));
    assert_eq!(
        solve_sketch(&anchored(&held), None).state,
        Some(ConstraintState::FullyConstrained)
    );
}

#[test]
fn the_dimension_goes_with_the_side_it_measures() {
    let label = SketchChange::PlaceDimension {
        id: LENGTH,
        at: DimensionPlacement {
            along: None,
            across: 3.0,
        },
    };
    let gone = |name: &str, closed: bool, changes: Vec<SketchChange>| {
        let sketch = applied(&wave(closed), [holds(4.0), label.clone()]);
        assert_eq!(sketch.dimension_labels.len(), 1);
        let after = applied(&sketch, changes);
        assert_eq!(after.constraints, [], "{name}");
        assert_eq!(after.dimension_labels, [], "{name}");
    };
    let remove = |n: u128| SketchChange::RemoveSplinePoint {
        entity: SPLINE,
        point: id(n),
    };
    gone("given back", false, vec![shaped(None, None)]);
    gone(
        "its end deleted",
        false,
        vec![SketchChange::DeletePoint { id: ARM }],
    );
    gone(
        "its point deleted",
        false,
        vec![SketchChange::DeletePoint { id: id(3) }],
    );
    gone("its point taken out", false, vec![remove(3)]);
    gone("now the first point", false, vec![remove(1), remove(2)]);
    gone(
        "opened there",
        true,
        vec![
            remove(1),
            remove(2),
            SketchChange::SetSplineClosed {
                entity: SPLINE,
                closed: false,
            },
        ],
    );
    gone(
        "the spline deleted",
        false,
        vec![SketchChange::DeleteEntity { id: SPLINE }],
    );
}

#[test]
fn the_dimension_moves_to_the_arm_when_its_point_becomes_the_last() {
    let label = SketchChange::PlaceDimension {
        id: LENGTH,
        at: DimensionPlacement {
            along: None,
            across: 3.0,
        },
    };
    let remove = |n: u128| SketchChange::RemoveSplinePoint {
        entity: SPLINE,
        point: id(n),
    };
    let whole = |value: f64| SketchConstraint::Distance {
        a: id(3),
        b: ARM,
        value,
        axis: DistanceAxis::Aligned,
    };
    let ahead = |value: f64| SketchChange::AddConstraint {
        id: id(0xd2),
        constraint: whole(value),
    };
    let sketch = applied(&wave(false), [holds(4.0), label]);
    let near = |sketch: &Sketch| {
        let (_, behind) = sketch.arm_ends(SPLINE, 2).expect("the arm is used");
        behind
    };
    // The one ahead holds nothing of the curve any more, and beside the other it would hold the length twice.
    let equal = applied(&sketch, [holds_again(5.0), ahead(5.0)]);
    for (name, sketch, left) in [
        ("alone", sketch.clone(), (LENGTH, whole(4.0))),
        (
            "both sides",
            applied(&sketch, [ahead(5.0)]),
            (LENGTH, whole(4.0)),
        ),
        ("both as long", equal, (LENGTH, whole(5.0))),
    ] {
        let after = applied(&sketch, [remove(4), remove(5)]);
        assert_eq!(after.constraints, [left], "{name}");
        let moved = near(&after).distance(near(&sketch));
        assert!(moved < 1e-9, "{name}: the curve jumps by {moved}");
        assert_eq!(stored(&after), None, "{name}");
        // The arm is measured from its point the other way, so its value stays on the side it was.
        let there = DimensionPlacement {
            along: None,
            across: -3.0,
        };
        assert_eq!(after.dimension_labels, [(LENGTH, there)], "{name}");
    }
}

#[test]
fn an_arm_as_long_on_both_sides_is_held_once_when_its_point_becomes_the_last() {
    let mut sketch = Sketch::default();
    let places = [(0.0, 0.0), (10.0, 8.0), (20.0, 0.0), (30.0, 8.0)];
    let through = (1..)
        .zip(places)
        .map(|(n, (x, y))| {
            sketch.points.push((id(n), at(x, y)));
            SplinePoint::new(id(n))
        })
        .collect();
    let closed = false;
    let spline = SketchEntity::Spline { through, closed };
    sketch.entities.push((SPLINE, spline));
    let (ahead, behind) = sketch.arm_ends(SPLINE, 2).expect("every point has arms");
    let point = Point2D::new(20.0, 0.0);
    let length = behind.distance(point);
    assert!((ahead.distance(point) - length).abs() < 1e-12);
    // Level, as Horizontal turns it.
    sketch.points.push((ARM, at(20.0 + length, 0.0)));
    let level = SketchChange::AddConstraint {
        id: id(0xd3),
        constraint: SketchConstraint::Horizontal { line: ARM },
    };
    let sketch = applied(&sketch, [shaped(Some(ARM), Some(length)), level]);
    let mut placed = anchored(&sketch);
    for (_, p) in placed.points.iter_mut().filter(|(id, _)| *id == ARM) {
        p.fixed = false;
    }
    let ahead = SketchChange::AddConstraint {
        id: id(0xd4),
        constraint: SketchConstraint::Distance {
            a: id(3),
            b: ARM,
            value: length,
            axis: DistanceAxis::Aligned,
        },
    };
    let back = SketchChange::AddConstraint {
        id: LENGTH,
        constraint: SketchConstraint::ArmLength {
            arm: ARM,
            value: length,
        },
    };
    let defined = applied(&placed, [ahead, back]);
    assert_eq!(
        solve_sketch(&defined, None).state,
        Some(ConstraintState::FullyConstrained)
    );
    let after = applied(&defined, [SketchChange::DeletePoint { id: id(4) }]);
    assert_eq!(
        solve_sketch(&after, None).state,
        Some(ConstraintState::FullyConstrained)
    );
    let on_arm = after.constraints.iter().filter(
        |(_, c)| matches!(c, SketchConstraint::Distance { a, b, .. } if [*a, *b].contains(&ARM)),
    );
    assert_eq!(on_arm.count(), 1);
}

const fn holds_again(value: f64) -> SketchChange {
    SketchChange::SetConstraintValue { id: LENGTH, value }
}

#[test]
fn a_mirrored_spline_follows_the_dimension_and_takes_none_of_its_own() {
    let mut sketch = wave(false);
    let (mirror, axis) = (id(0x70), id(0x71));
    sketch.points.push((id(41), at(0.0, -10.0)));
    sketch.points.push((id(42), at(40.0, -10.0)));
    sketch.entities.push((
        axis,
        SketchEntity::Line {
            start: id(41),
            end: id(42),
        },
    ));
    let sketch = applied(
        &sketch,
        [
            SketchChange::SetPattern {
                id: mirror,
                pattern: SketchPattern {
                    sources: vec![SPLINE],
                    kind: PatternKind::Mirror { axis },
                    mixed_ids: false,
                },
            },
            holds(6.0),
        ],
    );
    let copy = copy_id(mirror, SPLINE, 1);
    let copied = |sketch: &Sketch| sketch.spline_points(copy).expect("it is copied")[2].back;
    assert_eq!(copied(&sketch), Some(6.0));
    let mut computed = sketch.clone();
    computed.set_dimension(LENGTH, 7.0);
    assert_eq!(copied(&computed), Some(7.0));
    let on_the_copy = SketchChange::AddConstraint {
        id: id(0xd2),
        constraint: SketchConstraint::ArmLength {
            arm: copy_id(mirror, ARM, 1),
            value: 6.0,
        },
    };
    assert_eq!(applied(&sketch, [on_the_copy]), sketch);
    let free = |sketch: &Sketch| match solve_sketch(sketch, None).state {
        Some(ConstraintState::UnderConstrained { dof }) => dof,
        state => panic!("points are free, not {state:?}"),
    };
    let without = applied(&sketch, [SketchChange::DeleteConstraint { id: LENGTH }]);
    assert_eq!(
        free(&without),
        free(&sketch) + 1,
        "the copy's side is no size of its own"
    );
}

#[test]
fn a_first_length_on_the_other_side_scales_the_sketch() {
    let sketch = wave(false);
    let added = add_constraints(
        &sketch,
        ConstraintKind::Dimension,
        vec![length(8.0)],
        None,
        true,
    )
    .expect("the sketch takes it");
    let Adding::Constrains { changes, .. } = added else {
        panic!("it is new");
    };
    let changes = solve_edit(&sketch, None, changes, true).expect("nothing collapses");
    let after = applied(&sketch, changes);
    assert_eq!(stored(&after), Some(8.0));
    let last = after.point_position(id(5)).expect("the point is there");
    assert!(last.distance(Point2D::new(82.0, 0.0)) < 1e-9, "{last:?}");
}

#[test]
fn a_first_length_elsewhere_scales_the_other_side() {
    let sketch = applied(
        &wave(false),
        [
            holds(4.0),
            SketchChange::SetDriven {
                id: LENGTH,
                driven: true,
            },
        ],
    );
    let across = SketchConstraint::Distance {
        a: id(1),
        b: id(5),
        value: 20.5,
        axis: DistanceAxis::Aligned,
    };
    let Ok(Adding::Constrains { changes, .. }) =
        add_constraints(&sketch, ConstraintKind::Dimension, vec![across], None, true)
    else {
        panic!("the sketch takes it");
    };
    let half = stored(&applied(&sketch, changes)).expect("the side is stored");
    assert!((half - 2.0).abs() < 1e-12, "{half}");
}

#[test]
fn a_second_dimension_on_one_side_is_refused_and_two_writers_see_both_named() {
    let sketch = applied(&wave(false), [holds(4.0)]);
    assert_eq!(
        add_constraints(
            &sketch,
            ConstraintKind::Dimension,
            vec![length(5.0)],
            None,
            false
        ),
        Err(AddError::Already)
    );
    let other = id(0xd2);
    let both = applied(
        &sketch,
        [SketchChange::AddConstraint {
            id: other,
            constraint: length(5.0),
        }],
    );
    let named: HashSet<Uuid> = sketch_definition(&both).conflicts.into_iter().collect();
    assert_eq!(named, HashSet::from([LENGTH, other]));
}

#[test]
fn a_saved_arm_length_reads_back_as_written() {
    let change = holds(4.25);
    let text = serde_json::to_string(&change).expect("it writes");
    assert!(text.contains(r#""ArmLength":{"arm":"#), "{text}");
    let read: SketchChange = serde_json::from_str(&text).expect("it reads");
    assert_eq!(read, change);
}

/// Every curve of the spline runs `factor` times as far from the origin in `after`.
fn assert_grown(before: &Sketch, after: &Sketch, spline: Uuid, factor: f64) {
    let curve = |sketch: &Sketch, id: Uuid| Chain::of_spline(sketch, id).expect("a curve");
    let (was, is) = (curve(before, SPLINE), curve(after, spline));
    for step in 0..=40 {
        let param = was.end() * f64::from(step) / 40.0;
        let (p, q) = (was.at(param), is.at(param));
        let gap = q.distance(Point2D::new(p.x * factor, p.y * factor));
        assert!(gap < 1e-6, "the curve is {gap} off at {param}");
    }
}

#[test]
fn a_scale_takes_the_dimension_on_the_other_side_along() {
    let sketch = applied(&wave(false), [holds(4.0)]);
    let transform = Transform {
        factor: 2.0,
        ..Transform::default()
    };
    let dialog = id(0xd1a);
    let moved = move_changes(&sketch, &[SPLINE], transform, &[], dialog).expect("it scales");
    let after = applied(&sketch, moved.changes);
    assert_eq!(after.constraints, [(LENGTH, length(8.0))]);
    assert_grown(&sketch, &after, SPLINE, 2.0);
    assert_eq!(
        move_changes(&sketch, &[SPLINE], transform, &[LENGTH], dialog),
        Err(TransformError::Expression(LENGTH))
    );

    let copied = copy_changes(&sketch, &[SPLINE], transform, dialog).expect("it copies");
    let after = applied(&sketch, copied.changes);
    assert_grown(&sketch, &after, SPLINE, 1.0);
    assert_grown(&sketch, &after, copy_id(dialog, SPLINE, 1), 2.0);
}

/// The wave with a Fix on the whole spline.
fn fixed_wave() -> Sketch {
    let fix = SketchConstraint::Fix { geometry: SPLINE };
    let sketch = wave(false);
    let added = add_constraints(&sketch, ConstraintKind::Fix, vec![fix], None, false);
    let Ok(Adding::Constrains { changes, .. }) = added else {
        panic!("the spline takes a Fix");
    };
    applied(&sketch, changes)
}

#[test]
fn a_fixed_spline_has_no_free_side() {
    let sketch = fixed_wave();
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::FullyConstrained)
    );
    let definition = sketch_definition(&sketch);
    assert_eq!(definition.free_points, [] as [Uuid; 0]);
    assert!(definition.defined.contains(&SPLINE));
    assert!(sketch_freedom(&sketch).slides.is_empty());
}

#[test]
fn a_dimension_on_an_arm_of_a_fixed_spline_takes_no_other_length() {
    let sketch = applied(&fixed_wave(), [holds(4.0)]);
    assert_eq!(
        solve_sketch(&sketch, None).status,
        sketch_solver::SolveStatus::Converged
    );
    assert_eq!(
        set_dimension_value(&sketch, LENGTH, 7.0),
        Err(ValueError::Unreachable)
    );
    assert!(set_dimension_value(&sketch, LENGTH, 4.0).is_ok());
}

#[test]
fn a_line_turns_to_a_fixed_spline_it_is_made_tangent_to() {
    let sketch = applied(
        &fixed_wave(),
        [
            SketchChange::AddPoint {
                id: id(6),
                point: at(60.0, 5.0),
            },
            SketchChange::AddEntity {
                id: id(0x11),
                entity: SketchEntity::Line {
                    start: id(5),
                    end: id(6),
                },
            },
        ],
    );
    let tangent = SketchConstraint::Tangent {
        a: SPLINE,
        b: id(0x11),
        internal: false,
    };
    let added = add_constraints(&sketch, ConstraintKind::Tangent, vec![tangent], None, false);
    let Ok(Adding::Constrains { changes, .. }) = added else {
        panic!("the two take a Tangent, not {added:?}");
    };
    let changes = solve_edit(&sketch, None, changes, true).expect("nothing collapses");
    let after = applied(&sketch, changes);
    assert_grown(&sketch, &after, SPLINE, 1.0);
    let place = |n| after.point_position(id(n)).expect("the point is there");
    let (_, behind) = after
        .arm_ends(SPLINE, 4)
        .expect("the last point has an arm");
    let (from, to) = (place(5), place(6));
    let across = (to.x - from.x) * (from.y - behind.y) - (to.y - from.y) * (from.x - behind.x);
    assert!(across.abs() < 1e-6, "the line runs on from the curve");
}

#[test]
fn a_cut_beside_an_arm_leaves_the_curve_and_frees_the_side_it_shortens() {
    // Right before the arm's point, right after it, and a piece away.
    for (x, end, stays) in [(17.0, 0.0, false), (26.0, 1.0, true), (5.0, 0.0, true)] {
        let mut sketch = applied(&wave(false), [holds(4.0)]);
        sketch.points.push((id(60), at(x, -30.0)));
        sketch.points.push((id(61), at(x, 40.0)));
        let (start, line_end) = (id(60), id(61));
        sketch.entities.push((
            id(62),
            SketchEntity::Line {
                start,
                end: line_end,
            },
        ));
        let before = Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve");
        let clicked = before.at(before.end() * end);
        let mut next = 0x900;
        let changes = trim_changes(&sketch, SPLINE, clicked, || {
            next += 1;
            id(next)
        });
        let cut = applied(&sketch, changes.expect("the line cuts the spline"));
        let kept = Chain::of_spline(&cut, SPLINE).expect("a piece is left");
        for i in 0..=200 {
            let place = kept.at(kept.end() * f64::from(i) / 200.0);
            let off = before.nearest(place).1;
            assert!(off < 1e-9, "cut at {x}: {place:?} is {off} off");
        }
        let held = cut.constraints.iter().any(|(c, _)| *c == LENGTH);
        assert_eq!(held, stays, "cut at {x}");
    }
}

#[test]
fn both_pieces_of_a_cut_fixed_spline_stay_fixed() {
    let mut sketch = applied(
        &wave(false),
        [SketchChange::AddConstraint {
            id: id(0xf1),
            constraint: SketchConstraint::Fix { geometry: SPLINE },
        }],
    );
    for (n, x) in [(60, 12.0), (70, 17.0)] {
        sketch.points.push((id(n), at(x, -30.0)));
        sketch.points.push((id(n + 1), at(x, 40.0)));
        let line = SketchEntity::Line {
            start: id(n),
            end: id(n + 1),
        };
        sketch.entities.push((id(n + 2), line));
    }
    let mut next = 0x900;
    let clicked = Point2D::new(14.0, 8.0);
    let changes = trim_changes(&sketch, SPLINE, clicked, || {
        next += 1;
        id(next)
    });
    let cut = applied(&sketch, changes.expect("the lines cut the spline"));
    let pieces: Vec<Uuid> = cut
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Spline { .. }))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(pieces.len(), 2);
    for piece in pieces {
        let fix = SketchConstraint::Fix { geometry: piece };
        assert!(cut.has_equivalent(&fix), "{piece} is free");
    }
}
