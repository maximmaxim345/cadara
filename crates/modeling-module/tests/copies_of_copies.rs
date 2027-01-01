//! Copies of copies, and polygons drawn on copies, follow their sources after every change
//! (`docs/specs/sketch-patterns.md`), and in sketches of patterns saved before that they stay
//! where that build left them until the next edit (`docs/specs/saved-format.md` section 11).

mod common;

use modeling_module::expression::Parameter;
use modeling_module::expression::{Expression, Units};
use modeling_module::number::Input;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_commit::solve_edit;
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_pattern::{
    copy_id, mixed_copy_id, AngleSpread, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::tool::parameters::ParameterTool;
use module::DataSection;
use std::collections::HashSet;
use uuid::{uuid, Uuid};

/// Row of the first line, and of what is drawn on its copy.
const FIRST: u128 = 21;
const SECOND: u128 = 22;
const HEXAGON: u128 = 77;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n << 100 | n << 20)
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

const fn row_along(direction: Uuid, spacing: f64) -> PatternKind {
    PatternKind::Linear {
        first: PatternRow {
            direction,
            count: 2,
            spacing,
        },
        second: None,
    }
}

const fn pattern(n: u128, sources: Vec<Uuid>, kind: PatternKind) -> SketchChange {
    SketchChange::SetPattern {
        id: id(n),
        pattern: SketchPattern::new(sources, kind),
    }
}

const fn row(n: u128, sources: Vec<Uuid>, spacing: f64) -> SketchChange {
    pattern(n, sources, row_along(X_AXIS, spacing))
}

const fn move_to(n: u128, x: f64, y: f64) -> SketchChange {
    SketchChange::MovePoint {
        id: id(n),
        pos: Point2D::new(x, y),
    }
}

