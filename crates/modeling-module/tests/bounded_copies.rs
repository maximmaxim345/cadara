//! The patterns of one sketch make at most `MAX_COPIES` points and curves together, the ones past
//! that make none (`docs/specs/sketch-patterns.md`).

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, SketchPattern, MAX_COPIES, MAX_INSTANCES, TOO_MANY_COPIES,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use module::DataSection;
use uuid::Uuid;

const CENTER: Uuid = Uuid::from_u128(1);

const fn line(k: u128) -> Uuid {
    Uuid::from_u128(1_000 + k)
}

const fn pattern(k: u128) -> Uuid {
    Uuid::from_u128(500_000 + k)
}

/// Lines from a center point outwards, each with an end of its own.
fn star(lines: u128) -> Sketch {
    let mut sketch = Sketch::default();
    let point = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    sketch.points.push((CENTER, point(0.0, 0.0)));
    for k in 0..lines {
        let end = Uuid::from_u128(100_000 + k);
        sketch.points.push((end, point(10.0, k as f64)));
        let entity = SketchEntity::Line { start: CENTER, end };
        sketch.entities.push((line(k), entity));
    }
    sketch
}

const fn around(sources: Vec<Uuid>, count: u32) -> SketchPattern {
    SketchPattern {
        sources,
        kind: PatternKind::Circular {
            center: CENTER,
            count,
            angle: std::f64::consts::TAU,
            spread: AngleSpread::Total,
        },
        mixed_ids: false,
    }
}

fn set(sketch: &mut Sketch, k: u128, pattern_of: SketchPattern) {
    sketch.apply_change(SketchChange::SetPattern {
        id: pattern(k),
        pattern: pattern_of,
    });
}

fn copies_of(sketch: &Sketch, k: u128) -> usize {
    let copies = sketch.pattern_copies();
    copies
        .iter()
        .filter(|(_, c)| c.pattern == pattern(k))
        .count()
}

fn runs_out_of_room(mut sketch: Sketch) {
    let lines = |range: std::ops::Range<u128>| range.map(line).collect::<Vec<_>>();
    set(&mut sketch, 0, around(lines(0..90), MAX_INSTANCES));
    // 90 lines with their ends and the center, 499 times.
    assert_eq!(copies_of(&sketch, 0), 181 * 499);
    let first_only = sketch.clone();

    set(&mut sketch, 1, around(lines(90..150), MAX_INSTANCES));
    set(&mut sketch, 2, around(lines(90..91), 3));
    assert!(sketch.too_many_copies());
    assert_eq!((copies_of(&sketch, 1), copies_of(&sketch, 2)), (0, 0));
    assert_eq!(sketch.points, first_only.points);
    assert_eq!(sketch.entities, first_only.entities);
    assert_eq!(sketch.patterns.len(), 3);

    sketch.apply_change(SketchChange::DeletePattern { id: pattern(0) });
    assert!(!sketch.too_many_copies());
    assert_eq!(copies_of(&sketch, 1), 121 * 499);
    assert_eq!(copies_of(&sketch, 2), 3 * 2);
}

#[test]
fn patterns_past_the_limit_make_no_copies_until_there_is_room() {
    runs_out_of_room(star(150));
}

#[test]
fn a_sketch_whose_copies_all_follow_keeps_the_same_limit() {
    let mut sketch = star(150);
    sketch.apply_change(SketchChange::SettleCopies);
    runs_out_of_room(sketch);
}

#[test]
fn a_pattern_naming_one_line_many_times_makes_no_more_than_the_limit() {
    let mut sketch = star(1);
    let before = sketch.clone();
    set(
        &mut sketch,
        0,
        around(vec![line(0); 100_000], MAX_INSTANCES),
    );
    assert!(sketch.pattern_copies().len() <= MAX_COPIES);
    assert_eq!(sketch.entities, before.entities);
}

#[test]
fn a_sketch_with_too_many_copies_warns() {
    let mut data = PersistentData::default();
    let mut sketch = star(2);
    set(
        &mut sketch,
        0,
        around(vec![line(0); 100_000], MAX_INSTANCES),
    );
    data.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(9),
        before: None,
        name: "Sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let built = data.build();
    let warnings: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings, [TOO_MANY_COPIES]);
}