fn applied(mut sketch: Sketch, changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

fn made(changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    applied(
        Sketch::default(),
        std::iter::once(SketchChange::SettleCopies).chain(changes),
    )
}

/// The sketch a build from before copies of copies followed made with `changes`.
fn made_before(changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    applied(Sketch::default(), changes)
}

/// What committing `change` to `sketch` records.
fn edit(sketch: &Sketch, change: SketchChange) -> Vec<SketchChange> {
    solve_edit(sketch, None, vec![change], false).expect("it solves")
}

fn edited(sketch: &Sketch, change: SketchChange) -> Sketch {
    applied(sketch.clone(), edit(sketch, change))
}

/// The farthest a point lies from where placing everything once more and again takes it, one
/// pass over the patterns in the order they were made each time, as before they settled.
fn behind(sketch: &Sketch) -> f64 {
    let mut placed = sketch.clone();
    placed.settles = false;
    for _ in 0..50 {
        let next = placed.with_projections(&placed);
        if next.points == placed.points {
            break;
        }
        placed = next;
    }
    let apart = sketch.points.iter().map(|(id, p)| {
        let to = placed.point_position(*id).expect("the same points");
        p.pos.distance(to)
    });
    apart.fold(0.0, f64::max)
}

#[track_caller]
fn assert_at(sketch: &Sketch, point: Uuid, x: f64, y: f64) {
    let at = sketch.point_position(point).expect("the point exists");
    assert!(
        at.distance(Point2D::new(x, y)) < 1e-9,
        "{at:?} is not at {x}, {y}"
    );
}

/// The copy of the end of the first line.
fn copied_end() -> Uuid {
    mixed_copy_id(id(FIRST), id(2), 1)
}

/// Its copy in the second pattern.
fn copy_of_the_copy() -> Uuid {
    mixed_copy_id(id(SECOND), copied_end(), 1)
}

/// A line with a copy 50 to its right, and a line from the end of that copy with one 100 further.
fn line_on_a_copy() -> Vec<SketchChange> {
    vec![
        point(1, 0.0, 0.0),
        point(2, 10.0, 0.0),
        line(11, id(1), id(2)),
        row(FIRST, vec![id(11)], 50.0),
        point(3, 60.0, 20.0),
        line(12, copied_end(), id(3)),
        row(SECOND, vec![id(12)], 100.0),
    ]
}

/// The same with the second pattern made before the first, for another line, and given the line
/// on the copy later.
fn earlier_pattern() -> Vec<SketchChange> {
    vec![
        point(1, 0.0, 0.0),
        point(2, 10.0, 0.0),
        line(11, id(1), id(2)),
        point(7, 0.0, 40.0),
        point(8, 5.0, 45.0),
        line(13, id(7), id(8)),
        row(SECOND, vec![id(13)], 100.0),
        row(FIRST, vec![id(11)], 50.0),
        point(3, 60.0, 20.0),
        line(12, copied_end(), id(3)),
        row(SECOND, vec![id(13), id(12)], 100.0),
    ]
}

/// Also a line mirrored across one drawn on the copy.
fn mirror_line_on_a_copy() -> Vec<SketchChange> {
    let mut changes = line_on_a_copy();
    changes.extend([
        point(7, 0.0, 40.0),
        point(8, 5.0, 45.0),
        line(13, id(7), id(8)),
        point(5, 200.0, 0.0),
        line(14, copied_end(), id(5)),
        pattern(23, vec![id(13)], PatternKind::Mirror { axis: id(14) }),
    ]);
    changes
}

/// Also a hexagon around the copy, whose sides a third pattern copies.
fn polygon_on_a_copy() -> Vec<SketchChange> {
    let mut changes = line_on_a_copy();
    changes.extend(hexagon_around(copied_end(), 70.0, 0.0));
    let sides = made(changes.clone()).polygon_curves(id(HEXAGON));
    changes.push(row(24, sides, 300.0));
    changes
}

fn cases() -> [(&'static str, Vec<SketchChange>); 4] {
    [
        ("a line on a copy", line_on_a_copy()),
        ("copied by an earlier pattern", earlier_pattern()),
        ("a mirror line on a copy", mirror_line_on_a_copy()),
        ("a polygon on a copy", polygon_on_a_copy()),
    ]
}

#[test]
fn copies_of_copies_follow_a_moved_point() {
    for (case, changes) in cases() {
        let sketch = made(changes);
        assert_at(&sketch, copy_of_the_copy(), 160.0, 0.0);
        let moved = applied(sketch, [move_to(2, 10.0, 8.0)]);
        assert_at(&moved, copied_end(), 60.0, 8.0);
        assert_at(&moved, copy_of_the_copy(), 160.0, 8.0);
        assert!(behind(&moved) < 1e-9, "{case}: {}", behind(&moved));
    }
    let hexagon = applied(made(polygon_on_a_copy()), [move_to(2, 10.0, 8.0)]);
    let opposite = polygon_part(id(HEXAGON), PolygonPart::Corner(3));
    assert_at(&hexagon, opposite, 50.0, 16.0);
    assert_at(&hexagon, mixed_copy_id(id(24), opposite, 1), 350.0, 16.0);
}

#[test]
fn copies_of_copies_follow_a_pattern_that_changes() {
    for (case, changes) in cases() {
        let sketch = made(changes);
        let wider = applied(sketch, [row(FIRST, vec![id(11)], 55.0)]);
        assert_at(&wider, copy_of_the_copy(), 165.0, 0.0);
        assert!(behind(&wider) < 1e-9, "{case}: {}", behind(&wider));
    }
}

const fn length(value: f64) -> SketchChange {
    SketchChange::AddConstraint {
        id: id(41),
        constraint: SketchConstraint::Distance {
            a: id(1),
            b: id(2),
            value,
            axis: DistanceAxis::Aligned,
        },
    }
}

#[test]
fn copies_of_copies_follow_a_solve() {
    for (case, changes) in cases() {
        let sketch = made(changes);
        let changes = solve_edit(&sketch, None, vec![length(14.0)], false).expect("it solves");
        let solved = applied(sketch, changes);
        let end = solved.point_position(id(2)).expect("drawn");
        let start = solved.point_position(id(1)).expect("drawn");
        assert!((start.distance(end) - 14.0).abs() < 1e-6, "{case}");
        assert_at(&solved, copy_of_the_copy(), end.x + 150.0, end.y);
        assert!(behind(&solved) < 1e-9, "{case}: {}", behind(&solved));
    }
}

/// A dimension on a copy of a copy drives the line at the start of the chain.
#[test]
fn a_dimension_on_a_copy_of_a_copy_moves_the_source() {
    for (case, changes) in cases() {
        let sketch = made(changes);
        let height = SketchChange::AddConstraint {
            id: id(41),
            constraint: SketchConstraint::Distance {
                a: ORIGIN,
                b: copy_of_the_copy(),
                value: 6.0,
                axis: DistanceAxis::Vertical,
            },
        };
        let changes = solve_edit(&sketch, None, vec![height], false).expect("it solves");
        let solved = applied(sketch, changes);
        let end = solved.point_position(id(2)).expect("drawn");
        assert!((end.y.abs() - 6.0).abs() < 1e-6, "{case}: {end:?}");
        assert!(behind(&solved) < 1e-9, "{case}: {}", behind(&solved));
    }
}

#[test]
fn a_sketch_saved_before_reads_and_writes_back_without_the_flag() {
    let new = serde_json::to_value(made(line_on_a_copy())).expect("it serializes");
    assert_eq!(new["settles"], true);
    let old = serde_json::to_value(made_before(line_on_a_copy())).expect("it serializes");
    assert_eq!(old.get("settles"), None);
    let read: Sketch = serde_json::from_value(old.clone()).expect("it reads");
    assert!(!read.settles);
    assert_eq!(serde_json::to_value(&read).expect("it serializes"), old);
}

#[test]
fn deleting_every_pattern_keeps_the_flag() {
    let patterns = [FIRST, SECOND].map(|n| SketchChange::DeletePattern { id: id(n) });
    let sketch = applied(made(line_on_a_copy()), patterns);
    assert!(sketch.patterns.is_empty());
    assert!(sketch.settles);
}

#[test]
fn copies_of_copies_saved_before_stay_where_they_were_left() {
    let sketch = made_before(line_on_a_copy());
    let moved = applied(sketch, [move_to(2, 10.0, 8.0)]);
    assert_at(&moved, copied_end(), 60.0, 8.0);
    assert_at(&moved, copy_of_the_copy(), 160.0, 0.0);
    // The next change of the curves places each pattern once, in the order they were made.
    let dashed = SketchChange::SetConstruction {
        id: id(12),
        construction: true,
    };
    let next = applied(moved, [dashed]);
    assert_at(&next, copy_of_the_copy(), 160.0, 8.0);

    // There the copy of the line comes before the line follows.
    let sketch = made_before(earlier_pattern());
    let wider = applied(sketch, [row(FIRST, vec![id(11)], 55.0)]);
    assert_at(&wider, copied_end(), 65.0, 0.0);
    assert_at(&wider, copy_of_the_copy(), 160.0, 0.0);
}

/// How many of `changes` let the copies of a sketch follow.
fn settling(changes: &[SketchChange]) -> usize {
    let settles = |change: &&SketchChange| matches!(change, SketchChange::SettleCopies);
    changes.iter().filter(settles).count()
}

#[test]
fn an_edit_of_a_sketch_saved_before_brings_its_copies_along() {
    for (case, changes) in cases() {
        let old = made_before(changes);
        let changes = edit(&old, move_to(2, 10.0, 8.0));
        assert_eq!(settling(&changes), 1, "{case}");
        let edited = applied(old.clone(), changes);
        assert_at(&edited, copy_of_the_copy(), 160.0, 8.0);
        assert!(behind(&edited) < 1e-9, "{case}: {}", behind(&edited));
        let ids = |sketch: &Sketch| -> Vec<Uuid> {
            let points = sketch.points.iter().map(|(id, _)| *id);
            points
                .chain(sketch.entities.iter().map(|(id, _)| *id))
                .collect()
        };
        assert_eq!(ids(&edited), ids(&old), "{case}");
        // Once is enough.
        let changes = edit(&edited, move_to(2, 10.0, 3.0));
        assert_eq!(settling(&changes), 0, "{case}");
        let again = applied(edited, changes);
        assert!(behind(&again) < 1e-9, "{case}: {}", behind(&again));
    }
}

#[test]
fn an_edit_that_leaves_no_copy_behind_adds_nothing() {
    // Copies of drawn lines only.
    let plain = made_before([
        point(1, 0.0, 0.0),
        point(2, 10.0, 0.0),
        line(11, id(1), id(2)),
        row(FIRST, vec![id(11)], 50.0),
    ]);
    assert_eq!(settling(&edit(&plain, move_to(2, 10.0, 8.0))), 0);
    let wider = row(FIRST, vec![id(11)], 55.0);
    assert_eq!(settling(&edit(&plain, wider)), 0);
    // A point nothing is copied from.
    let old = made_before(line_on_a_copy());
    assert_eq!(settling(&edit(&old, point(9, 0.0, -50.0))), 0);
}

/// The first pattern of a new sketch does not need the flag, the first one on its copies does.
#[test]
fn a_new_pattern_of_copies_brings_the_flag() {
    let mut sketch = Sketch::default();
    let mut brought = vec![];
    for change in line_on_a_copy() {
        let changes = edit(&sketch, change);
        brought.push(settling(&changes));
        sketch = applied(sketch, changes);
    }
    // The line on the copy and the row of it come last.
    assert_eq!(brought, [0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(sketch, made(line_on_a_copy()));
}

/// The old placing looks for copies of the point that moved, which the later corners of a polygon
/// are not.
#[test]
fn an_edit_of_a_polygon_brings_what_is_measured_from_its_later_corners() {
    let corner = |k| polygon_part(id(HEXAGON), PolygonPart::Corner(k));
    let mut hexagon = vec![point(1, 0.0, 0.0)];
    hexagon.extend(hexagon_around(id(1), 10.0, 0.0));
    let side = polygon_part(id(HEXAGON), PolygonPart::Side(2));
    let mirrored = [
        point(2, 20.0, 5.0),
        point(3, 30.0, 9.0),
        line(11, id(2), id(3)),
        pattern(FIRST, vec![id(11)], PatternKind::Mirror { axis: side }),
    ];
    let between = [
        line(11, corner(2), corner(4)),
        row(FIRST, vec![id(11)], 50.0),
    ];
    for (case, changes) in [
        ("a mirror line on side 2", mirrored.to_vec()),
        ("a line from corner 2 to 4", between.to_vec()),
    ] {
        let old = made_before(hexagon.iter().cloned().chain(changes));
        let center = [
            move_to(1, 0.0, 7.0),
            SketchChange::MovePoint {
                id: corner(0),
                pos: Point2D::new(10.0, 7.0),
            },
        ];
        let left = applied(old.clone(), center.clone());
        assert!(behind(&left) > 1.0, "{case} was not left behind before");
        let changes = solve_edit(&old, None, center.to_vec(), false).expect("it solves");
        assert_eq!(settling(&changes), 1, "{case}");
        let edited = applied(old, changes);
        assert!(behind(&edited) < 1e-9, "{case}: {}", behind(&edited));
    }
}

/// Two windows of one project that edited an old sketch apart from each other, and whose changes
/// are joined.
#[test]
fn letting_copies_follow_keeps_what_another_window_set() {
    let old = made_before(line_on_a_copy());
    let dragged = edit(&old, move_to(2, 10.0, 8.0));
    assert_eq!(settling(&dragged), 1);

    let mut more = old.patterns[0].1.clone();
    let PatternKind::Linear { first, .. } = &mut more.kind else {
        unreachable!("a row");
    };
    first.count = 5;
    let fourth = mixed_copy_id(id(FIRST), id(2), 4);
    let more = [
        SketchChange::SetPattern {
            id: id(FIRST),
            pattern: more,
        },
        point(4, 220.0, 40.0),
        line(15, fourth, id(4)),
    ];
    let joined = applied(applied(old.clone(), more), dragged.clone());
    let PatternKind::Linear { first, .. } = &joined.patterns[0].1.kind else {
        unreachable!("a row");
    };
    assert_eq!(first.count, 5);
    assert!(
        joined.entity(id(15)).is_some(),
        "the line on copy 4 is gone"
    );
    assert_at(&joined, fourth, 210.0, 8.0);
    assert_at(&joined, copy_of_the_copy(), 160.0, 8.0);

    let without = applied(old, [SketchChange::DeletePattern { id: id(FIRST) }]);
    let joined = applied(without, dragged);
    assert!(joined.pattern(id(FIRST)).is_none());
}

#[test]
fn a_new_pattern_brings_the_older_copies_of_its_sketch_along() {
    let old = made_before(earlier_pattern());
    let left = applied(old, [move_to(2, 10.0, 8.0)]);
    assert_at(&left, copy_of_the_copy(), 160.0, 0.0);
    let with_new = edited(&left, row(25, vec![id(13)], 30.0));
    assert_at(&with_new, copy_of_the_copy(), 160.0, 8.0);
    assert!(behind(&with_new) < 1e-9);
}

/// A part of one sketch with the length of its first line bound to `long`.
fn bound_length(sketch: Sketch) -> PersistentData {
    bound(sketch, 10.0)
}

/// The same for a first line of length `value`.
fn bound(mut sketch: Sketch, value: f64) -> PersistentData {
    let step = id(900);
    let mut data = PersistentData::default();
    sketch.apply_change(length(value));
    for tx in [
        ModelingTransaction::Create(Create {
            id: step,
            before: None,
            name: "Sketch 1".into(),
            operation: ModelingOperation::Sketch(sketch),
            part_number: None,
            folder: None,
            joins_touching: true,
        }),
        ModelingTransaction::SetParameter(Parameter::new("long", value.to_string())),
        ModelingTransaction::SetExpression {
            step_id: step,
            input: Input::Dimension(id(41)),
            expression: Some(Expression::new("long", Units::default())),
            settled: None,
        },
    ] {
        data.apply(tx);
    }
    data
}

fn sketch_of(data: &PersistentData) -> &Sketch {
    let ModelingOperation::Sketch(sketch) = &data.steps()[0].operation else {
        unreachable!("the only step is a sketch");
    };
    sketch
}

/// Deleting the parameter solves the sketch where it is stored.
#[test]
fn copies_of_copies_follow_a_deleted_parameter() {
    for (case, changes) in cases() {
        for old in [false, true] {
            let mut data = bound_length(if old {
                made_before(changes.clone())
            } else {
                made(changes.clone())
            });
            let deleted = data.settled(vec![ModelingTransaction::DeleteParameter {
                name: "long".into(),
                value: Some("17".into()),
                settled: None,
            }]);
            assert_eq!(deleted.len(), 1 + usize::from(old), "{case}");
            for tx in deleted {
                data.apply(tx);
            }
            let sketch = sketch_of(&data);
            let end = sketch.point_position(id(2)).expect("drawn");
            assert_at(sketch, copy_of_the_copy(), end.x + 150.0, end.y);
            assert!(behind(sketch) < 1e-9, "{case}: {}", behind(sketch));
        }
    }
}

/// A number field creates a parameter through the same tool.
#[test]
fn a_parameter_created_again_lets_the_copies_of_an_old_sketch_follow() {
    let mut data = bound_length(made_before(line_on_a_copy()));
    data.apply(ModelingTransaction::DeleteParameter {
        name: "long".into(),
        value: None,
        settled: None,
    });
    let created = ParameterTool::new(&data, &[], None)
        .save(Some(Parameter::new("long", "17 mm")), None)
        .expect("the name is free")
        .into_persistent();
    assert_eq!(created.len(), 2);
    for tx in created {
        data.apply(tx);
    }
    assert!(sketch_of(&data).settles);
}

/// The sketch stays as it is stored and the walk solves it, so the change comes with it.
#[test]
fn changing_a_parameter_lets_the_copies_of_an_old_sketch_follow() {
    let set = |name, value| {
        vec![ModelingTransaction::SetParameter(Parameter::new(
            name, value,
        ))]
    };
    let long = |value| set("long", value);
    let old = bound_length(made_before(line_on_a_copy()));
    let changes = old.settled(long("17"));
    assert_eq!(changes.len(), 2);
    let mut data = old.clone();
    for tx in changes {
        data.apply(tx);
    }
    assert!(sketch_of(&data).settles);
    assert_eq!(data.settled(long("18")).len(), 1);
    // Neither does one the sketch does not read, the same value again or one in a sketch that follows.
    assert_eq!(old.settled(set("other", "3")).len(), 1);
    assert_eq!(old.settled(long("10")).len(), 1);
    let new = bound_length(made(line_on_a_copy()));
    assert_eq!(new.settled(long("17")).len(), 1);

    let mut through = old;
    for tx in [set("base", "5"), set("long", "base * 2")].concat() {
        through.apply(tx);
    }
    assert_eq!(through.settled(set("base", "6")).len(), 2);
}

/// An inline part reads the parameters of the assembly around it that it has none of its own for.
#[test]
fn a_parameter_of_the_assembly_lets_the_copies_of_an_old_sketch_follow() {
    let names = |names: &[&str]| -> Vec<String> { names.iter().map(ToString::to_string).collect() };
    let hidden = bound_length(made_before(line_on_a_copy()));
    assert_eq!(hidden.settled_for_outer(&names(&["long"])), []);
    let mut old = hidden;
    old.apply(ModelingTransaction::DeleteParameter {
        name: "long".into(),
        value: None,
        settled: None,
    });
    assert_eq!(old.settled_for_outer(&names(&["other"])), []);
    let changes = old.settled_for_outer(&names(&["other", "long"]));
    assert_eq!(changes.len(), 1);
    for tx in changes {
        old.apply(tx);
    }
    assert!(sketch_of(&old).settles);
    assert_eq!(old.settled_for_outer(&names(&["long"])), []);
}

/// A line with copies 50 apart, and one from the first copy of its end that the same row copies
/// too, so some copies are copies of others in one pattern.
fn row_of_a_line_on_its_own_copy() -> Vec<SketchChange> {
    let three = |sources| {
        let mut kind = row_along(X_AXIS, 50.0);
        if let PatternKind::Linear { first, .. } = &mut kind {
            first.count = 3;
        }
        pattern(FIRST, sources, kind)
    };
    vec![
        point(1, 0.0, 0.0),
        point(2, 10.0, 0.0),
        line(11, id(1), id(2)),
        three(vec![id(11)]),
        point(3, 60.0, 20.0),
        line(12, copied_end(), id(3)),
        three(vec![id(12), id(11)]),
    ]
}

#[test]
fn a_row_of_a_line_on_its_own_copy_follows() {
    let sketch = made(row_of_a_line_on_its_own_copy());
    let copies = |n| mixed_copy_id(id(FIRST), copied_end(), n);
    let moved = applied(sketch.clone(), [move_to(2, 10.0, 8.0)]);
    assert_at(&moved, copies(1), 110.0, 8.0);
    assert_at(&moved, copies(2), 160.0, 8.0);
    assert_eq!(built(&moved), moved);
    // The solver reaches them too, so a dimension on one moves the source.
    let height = SketchChange::AddConstraint {
        id: id(41),
        constraint: SketchConstraint::Distance {
            a: ORIGIN,
            b: copies(2),
            value: 6.0,
            axis: DistanceAxis::Vertical,
        },
    };
    let solved = edited(&sketch, height);
    let end = solved.point_position(id(2)).expect("drawn");
    assert!((end.y.abs() - 6.0).abs() < 1e-6, "{end:?}");
    assert_at(&solved, copies(2), end.x + 150.0, end.y);
}

/// What the walk makes of `sketch`.
fn built(sketch: &Sketch) -> Sketch {
    let mut data = PersistentData::default();
    data.apply(ModelingTransaction::Create(Create {
        id: id(900),
        before: None,
        name: "Sketch 1".into(),
        operation: ModelingOperation::Sketch(sketch.clone()),
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
    data.build().sketches[0].1.clone()
}

/// A hexagon around `center` with its first corner at `x`, `y`.
fn hexagon_around(center: Uuid, x: f64, y: f64) -> [SketchChange; 2] {
    [
        SketchChange::AddPoint {
            id: polygon_part(id(HEXAGON), PolygonPart::Corner(0)),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        },
        SketchChange::SetPolygon {
            id: id(HEXAGON),
            polygon: SketchPolygon {
                center,
                sides: 6,
                fit: PolygonFit::Inscribed,
            },
        },
    ]
}

/// Patterns that are measured from their own copies, which the dialog refuses and projects may hold.
fn circles() -> [(&'static str, Vec<SketchChange>); 4] {
    let drawn = [
        point(1, 0.0, 0.0),
        point(2, 10.0, 0.0),
        line(11, id(1), id(2)),
    ];
    let mirror = |axis| pattern(FIRST, vec![id(11)], PatternKind::Mirror { axis });
    let row_of = |gap: f64, spacing| {
        let mut changes = drawn.to_vec();
        changes.extend([
            row(FIRST, vec![id(11)], spacing),
            point(5, 10.0 - gap, 0.0),
            line(14, id(5), copied_end()),
            pattern(FIRST, vec![id(11)], row_along(id(14), spacing)),
        ]);
        changes
    };
    let mut across = drawn.to_vec();
    across.extend([
        mirror(Y_AXIS),
        point(5, 3.0, -30.0),
        line(14, id(5), copied_end()),
        mirror(id(14)),
    ]);
    let mut side = drawn.to_vec();
    side.push(mirror(Y_AXIS));
    side.extend(hexagon_around(copied_end(), -4.0, 2.0));
    side.push(mirror(polygon_part(id(HEXAGON), PolygonPart::Side(2))));
    [
        ("a row along its copy", row_of(10.0, 50.0)),
        ("a wide row along its copy", row_of(5.0, 200.0)),
        ("a mirror line to its copy", across),
        ("a side of a hexagon on its copy", side),
    ]
}

#[test]
fn what_is_placed_from_itself_is_built_where_it_is_stored() {
    for (case, changes) in circles() {
        let sketch = made(changes.clone());
        assert_eq!(built(&sketch), sketch, "{case}");
        let mut moved = edited(&sketch, move_to(2, 10.0, 5.0));
        assert_ne!(
            moved.point_position(copied_end()),
            sketch.point_position(copied_end()),
            "{case}"
        );
        assert_eq!(built(&moved), moved, "{case}");
        let before = moved.clone();
        for n in 0..10 {
            let (a, b) = (700 + 3 * n, 701 + 3 * n);
            let y = -100.0 - 10.0 * f64::from(u8::try_from(n).expect("small"));
            let mut edits = vec![
                point(a, 0.0, y),
                point(b, 20.0, y),
                line(b + 1, id(a), id(b)),
            ];
            edits.push(match n % 3 {
                0 => SketchChange::SetConstruction {
                    id: id(b + 1),
                    construction: true,
                },
                1 => row(800 + n, vec![id(b + 1)], 30.0),
                _ => move_to(a, 1.0, y),
            });
            let changes = solve_edit(&moved, None, edits, false).expect("it solves");
            moved = applied(moved, changes);
        }
        for (id, point) in &before.points {
            assert_eq!(moved.point_position(*id), Some(point.pos), "{case}");
        }
        assert_eq!(built(&moved), moved, "{case}");
        assert_eq!(made(changes), sketch, "{case}: the same again");
    }
}

/// The value of parameter `long` set, as the app records it.
fn with_long(data: &PersistentData, value: &str) -> PersistentData {
    let mut data = data.clone();
    for tx in data.settled(vec![ModelingTransaction::SetParameter(Parameter::new(
        "long", value,
    ))]) {
        data.apply(tx);
    }
    data
}

fn built_sketch(data: &PersistentData) -> Sketch {
    let built = data.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.sketches[0].1.clone()
}

/// `stored` with every drawn point where `solved` has it, and what is placed from itself placed
/// once from there.
fn placed_once(stored: &Sketch, solved: &Sketch) -> Sketch {
    let mut sketch = stored.clone();
    let end = solved.point_position(id(2)).expect("drawn");
    let start = solved.point_position(id(1)).expect("drawn");
    let at = sketch.points.iter_mut().find(|(i, _)| *i == id(1));
    at.expect("drawn").1.pos = start;
    sketch.apply_change(move_to(2, end.x, end.y));
    sketch
}

/// The walk solves for a parameter the stored sketch does not follow until its next edit, so it
/// places a circle itself, once from where the sketch stores it.
#[test]
fn what_is_placed_from_itself_follows_a_parameter() {
    for (case, changes) in circles() {
        for old in [false, true] {
            let sketch = if old {
                made_before(changes.clone())
            } else {
                made(changes.clone())
            };
            let bound = bound_length(sketch);
            let wider = with_long(&bound, "14");
            assert!(sketch_of(&wider).settles, "{case}");
            let built = built_sketch(&wider);
            let (from, to) = (id(1), id(2));
            let [from, to] = [from, to].map(|p| built.point_position(p).expect("drawn"));
            assert!((from.distance(to) - 14.0).abs() < 1e-6, "{case}");
            let want = placed_once(sketch_of(&wider), &built);
            assert_ne!(
                want.point_position(copied_end()),
                sketch_of(&wider).point_position(copied_end()),
                "{case}"
            );
            for (id, point) in &want.points {
                let at = built.point_position(*id).expect("the same points");
                assert!(at.distance(point.pos) < 1e-6, "{case}: {at:?} {point:?}");
            }
            // It starts from the stored sketch each time, so builds don't add up.
            assert_eq!(built_sketch(&wider), built, "{case}");
            assert_eq!(built_sketch(&with_long(&wider, "14.0")), built, "{case}");
            if !old {
                let back = built_sketch(&with_long(&wider, "10"));
                for (id, point) in &sketch_of(&bound).points {
                    let at = back.point_position(*id).expect("the same points");
                    assert!(at.distance(point.pos) < 1e-6, "{case}: {at:?} {point:?}");
                }
            }
        }
    }
}

const BASE: u128 = 14;

/// A rectangle from the origin, 20 wide as `long` says, and a row of it 50 along a line under it
/// that runs on past the copy.
fn row_along_its_base() -> Vec<SketchChange> {
    let mut changes = vec![
        point(1, 0.0, 0.0),
        point(2, 20.0, 0.0),
        point(3, 20.0, 10.0),
        point(4, 0.0, 10.0),
        line(11, id(1), id(2)),
        line(12, id(2), id(3)),
        line(13, id(3), id(4)),
        line(15, id(4), id(1)),
        point(5, -20.0, 0.0),
        point(6, 100.0, 0.0),
        line(BASE, id(5), id(6)),
    ];
    let holds = [
        SketchConstraint::Coincident {
            a: ORIGIN,
            b: id(1),
        },
        SketchConstraint::Horizontal { line: id(11) },
        SketchConstraint::Vertical { line: id(12) },
        SketchConstraint::Horizontal { line: id(13) },
        SketchConstraint::Vertical { line: id(15) },
        SketchConstraint::Horizontal { line: id(BASE) },
        SketchConstraint::PointOnEntity {
            point: ORIGIN,
            entity: id(BASE),
        },
    ];
    changes.extend(
        (60..)
            .zip(holds)
            .map(|(n, constraint)| SketchChange::AddConstraint {
                id: id(n),
                constraint,
            }),
    );
    let sides = vec![id(11), id(12), id(13), id(15)];
    changes.push(pattern(FIRST, sides, row_along(id(BASE), 50.0)));
    changes
}

fn trimmed_at(sketch: &Sketch, entity: Uuid, x: f64, y: f64) -> Sketch {
    let mut n = 2000;
    let ids = || {
        n += 1;
        id(n)
    };
    let changes = trim_changes(sketch, entity, Point2D::new(x, y), ids).expect("it trims");
    let changes = solve_edit(sketch, None, changes, false).expect("it solves");
    applied(sketch.clone(), changes)
}

/// The cut lies on a corner of the pattern's own copy, which the line must not end on.
#[test]
fn a_trimmed_direction_does_not_end_on_the_copies_it_places() {
    let sketch = made(row_along_its_base());
    let trimmed = trimmed_at(&sketch, id(BASE), 90.0, 0.0);
    let Some(SketchEntity::Line { end, .. }) = trimmed.entity(id(BASE)) else {
        panic!("the line stays");
    };
    assert_at(&trimmed, end, 70.0, 0.0);
    assert!(!trimmed.follows_copies_of(id(BASE), id(FIRST)));
    let held = |(_, c): &(Uuid, SketchConstraint)| matches!(c, SketchConstraint::PointOnEntity { point, .. } if *point == end);
    assert!(trimmed.constraints.iter().any(held), "held on what cut it");

    let wider = built_sketch(&with_long(&bound(trimmed, 20.0), "25"));
    for (corner, x) in [(id(2), 25.0), (copied_end(), 75.0)] {
        let at = wider.point_position(corner).expect("it exists");
        assert!(at.distance(Point2D::new(x, 0.0)) < 1e-6, "{at:?}");
    }
}

/// A line that no pattern is measured from still takes the corner it is cut at.
#[test]
fn a_trimmed_line_ends_on_a_copy_it_does_not_place() {
    let mut changes = row_along_its_base();
    changes.extend([
        point(7, 65.0, -10.0),
        point(8, 75.0, 10.0),
        line(16, id(7), id(8)),
    ]);
    let sketch = made(changes);
    let trimmed = trimmed_at(&sketch, id(16), 74.0, 8.0);
    let Some(SketchEntity::Line { end, .. }) = trimmed.entity(id(16)) else {
        panic!("the line stays");
    };
    assert_eq!(end, copied_end());
}

/// The first edit lets the copies of an old sketch follow before what it asks for, so what is
/// placed from itself stays while the edit does not reach it.
#[test]
fn the_first_edit_of_an_old_sketch_keeps_what_is_placed_from_itself() {
    for (case, changes) in circles() {
        let old = made_before(changes);
        let changes = vec![
            point(9, 0.0, -50.0),
            point(10, 20.0, -50.0),
            line(19, id(9), id(10)),
        ];
        let changes = solve_edit(&old, None, changes, false).expect("it solves");
        assert_eq!(settling(&changes), 1, "{case}");
        let first = applied(old.clone(), changes);
        for (id, point) in &old.points {
            assert_eq!(first.point_position(*id), Some(point.pos), "{case}");
        }
        assert_eq!(built(&first), first, "{case}");
    }
}

#[test]
fn a_pattern_can_only_be_measured_from_what_does_not_follow_its_copies() {
    let mut changes = polygon_on_a_copy();
    changes.push(point(5, 200.0, 0.0));
    changes.push(line(14, copy_of_the_copy(), id(5)));
    changes.push(point(6, 210.0, 0.0));
    changes.push(line(15, id(5), id(6)));
    let sketch = made(changes);
    let side = polygon_part(id(HEXAGON), PolygonPart::Side(3));
    let corner = polygon_part(id(HEXAGON), PolygonPart::Corner(3));
    let first = polygon_part(id(HEXAGON), PolygonPart::Corner(0));
    for (what, reference, follows) in [
        ("its copy", copied_end(), [true, false]),
        ("a line on its copy", id(12), [true, false]),
        ("a side on its copy", side, [true, false]),
        ("a corner on its copy", corner, [true, false]),
        ("the corner a polygon is dragged by", first, [false, false]),
        ("a line on a copy of its copy", id(14), [true, true]),
        ("a drawn line", id(15), [false, false]),
        ("its source", id(11), [false, false]),
        ("an axis", X_AXIS, [false, false]),
    ] {
        for (pattern, follows) in [FIRST, SECOND].into_iter().zip(follows) {
            assert_eq!(
                sketch.follows_copies_of(reference, id(pattern)),
                follows,
                "{what} for pattern {pattern}"
            );
        }
    }
}

/// The ids of points and curves do not change with the build or the platform, since picks hold them.
#[test]
fn copies_keep_the_ids_they_were_saved_with() {
    let pattern = uuid!("0c0f5b0e-8f0a-4a3b-9d5e-2f7a6b1c3d4e");
    let source = uuid!("51a964c2-7be0-4d18-8a37-e09c15f2b7d6");
    assert_eq!(
        copy_id(pattern, source, 3),
        uuid!("ba5648e0-646c-05c6-69b8-be824fe146a4")
    );
    assert_eq!(
        mixed_copy_id(pattern, source, 3),
        uuid!("2866f8ae-453a-3f1d-aada-813b445d7d85")
    );
}

/// Lines between copied corners of a hexagon with corner 0 at the right, and `count` of each in a row.
fn lines_between_copied_corners(count: u32, mixed_ids: bool) -> Sketch {
    let with_ids = |n, sources, count, spacing| {
        let mut pattern = SketchPattern::new(
            sources,
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count,
                    spacing,
                },
                second: None,
            },
        );
        pattern.mixed_ids = mixed_ids;
        SketchChange::SetPattern { id: id(n), pattern }
    };
    let mut sketch = applied(made([point(1, 0.0, 0.0)]), hexagon_around(id(1), 10.0, 0.0));
    let sides = sketch.polygon_curves(id(HEXAGON));
    sketch.apply_change(with_ids(FIRST, sides, 2, 40.0));
    let corners = [(1, 2), (0, 1), (2, 4), (0, 3)];
    for (n, (a, b)) in (0..).zip(corners) {
        let on = |k| {
            let (_, row) = &sketch.patterns[0];
            row.copy_id(
                id(FIRST),
                polygon_part(id(HEXAGON), PolygonPart::Corner(k)),
                1,
            )
        };
        let drawn = line(500 + n, on(a), on(b));
        sketch.apply_change(drawn);
        sketch.apply_change(with_ids(600 + n, vec![id(500 + n)], count, 30.0));
    }
    sketch
}

/// How many copies `sketch` has fewer points and curves for than its patterns make.
fn shared_ids(sketch: &Sketch) -> usize {
    let copies = sketch.pattern_copies();
    let ids: HashSet<Uuid> = copies.iter().map(|(id, _)| *id).collect();
    copies.len() - ids.len()
}

#[test]
fn copies_of_copies_have_ids_of_their_own() {
    for count in [3, 4, 6, 8, 50] {
        let sketch = lines_between_copied_corners(count, true);
        assert_eq!(shared_ids(&sketch), 0, "{count} instances");
        for (n, (id, _)) in sketch.patterns.iter().enumerate().skip(1) {
            // Every instance is as long as the line it copies.
            let source = line_of(&sketch, sketch.patterns[n].1.sources[0]);
            for index in 1..count {
                let copy =
                    sketch.patterns[n]
                        .1
                        .copy_id(*id, sketch.patterns[n].1.sources[0], index);
                let copy = line_of(&sketch, copy);
                let by = 30.0 * f64::from(index);
                assert!(
                    (copy.0.x - source.0.x - by).abs() < 1e-9,
                    "{count} instances"
                );
                assert!(
                    (copy.1.x - source.1.x - by).abs() < 1e-9,
                    "{count} instances"
                );
            }
        }
    }
}

fn line_of(sketch: &Sketch, id: Uuid) -> (Point2D, Point2D) {
    let Some(SketchEntity::Line { start, end }) = sketch.entity(id) else {
        panic!("{id} is a line");
    };
    let at = |id| sketch.point_position(id).expect("the end exists");
    (at(start), at(end))
}

/// Saved picks and constraints hold these ids, so a pattern keeps them also where two copies share one.
#[test]
fn a_pattern_saved_before_keeps_its_ids_when_it_is_edited() {
    let old = lines_between_copied_corners(4, false);
    assert!(shared_ids(&old) > 0);
    let ids = |sketch: &Sketch| -> Vec<Uuid> {
        sketch
            .pattern_copies()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    let (first, row) = &old.patterns[0];
    let corner = polygon_part(id(HEXAGON), PolygonPart::Corner(2));
    assert!(ids(&old).contains(&copy_id(*first, corner, 1)));
    let json = serde_json::to_value(row).expect("it serializes");
    assert_eq!(json.get("mixed_ids"), None);
    let read: SketchPattern = serde_json::from_value(json).expect("it reads");
    assert_eq!(&read, row);

    let mut wider = row.clone();
    wider.kind = row_along(X_AXIS, 45.0);
    let changes = vec![SketchChange::SetPattern {
        id: *first,
        pattern: wider,
    }];
    let changes = solve_edit(&old, None, changes, false).expect("it solves");
    let edited = applied(old.clone(), changes);
    assert_eq!(ids(&edited), ids(&old));
    assert_at(&edited, copy_id(*first, id(1), 1), 45.0, 0.0);
}

struct Random(u64);

impl Random {
    const fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).expect("below a usize")
    }

    /// From -100 to 100.
    fn place(&mut self) -> f64 {
        f64::from(u32::try_from(self.next() % 2_000_001).expect("below 2000001")) / 1e4 - 100.0
    }
}

/// Lines drawn on any point there is, patterns of any drawn line and polygons on any point, in
/// any order, with sources added to patterns made before.
fn random_sketch(random: &mut Random) -> Sketch {
    let mut sketch = made([
        point(1, 0.0, 0.0),
        point(2, 10.0, 5.0),
        line(3, id(1), id(2)),
    ]);
    for n in 0..4 + random.below(10) as u128 {
        let n = 100 + 10 * n;
        let any = sketch.points[random.below(sketch.points.len())].0;
        let copies: HashSet<Uuid> = (sketch.pattern_copies().into_iter())
            .map(|(id, _)| id)
            .collect();
        let drawn: Vec<Uuid> = sketch
            .entities
            .iter()
            .filter(|(id, e)| matches!(e, SketchEntity::Line { .. }) && !copies.contains(id))
            .map(|(id, _)| *id)
            .collect();
        let source = drawn[random.below(drawn.len())];
        let changes = match random.below(8) {
            0..=2 => vec![
                point(n, random.place(), random.place()),
                line(n + 1, any, id(n)),
            ],
            3 => vec![row(n, vec![source], random.place())],
            4 => vec![pattern(
                n,
                vec![source],
                PatternKind::Mirror { axis: Y_AXIS },
            )],
            5 => vec![pattern(
                n,
                vec![source],
                PatternKind::Circular {
                    center: any,
                    count: 3,
                    angle: 1.0,
                    spread: AngleSpread::Step,
                },
            )],
            6 => vec![
                SketchChange::AddPoint {
                    id: polygon_part(id(n), PolygonPart::Corner(0)),
                    point: SketchPoint {
                        pos: Point2D::new(random.place(), random.place()),
                        fixed: false,
                    },
                },
                SketchChange::SetPolygon {
                    id: id(n),
                    polygon: SketchPolygon {
                        center: any,
                        sides: 5,
                        fit: PolygonFit::Inscribed,
                    },
                },
            ],
            _ if sketch.patterns.is_empty() => vec![],
            _ => {
                let at = random.below(sketch.patterns.len());
                let (id, mut pattern) = sketch.patterns[at].clone();
                if !pattern.sources.contains(&source) {
                    pattern.sources.push(source);
                }
                vec![SketchChange::SetPattern { id, pattern }]
            }
        };
        sketch = applied(sketch, changes);
    }
    sketch
}

#[test]
fn random_sketches_leave_no_copy_behind() {
    let mut nested = 0;
    for seed in 0..400 {
        let mut random = Random(seed);
        let mut sketch = random_sketch(&mut random);
        for _ in 0..3 {
            let copies: HashSet<Uuid> = (sketch.pattern_copies().into_iter())
                .map(|(id, _)| id)
                .collect();
            let drawn: Vec<Uuid> = (sketch.points.iter())
                .map(|(id, _)| *id)
                .filter(|id| !copies.contains(id))
                .collect();
            let id = drawn[random.below(drawn.len())];
            let pos = Point2D::new(random.place(), random.place());
            let mut old = sketch.clone();
            old.settles = false;
            old.apply_change(SketchChange::MovePoint { id, pos });
            nested += usize::from(behind(&old) > 1e-6);
            sketch.apply_change(SketchChange::MovePoint { id, pos });
            let off = behind(&sketch);
            assert!(off < 1e-6, "seed {seed}: {off} behind");
            assert_eq!(shared_ids(&sketch), 0, "seed {seed}");
        }
    }
    assert!(nested > 50, "only {nested} moves left copies behind before");
}

/// How far two sketches of the same points lie apart.
fn apart(a: &Sketch, b: &Sketch) -> f64 {
    let apart = a.points.iter().map(|(id, p)| {
        let other = b.point_position(*id).expect("the same points");
        p.pos.distance(other)
    });
    apart.fold(0.0, f64::max)
}

/// The flag goes before the change it comes with. Where nothing is placed from itself, that ends
/// where the flag after the change ends.
#[test]
fn copies_of_copies_end_in_one_place_with_the_flag_before_or_after_a_change() {
    let settle = || [SketchChange::SettleCopies];
    let mut moved = 0;
    for seed in 0..400 {
        let mut random = Random(seed);
        let mut old = random_sketch(&mut random);
        old.settles = false;
        let copies: HashSet<Uuid> = (old.pattern_copies().into_iter())
            .map(|(id, _)| id)
            .collect();
        let drawn: Vec<Uuid> = (old.points.iter())
            .map(|(id, _)| *id)
            .filter(|id| !copies.contains(id))
            .collect();
        // Copies left behind the way earlier builds left them, then the change that settles them.
        let mut moves = || SketchChange::MovePoint {
            id: drawn[random.below(drawn.len())],
            pos: Point2D::new(random.place(), random.place()),
        };
        old.apply_change(moves());
        let change = moves();
        let before = applied(applied(old.clone(), settle()), [change.clone()]);
        let after = applied(applied(old.clone(), [change.clone()]), settle());
        let off = apart(&before, &after);
        assert!(off < 1e-9, "seed {seed}: {off} apart");
        let unsettled = applied(old, [change]);
        moved += usize::from(apart(&unsettled, &after) > 1e-6);
    }
    assert!(moved > 50, "only {moved} sketches needed the flag");
}

#[test]
fn shortening_a_row_removes_the_mirror_whose_axis_was_snapped_to_the_last_copy() {
    let mut three = row_along(X_AXIS, 50.0);
    if let PatternKind::Linear { first, .. } = &mut three {
        first.count = 3;
    }
    let tip = mixed_copy_id(id(FIRST), id(2), 2);
    let sketch = made([
        point(1, 0.0, 0.0),
        point(2, 10.0, 0.0),
        line(11, id(1), id(2)),
        pattern(FIRST, vec![id(11)], three),
        point(3, 110.0, 20.0),
        line(12, tip, id(3)),
        point(4, 90.0, 5.0),
        SketchChange::AddEntity {
            id: id(13),
            entity: SketchEntity::Circle {
                center: id(4),
                radius: 3.0,
            },
        },
        pattern(SECOND, vec![id(13)], PatternKind::Mirror { axis: id(12) }),
    ]);
    let copy = mixed_copy_id(id(SECOND), id(13), 1);
    assert!(sketch.entity(copy).is_some());
    let shorter = row(FIRST, vec![id(11)], 50.0);
    let replayed = applied(sketch.clone(), [shorter.clone()]);
    assert!(replayed.entity(id(12)).is_none());
    assert!(
        replayed.entity(copy).is_some(),
        "old records replay as before"
    );

    let edited = common::dialog::sketch_edit(&sketch, vec![shorter], vec![]);
    let ModelingOperation::Sketch(after) = edited.operation else {
        panic!("the step stays a sketch");
    };
    assert!(after.entity(id(12)).is_none());
    assert!(after.entity(copy).is_none());
    assert!(after.pattern(id(SECOND)).is_none());
    assert!(after.entity(id(13)).is_some());
    assert!(after.point_position(copied_end()).is_some());
    let notice = modeling_module::tool::sketch_delete::removed(
        [&sketch, &after],
        &[id(FIRST)],
        "Linear pattern 1",
        |_| unreachable!("the sketch has no constraints"),
    );
    assert!(notice.is_some_and(|text| text.contains("Mirror 1")));
}
