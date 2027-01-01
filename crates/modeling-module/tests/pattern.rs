// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::number::Number;
use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::move_face::{MoveFace, MoveFaceKind};
use modeling_module::operation::pattern::PatternChange;
use modeling_module::operation::pattern::{
    Axis, AxisRef, Pattern, PatternSource, SecondDirection, WorldAxis,
};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionData};
use modeling_module::step_error::PatternError;
use modeling_module::tool::sizes::Rounding;
use modeling_module::topo::name::{NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::FieldWrites;
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

mod common;
use common::{
    add, assert_cached_edits_build_afresh, assert_names_in_messages_follow, saved_part_at,
};

const BASE_SKETCH: u128 = 100;
const BASE_EXTRUDE: u128 = 200;
const BUMP_SKETCH: u128 = 300;
const BUMP_EXTRUDE: u128 = 400;
const HOLE: u128 = 500;
const DATUM: u128 = 600;
const PATTERN: u128 = 700;

fn rectangle_sketch(plane: SketchPlane, id_base: u128, corners: [(f64, f64); 4]) -> Sketch {
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(id_base + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(id_base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(id_base + i),
                        end: Uuid::from_u128(id_base + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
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

fn extrude_of(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// 3 x 1 x 0.2 plate with one through hole at (0.5, 0.5).
fn plate_with_hole(corners: [(f64, f64); 4]) -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BASE_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(SketchPlane::World(Plane::XY), 10, corners)),
    );
    add(&mut pd, BASE_EXTRUDE, extrude_of(BASE_SKETCH, 0.2));
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Simple { diameter: 0.2 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    pd
}

fn hole_volume() -> f64 {
    PI * 0.1 * 0.1 * 0.2
}

#[test]
fn linear_pattern_repeats_holes() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 3.0f64.mul_add(0.2, -(3.0 * hole_volume()));
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    // Copied hole walls carry instance names with the source wall as parent.
    let instances: Vec<u32> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| n.step == Uuid::from_u128(PATTERN))
        .filter_map(|n| match n.tag {
            NameTag::PatternInstance { index } => {
                assert!(
                    n.parents
                        .iter()
                        .any(|p| matches!(p.tag, NameTag::HoleWall { .. })),
                    "instance face missing its source parent: {n:?}"
                );
                Some(index)
            }
            _ => None,
        })
        .collect();
    assert!(instances.contains(&1), "{instances:?}");
    assert!(instances.contains(&2), "{instances:?}");
}

/// The plate with a grid of its hole, `count` along X and `rows` along `across`.
fn grid(count: u32, rows: u32, across: Axis) -> PersistentData {
    let mut pd = plate_with_hole([(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count,
            spacing: 1.0,
            second: Some(SecondDirection {
                direction: across,
                count: rows,
                spacing: 0.75,
            }),
        }),
    );
    pd
}

/// A pattern of `count` by `rows` copies of a hole.
fn counted(count: u32, rows: u32) -> Pattern {
    Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
        direction: Axis::world(WorldAxis::X),
        count,
        spacing: 1.0,
        second: Some(SecondDirection {
            direction: Axis::world(WorldAxis::Y),
            count: rows,
            spacing: 0.75,
        }),
    }
}

#[test]
fn both_counts_of_a_grid_are_bounded_together() {
    let grid = ModelingOperation::Pattern(counted(100, 50));
    for number in [Number::Count, Number::SecondCount] {
        assert_eq!(number.refusal(&grid, 100.0), None, "{number:?}");
        assert_eq!(
            number.refusal(&grid, 201.0),
            Some("Both counts make over 10000 instances. Enter a smaller count."),
            "{number:?}"
        );
    }
}

#[test]
fn the_numbers_of_the_second_direction_are_fields_two_writers_can_set() {
    let writes = |rows| {
        ModelingModule::field_writes(&ModelingTransaction::Edit {
            step_id: Uuid::from_u128(PATTERN),
            change: ModelingChange::Pattern(PatternChange::Set(counted(4, rows))),
        })
    };
    let (three, five) = (writes(3), writes(5));
    // The pattern as a whole is one more field, which holds every number at what was written.
    let changed: Vec<_> = (three.iter().zip(&five))
        .filter(|(a, b)| a != b && a.value.is_number())
        .map(|(a, b)| (a.value.clone(), b.value.clone()))
        .collect();
    assert_eq!(changed, [(3.0.into(), 5.0.into())]);
}

/// The place in names and the center on the plate of every copied hole wall.
fn copied_walls(pd: &PersistentData) -> BTreeMap<u32, [i64; 2]> {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
        .shape
        .faces()
        .filter_map(|face| {
            let face = Shape::from_face(&face);
            let NameTag::PatternInstance { index } = built.names.name_of(&face)?.tag else {
                return None;
            };
            let (min, max) = face.bounding_box()?;
            #[allow(clippy::cast_possible_truncation)]
            let middle = |i: usize| ((min[i] + max[i]) * 50.0).round() as i64;
            Some((index, [middle(0), middle(1)]))
        })
        .collect()
}

#[test]
fn a_second_direction_repeats_the_row_of_copies() {
    let pd = grid(3, 2, Axis::world(WorldAxis::Y));
    let mut centers: Vec<[i64; 2]> = copied_walls(&pd).into_values().collect();
    centers.sort_unstable();
    assert_eq!(
        centers,
        [[50, 125], [150, 50], [150, 125], [250, 50], [250, 125]]
    );
    let expected = 6.0f64.mul_add(-hole_volume(), 4.0 * 3.0 * 0.2);
    assert!((pd.build().shape.volume() - expected).abs() < 1e-6);
}

#[test]
fn a_copy_keeps_its_name_when_a_count_changes() {
    let small = copied_walls(&grid(2, 2, Axis::world(WorldAxis::Y)));
    let large = copied_walls(&grid(3, 3, Axis::world(WorldAxis::Y)));
    assert_eq!(small.len(), 3);
    assert_eq!(large.len(), 8);
    for (index, center) in small {
        assert_eq!(large.get(&index), Some(&center), "copy {index} moved");
    }
}

#[test]
fn a_second_direction_along_the_first_names_the_field_to_change() {
    let back = Axis {
        flip: true,
        ..Axis::world(WorldAxis::X)
    };
    let built = grid(3, 2, back).build();
    assert_eq!(
        built.errors[0].error,
        PatternError::SameDirection.into(),
        "{:?}",
        built.errors
    );
}

#[test]
fn a_pattern_saved_before_the_second_direction_reads_without_one() {
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
        direction: Axis::world(WorldAxis::X),
        count: 3,
        spacing: 1.0,
        second: None,
    };
    let saved = serde_json::to_value(&pattern).unwrap();
    assert!(saved["Linear"].get("second").is_none(), "{saved}");
    assert_eq!(serde_json::from_value::<Pattern>(saved).unwrap(), pattern);
}

#[test]
fn circular_pattern_repeats_holes_around_datum() {
    let mut pd = plate_with_hole([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]);
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 0.0,
            ..Default::default()
        }),
    );
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            axis: Axis::picked(AxisRef::Datum(Uuid::from_u128(DATUM))),
            count: 4,
            angle: TAU,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 4.0f64.mul_add(-hole_volume(), 2.0 * 2.0 * 0.2);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn circular_pattern_below_full_turn_ends_on_angle() {
    let mut pd = plate_with_hole([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]);
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 0.0,
            ..Default::default()
        }),
    );
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            axis: Axis::picked(AxisRef::Datum(Uuid::from_u128(DATUM))),
            count: 3,
            angle: PI,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (min, max) = built
        .shape
        .faces()
        .filter(|f| {
            built
                .names
                .name_of(&Shape::from_face(f))
                .is_some_and(|n| n.tag == NameTag::PatternInstance { index: 2 })
        })
        .filter_map(|f| Shape::from_face(&f).bounding_box())
        .reduce(|(a_min, a_max), (b_min, b_max)| {
            (
                std::array::from_fn(|i| a_min[i].min(b_min[i])),
                std::array::from_fn(|i| a_max[i].max(b_max[i])),
            )
        })
        .expect("the last instance has faces");
    let center = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    assert!(
        (center[0] + 0.5).abs() < 1e-3 && (center[1] + 0.5).abs() < 1e-3,
        "last hole center: {center:?}"
    );
}

/// Unit plate with a bump on top near its +X edge, mirrored across x = 1.
fn mirrored_bump() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BASE_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        )),
    );
    add(&mut pd, BASE_EXTRUDE, extrude_of(BASE_SKETCH, 0.3));
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY).with_offset(0.3),
            40,
            [(0.5, 0.25), (1.0, 0.25), (1.0, 0.75), (0.5, 0.75)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.3));
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Features(vec![
                Uuid::from_u128(BUMP_SKETCH),
                Uuid::from_u128(BUMP_EXTRUDE),
            ]),
            plane: SketchPlane::World(Plane::YZ).with_offset(1.0),
        }),
    );
    pd
}

#[test]
fn mirror_copies_protrusion() {
    let pd = mirrored_bump();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let bump = 0.5 * 0.5 * 0.3;
    let expected = 2.0f64.mul_add(bump, 0.3);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    assert!(
        built
            .shape
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
            .any(|n| n.step == Uuid::from_u128(PATTERN)
                && matches!(n.tag, NameTag::PatternInstance { index: 1 })),
        "the mirrored protrusion has instance names"
    );
}

#[test]
fn pattern_instances_follow_source_sketch_edit() {
    let mut pd = mirrored_bump();
    // Deepen the bump profile from 0.5 to 0.75 along y.
    for (id, (x, y)) in [(42, (1.0, 1.0)), (43, (0.5, 1.0))] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(BUMP_SKETCH),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(id),
                pos: Point2D::new(x, y),
            }),
        });
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let bump = 0.5 * 0.75 * 0.3;
    let expected = 2.0f64.mul_add(bump, 0.3);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn pattern_with_missing_source_reports_error() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(999)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(PATTERN)),
        "{:?}",
        built.errors
    );
}

fn pattern_errors(pd: &PersistentData) -> Vec<String> {
    pd.build()
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(PATTERN))
        .map(ToString::to_string)
        .collect()
}

fn patterned_hole() -> PersistentData {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    pd
}

#[test]
fn a_pattern_whose_feature_was_deleted_says_so() {
    let mut pd = patterned_hole();
    assert!(pattern_errors(&pd).is_empty());
    pd.apply(ModelingTransaction::Delete(
        modeling_module::persistent_data::Delete {
            id: Uuid::from_u128(HOLE),
            name: "Step 500".into(),
        },
    ));
    assert_eq!(
        pattern_errors(&pd),
        ["A picked step was deleted. Pick the steps again."]
    );
}

const LOST_HOLE: u128 = 550;

/// A hole on a datum plane the part does not have, which fails.
fn failing_hole() -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        plane: SketchPlane::Datum(Uuid::from_u128(DATUM)),
        centers: vec![Point2D::new(0.5, 0.2)],
        kind: HoleKind::Simple { diameter: 0.2 },
        extent: ExtrudeExtent::ThroughAll,
        points: None,
        references: Vec::new(),
        drill: None,
        size: None,
        thread: None,
        along: None,
        concentric: None,
        cylinder: None,
    })
}

fn row_of_three(features: &[u128]) -> ModelingOperation {
    ModelingOperation::Pattern(Pattern::Linear {
        source: PatternSource::Features(features.iter().copied().map(Uuid::from_u128).collect()),
        direction: Axis::world(WorldAxis::X),
        count: 3,
        spacing: 1.0,
        second: None,
    })
}

#[test]
fn a_pattern_of_a_failed_feature_names_it() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(&mut pd, LOST_HOLE, failing_hole());
    add(&mut pd, PATTERN, row_of_three(&[LOST_HOLE]));
    assert_eq!(
        pattern_errors(&pd),
        ["Step 550 failed, so Step 700 can't build."]
    );
    assert_names_in_messages_follow(&pd);
}

#[test]
fn a_pattern_with_one_failed_feature_copies_the_others_and_warns() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(&mut pd, LOST_HOLE, failing_hole());
    add(&mut pd, PATTERN, row_of_three(&[HOLE, LOST_HOLE]));
    assert_eq!(pattern_errors(&pd), Vec::<String>::new());
    let built = pd.build();
    let warnings: Vec<_> = (built.warnings.iter())
        .map(|w| (w.step, w.message.as_str()))
        .collect();
    assert_eq!(
        warnings,
        [(
            Uuid::from_u128(PATTERN),
            "Step 550 failed, so Step 700 copies only the other steps."
        )]
    );
    assert_names_in_messages_follow(&pd);
    let expected = 3.0f64.mul_add(0.2, -(3.0 * hole_volume()));
    assert!((built.shape.volume() - expected).abs() < 1e-6);
}

#[test]
fn a_pattern_whose_feature_moved_after_it_names_the_order() {
    let mut pd = patterned_hole();
    pd.apply(ModelingTransaction::Reorder(
        modeling_module::persistent_data::Reorder {
            id: Uuid::from_u128(PATTERN),
            before: Some(Uuid::from_u128(HOLE)),
            folder: None,
        },
    ));
    assert_eq!(
        pattern_errors(&pd),
        ["A picked step is no longer before the pattern. Pick the steps again."]
    );
}

#[test]
fn linear_pattern_warns_about_an_instance_off_the_body() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 1.25,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warnings: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings, ["Instance 3 cuts less than the original."]);
}

#[test]
fn a_pattern_past_the_end_of_the_body_says_its_copies_cut_nothing() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 5,
            spacing: 1.25,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warnings: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        warnings,
        [
            "Instance 3 cuts less than the original.",
            "Instances 4, 5 cut nothing, as the body has no material there."
        ]
    );
}

#[test]
fn linear_pattern_cuts_copies_that_overlap_each_other() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 0.1,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (r, d) = (0.1f64, 0.1f64);
    let lens = (2.0 * r * r).mul_add(
        (d / (2.0 * r)).acos(),
        -(d / 2.0) * r.mul_add(4.0 * r, -d * d).sqrt(),
    );
    let expected = 3.0f64.mul_add(0.2, -(3.0 * hole_volume() - 2.0 * lens * 0.2));
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    let warnings: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings, ["Instance 2 cuts less than the original."]);
}

#[test]
fn a_long_pattern_warns_about_one_copy_cut_slightly_short() {
    let mut pd = plate_with_hole([(0.0, 0.0), (5.59, 0.0), (5.59, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 21,
            spacing: 0.25,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warnings: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings, ["Instance 21 cuts less than the original."]);
}

#[test]
fn mirror_through_the_feature_does_not_warn() {
    let mut pd = plate_with_hole([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            plane: SketchPlane::World(Plane::YZ).with_offset(0.5),
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn linear_pattern_warns_about_a_join_off_the_body() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            30,
            [(3.0, 0.0), (3.5, 0.0), (3.5, 1.0), (3.0, 1.0)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.2));
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(BUMP_EXTRUDE)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 1.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warnings: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings, ["Instance 2 doesn't touch the body."]);
}

#[test]
fn previewed_copies_that_each_touch_the_one_before_do_not_warn() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            30,
            [(2.0, 0.25), (2.5, 0.25), (2.5, 0.75), (2.0, 0.75)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.6));
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(PATTERN),
                name: String::new(),
                operation: ModelingOperation::Pattern(Pattern::Linear {
                    source: PatternSource::Features(vec![Uuid::from_u128(BUMP_EXTRUDE)]),
                    direction: Axis::world(WorldAxis::Z),
                    count: 4,
                    spacing: 0.4,
                    second: None,
                }),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn fitted_linear_spreads_copies_to_the_far_margin() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BASE_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(0.0, 0.0), (30.0, 0.0), (30.0, 10.0), (0.0, 10.0)],
        )),
    );
    add(&mut pd, BASE_EXTRUDE, extrude_of(BASE_SKETCH, 2.0));
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(5.0, 5.0)],
            kind: HoleKind::Simple { diameter: 2.0 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let built = pd.build();
    let body = built.shape.bounding_box().unwrap();
    let hole = built.steps_bounds(&[Uuid::from_u128(HOLE)]).unwrap();
    assert_eq!(
        modeling_module::operation::pattern::fitted_linear(
            body,
            hole,
            Some([0.0, 0.0, 1.0]),
            3,
            Rounding::Millimeters
        ),
        (Axis::world(WorldAxis::X), 10.0)
    );
}

#[test]
fn fitted_linear_keeps_copies_on_the_placement_plane() {
    let body = ([0.0, 0.0, 0.0], [30.0, 10.0, 100.0]);
    let pocket = ([4.0, 4.0, 95.0], [6.0, 6.0, 100.0]);
    assert_eq!(
        modeling_module::operation::pattern::fitted_linear(
            body,
            pocket,
            Some([0.0, 0.0, 1.0]),
            3,
            Rounding::Millimeters
        ),
        (Axis::world(WorldAxis::X), 10.0)
    );
}

/// The plate face whose centroid sits at `y` across the plate.
fn side_face(pd: &PersistentData, y: f64) -> TopoRef {
    let built = pd.build();
    let face = built
        .shape
        .faces()
        .find(|f| f.centroid().is_some_and(|c| (c.y() - y).abs() < 1e-9))
        .map(|f| Shape::from_face(&f))
        .expect("the plate has the side face");
    TopoRef {
        name: built.names.name_of(&face).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&face),
        adjacency: vec![],
    }
}

#[test]
fn linear_pattern_follows_a_flat_face_normal() {
    let mut pd = plate_with_hole([(0.0, -2.0), (1.0, -2.0), (1.0, 1.0), (0.0, 1.0)]);
    let face = side_face(&pd, -2.0);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            // Copies along X would leave the plate, so they only fit along the normal.
            direction: Axis::picked(AxisRef::Face(Box::new(face))),
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let expected = 3.0f64.mul_add(0.2, -(3.0 * hole_volume()));
    assert!((built.shape.volume() - expected).abs() < 1e-6);
}

#[test]
fn linear_pattern_flips_a_picked_direction() {
    let mut pd = plate_with_hole([(0.0, 0.0), (1.0, 0.0), (1.0, 3.0), (0.0, 3.0)]);
    let face = side_face(&pd, 0.0);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis {
                flip: true,
                ..Axis::picked(AxisRef::Face(Box::new(face)))
            },
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let expected = 3.0f64.mul_add(0.2, -(3.0 * hole_volume()));
    assert!((built.shape.volume() - expected).abs() < 1e-6);
}

#[test]
fn circular_pattern_turns_about_a_cylindrical_face() {
    const CENTER_HOLE: u128 = 800;
    let mut pd = plate_with_hole([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]);
    add(
        &mut pd,
        CENTER_HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.0, 0.0)],
            kind: HoleKind::Simple { diameter: 0.2 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let built = pd.build();
    let wall = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            built
                .names
                .name_of(f)
                .is_some_and(|n| n.step == Uuid::from_u128(CENTER_HOLE))
                && f.as_face().is_some_and(|f| f.revolution_axis().is_some())
        })
        .expect("the center hole has a wall");
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            axis: Axis::picked(AxisRef::Face(Box::new(TopoRef {
                name: built.names.name_of(&wall).unwrap().clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&wall),
                adjacency: vec![],
            }))),
            count: 4,
            angle: TAU,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 5.0f64.mul_add(-hole_volume(), 2.0 * 2.0 * 0.2);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn linear_pattern_follows_the_axis_of_a_circular_edge() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    let before = pd.build();
    let rim = before
        .shape
        .edges()
        .find(|e| e.circle_axis().is_some())
        .map(|e| Shape::from_edge(&e))
        .expect("the hole has a rim");
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            30,
            [(3.0, 0.0), (3.5, 0.0), (3.5, 1.0), (3.0, 1.0)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.2));
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(BUMP_EXTRUDE)]),
            direction: Axis::picked(AxisRef::Edge(Box::new(TopoRef {
                name: before.names.name_of(&rim).unwrap().clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&rim),
                adjacency: vec![],
            }))),
            count: 2,
            spacing: 0.2,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (min, max) = built.shape.bounding_box().unwrap();
    assert!((max[2] - min[2] - 0.4).abs() < 1e-3, "{min:?} {max:?}");
}

#[test]
fn body_of_steps_is_the_body_holding_the_feature() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            30,
            [(5.0, 0.0), (8.0, 0.0), (8.0, 1.0), (5.0, 1.0)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.2));
    let built = pd.build();
    let (_, max) = built
        .body_of_steps(&[Uuid::from_u128(HOLE)])
        .and_then(Shape::bounding_box)
        .unwrap();
    assert!((max[0] - 3.0).abs() < 1e-3, "{max:?}");
}

const PIN_SKETCH: u128 = 800;
const PIN_EXTRUDE: u128 = 900;

/// 3 x 3 x 0.2 plate around the origin with a separate 0.4 x 0.4 x 0.3 pin body standing on its center.
fn plate_with_pin() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BASE_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(-1.5, -1.5), (1.5, -1.5), (1.5, 1.5), (-1.5, 1.5)],
        )),
    );
    add(&mut pd, BASE_EXTRUDE, extrude_of(BASE_SKETCH, 0.2));
    add(
        &mut pd,
        PIN_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY).with_offset(0.2),
            80,
            [(-0.2, -0.2), (0.2, -0.2), (0.2, 0.2), (-0.2, 0.2)],
        )),
    );
    add(
        &mut pd,
        PIN_EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(PIN_SKETCH),
            extent: ExtrudeExtent::Blind { depth: 0.3 },
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

const PLATE_AND_PIN_VOLUME: f64 = 3.0 * 3.0 * 0.2 + 0.4 * 0.4 * 0.3;

#[test]
fn linear_pattern_of_a_hole_leaves_a_touching_body_alone() {
    let mut pd = plate_with_pin();
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(-1.0, 1.0)],
            kind: HoleKind::Simple { diameter: 0.2 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let expected = 3.0f64.mul_add(-hole_volume(), PLATE_AND_PIN_VOLUME);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn circular_pattern_of_a_boss_leaves_a_touching_body_alone() {
    let mut pd = plate_with_pin();
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY).with_offset(0.2),
            40,
            [(0.6, -0.1), (0.8, -0.1), (0.8, 0.1), (0.6, 0.1)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.2));
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 0.0,
            ..Default::default()
        }),
    );
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![
                Uuid::from_u128(BUMP_SKETCH),
                Uuid::from_u128(BUMP_EXTRUDE),
            ]),
            axis: Axis::picked(AxisRef::Datum(Uuid::from_u128(DATUM))),
            count: 4,
            angle: TAU,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let expected = 4.0f64.mul_add(0.2 * 0.2 * 0.2, PLATE_AND_PIN_VOLUME);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

/// The Knob of `bench-tester-d.log` with its side 9 mm high, so its 24 flute cuts reach into the dome fillet.
#[test]
fn a_cut_pattern_through_a_spline_fillet_builds_in_time() {
    let mut pd = saved_part_at(include_bytes!("data/bench-tester-d.log"), "Knob", u64::MAX);
    let step = |pd: &PersistentData, name: &str| {
        pd.steps()
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("the knob has {name}"))
            .clone()
    };
    let ModelingOperation::Sketch(sketch) = step(&pd, "Sketch 1").operation else {
        panic!("Sketch 1 is a sketch");
    };
    let side = sketch
        .constraints
        .iter()
        .find(|(_, c)| matches!(c, SketchConstraint::Distance { value, .. } if (value - 11.0).abs() < 1e-9))
        .expect("the side is 11 mm high")
        .0;
    pd.apply(ModelingTransaction::Edit {
        step_id: step(&pd, "Sketch 1").id,
        change: ModelingChange::Sketch(SketchChange::SetConstraintValue {
            id: side,
            value: 9.0,
        }),
    });
    let pattern = step(&pd, "Pattern 1").id;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || sender.send(pd.build_until(Rollback::After(pattern))).ok());
    // The 120 s limit holds only while `CADARA_TEST_TIME_LIMITS` is set.
    let built = if std::env::var_os("CADARA_TEST_TIME_LIMITS").is_some() {
        receiver
            .recv_timeout(std::time::Duration::from_secs(120))
            .expect("the pattern builds in time")
    } else {
        receiver.recv().expect("the pattern builds")
    };
    assert_eq!(built.errors, []);
    assert_eq!(built.shape.solids().len(), 1);
}

fn pattern_notes(built: &modeling_module::persistent_data::BuiltModel) -> Vec<String> {
    built
        .notes
        .iter()
        .filter(|n| n.step == Uuid::from_u128(PATTERN))
        .map(|n| n.message.clone())
        .collect()
}

#[test]
fn a_mirror_landing_on_its_feature_says_it_adds_nothing() {
    let mut pd = plate_with_hole([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            plane: SketchPlane::World(Plane::YZ).with_offset(0.5),
        }),
    );
    let built = pd.build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(
        pattern_notes(&built),
        ["The mirrored copy lands on the original, so this adds nothing."]
    );
}

#[test]
fn a_mirror_off_its_feature_says_nothing() {
    let built = mirrored_bump().build();
    assert!(pattern_notes(&built).is_empty(), "{:?}", built.notes);
}

/// A 2 x 2 plate centered on the origin with a 1 x 0.5 bump centered on it, turned `count` times about Z.
fn turned_bump(count: u32) -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BASE_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)],
        )),
    );
    add(&mut pd, BASE_EXTRUDE, extrude_of(BASE_SKETCH, 0.3));
    add(
        &mut pd,
        BUMP_SKETCH,
        ModelingOperation::Sketch(rectangle_sketch(
            SketchPlane::World(Plane::XY).with_offset(0.3),
            40,
            [(-0.5, -0.25), (0.5, -0.25), (0.5, 0.25), (-0.5, 0.25)],
        )),
    );
    add(&mut pd, BUMP_EXTRUDE, extrude_of(BUMP_SKETCH, 0.3));
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 0.0,
            ..Default::default()
        }),
    );
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![
                Uuid::from_u128(BUMP_SKETCH),
                Uuid::from_u128(BUMP_EXTRUDE),
            ]),
            axis: Axis::picked(AxisRef::Datum(Uuid::from_u128(DATUM))),
            count,
            angle: TAU,
        }),
    );
    pd
}

#[test]
fn a_circular_pattern_names_the_copies_landing_on_the_original() {
    let built = turned_bump(4).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(pattern_notes(&built), ["Instance 3 lands on the original."]);
    let built = turned_bump(2).build();
    assert_eq!(
        pattern_notes(&built),
        ["Every copy lands on the original, so this adds nothing."]
    );
}

#[test]
fn a_pattern_of_a_hole_that_cuts_nothing_names_the_hole() {
    let mut pd = PersistentData::default();
    let xy = || SketchPlane::World(Plane::XY);
    let corners = [(0.0, 0.0), (30.0, 0.0), (30.0, 10.0), (0.0, 10.0)];
    let base = ModelingOperation::Sketch(rectangle_sketch(xy(), 10, corners));
    add(&mut pd, BASE_SKETCH, base);
    add(&mut pd, BASE_EXTRUDE, extrude_of(BASE_SKETCH, 2.0));
    let beside = Hole {
        plane: xy(),
        centers: vec![Point2D::new(60.0, 5.0)],
        ..Hole::new(2.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(beside));
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
        direction: Axis::world(WorldAxis::X),
        spacing: 3.0,
        count: 2,
        second: None,
    };
    add(&mut pd, HOLE + 1, ModelingOperation::Pattern(pattern));
    let built = pd.build();
    let [error] = &built.errors[..] else {
        panic!("{:?}", built.errors)
    };
    let steps = pd.steps();
    let [hole, pattern] = &steps[steps.len() - 2..] else {
        panic!("a hole and its pattern")
    };
    assert_eq!(
        error.error.to_string(),
        format!(
            "{0} removes nothing, so {1} has nothing to copy. Edit {0} so that it reaches the body.",
            hole.name, pattern.name
        )
    );
}

fn hole_at_y(y: f64) -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(0.5, y)],
        kind: HoleKind::Simple { diameter: 0.2 },
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::default()
    })
}

#[test]
fn a_pattern_names_the_unpicked_cut_between_its_sources() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(&mut pd, LOST_HOLE, failing_hole());
    add(&mut pd, 503, ModelingOperation::Sketch(Sketch::default()));
    add(&mut pd, 502, hole_at_y(0.8));
    add(&mut pd, PATTERN, row_of_three(&[502, HOLE]));
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(LOST_HOLE));
    assert!(
        built
            .warnings
            .iter()
            .all(|w| w.step != Uuid::from_u128(PATTERN)),
        "{:?}",
        built.warnings
    );
    assert!((built.shape.volume() - (0.6 - 6.0 * hole_volume())).abs() < 1e-6);
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(LOST_HOLE),
        suppressed: true,
    });

    common::split::create(&mut pd, 501, Some(502), hole_at_y(0.2));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Keep all nine bores, including the two unpicked copies, on replay.
    assert!((built.shape.volume() - (0.6 - 9.0 * hole_volume())).abs() < 1e-6);
    let Some(warning) = built
        .warnings
        .iter()
        .find(|w| w.message.contains("Step 501"))
    else {
        panic!("expected the extra cut, got {:?}", built.warnings);
    };
    assert_eq!(warning.step, Uuid::from_u128(PATTERN));
    assert_eq!(warning.pick_again, Some(PatternError::MissingSource.into()));

    let ModelingOperation::Pattern(all) = row_of_three(&[HOLE, 501, 502]) else {
        unreachable!("a row is a pattern")
    };
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(PATTERN),
        change: ModelingChange::Pattern(PatternChange::Set(all)),
    });
    let picked = pd.build();
    assert!(picked.errors.is_empty(), "{:?}", picked.errors);
    assert!(picked.warnings.is_empty(), "{:?}", picked.warnings);
    assert!((picked.shape.volume() - built.shape.volume()).abs() < 1e-6);
}

/// A hole, then a post on the plate and a cut of `cut` along x through it, then another hole.
fn plate_with_a_cut_post(cut: (f64, f64)) -> PersistentData {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    let top = || SketchPlane::World(Plane::XY).with_offset(0.2);
    let square = |(from, to)| [(from, 0.1), (to, 0.1), (to, 0.3), (from, 0.3)];
    let post = rectangle_sketch(top(), 310, square((0.1, 0.3)));
    add(&mut pd, 510, ModelingOperation::Sketch(post));
    add(&mut pd, 511, extrude_of(510, 0.3));
    let cut = rectangle_sketch(top(), 340, square(cut));
    add(&mut pd, 520, ModelingOperation::Sketch(cut));
    let mut away = extrude_of(520, 0.3);
    let ModelingOperation::Extrude(extrude) = &mut away else {
        unreachable!("it is an extrude")
    };
    extrude.picked_mode = Some(ExtrudeMode::Subtract);
    add(&mut pd, 521, away);
    add(&mut pd, 502, hole_at_y(0.8));
    pd
}

#[test]
fn a_kept_walk_names_the_unpicked_steps_of_a_pattern_as_they_are_now() {
    let mut pd = plate_with_a_cut_post((0.2, 0.4));
    add(&mut pd, PATTERN, row_of_three(&[HOLE, 502]));
    assert_names_in_messages_follow(&pd);
    assert_cached_edits_build_afresh(&pd);
}

#[test]
fn a_pattern_leaves_out_steps_that_undo_each_other() {
    let bored = 0.6 - 6.0 * hole_volume();
    // The cut takes the whole post away, picked or not, or half of it.
    let gone = (0.0, 0.4);
    for (cut, sources, volume, named) in [
        (gone, &[HOLE, 502][..], bored, &[][..]),
        (gone, &[HOLE, 502, 521][..], bored, &[][..]),
        (
            (0.2, 0.4),
            &[HOLE, 502][..],
            bored + 0.018,
            &["Step 511"][..],
        ),
    ] {
        let mut pd = plate_with_a_cut_post(cut);
        add(&mut pd, PATTERN, row_of_three(sources));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!((built.shape.volume() - volume).abs() < 1e-6);
        let told: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(told.len(), named.len(), "{told:?}");
        assert!(told
            .iter()
            .zip(named)
            .all(|(told, name)| told.contains(name)));
    }

    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    add(&mut pd, 501, hole_at_y(0.2));
    let over = [(0.3, 0.05), (0.7, 0.05), (0.7, 0.35), (0.3, 0.35)];
    let plug = rectangle_sketch(SketchPlane::World(Plane::XY), 310, over);
    add(&mut pd, 510, ModelingOperation::Sketch(plug));
    add(&mut pd, 511, extrude_of(510, 0.2));
    add(&mut pd, 502, hole_at_y(0.8));
    add(&mut pd, PATTERN, row_of_three(&[HOLE, 502]));
    let filled = pd.build();
    assert!(filled.errors.is_empty(), "{:?}", filled.errors);
    assert!(filled.warnings.is_empty(), "{:?}", filled.warnings);
    assert!((filled.shape.volume() - bored).abs() < 1e-6);
}

#[test]
fn a_pattern_names_an_unpicked_hole_that_other_holes_run_into() {
    let holes = || {
        let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
        add(&mut pd, 501, hole_at_y(0.2));
        add(&mut pd, 502, hole_at_y(0.8));
        pd
    };
    // Its copies lie over half of it.
    let mut close = holes();
    let ModelingOperation::Pattern(Pattern::Linear { source, .. }) = row_of_three(&[HOLE, 502])
    else {
        unreachable!("a row is a pattern")
    };
    let row = Pattern::Linear {
        source,
        direction: Axis::world(WorldAxis::X),
        count: 3,
        spacing: 0.1,
        second: None,
    };
    add(&mut close, PATTERN, ModelingOperation::Pattern(row));
    // A hole drilled after the picked ones cuts through its wall.
    let mut later = holes();
    let ModelingOperation::Hole(mut beside) = hole_at_y(0.2) else {
        unreachable!("it is a hole")
    };
    beside.centers = vec![Point2D::new(0.6, 0.2)];
    add(&mut later, 503, ModelingOperation::Hole(beside));
    add(&mut later, PATTERN, row_of_three(&[HOLE, 502]));

    for pd in [close, later] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let messages = built.warnings.iter().map(|w| w.message.as_str());
        let told: Vec<&str> = messages.filter(|m| m.contains("also copies")).collect();
        let [told] = told.as_slice() else {
            panic!("one step is not picked: {told:?}")
        };
        assert!(told.contains("Step 501"), "{told}");
    }
}

/// Moves the face of `pd` at `x` by `distance` along x.
fn end_moved(pd: &PersistentData, x: f64, distance: f64) -> ModelingOperation {
    let built = pd.build();
    let end = built.shape.faces().find(|face| {
        let center = face.centroid().expect("a flat face has a center");
        (center.x() - x).abs() < 1e-6
    });
    let end = Shape::from_face(&end.expect("the plate ends at x"));
    let picked = built.names.reference(&end, &built.shape);
    ModelingOperation::MoveFace(MoveFace {
        faces: vec![picked.expect("the face has a name")],
        axis: Some(Axis::world(WorldAxis::X)),
        kind: MoveFaceKind::Along,
        distance,
        angle: 0.0,
    })
}

#[test]
fn a_pattern_names_an_unpicked_moved_face_until_it_moves_back() {
    let mut pd = plate_with_hole([(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]);
    let out = end_moved(&pd, 3.0, 0.4);
    add(&mut pd, 501, out);
    let back = end_moved(&pd, 3.4, -0.4);
    for (moved_back, named) in [(false, &["Step 501"][..]), (true, &[][..])] {
        let mut pd = pd.clone();
        if moved_back {
            add(&mut pd, 503, back.clone());
        }
        add(&mut pd, 502, hole_at_y(0.8));
        add(&mut pd, PATTERN, row_of_three(&[HOLE, 502]));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let messages = built.warnings.iter().map(|w| w.message.as_str());
        let told: Vec<&str> = messages.filter(|m| m.contains("also copies")).collect();
        assert_eq!(told.len(), named.len(), "{told:?}");
        assert!(told
            .iter()
            .zip(named)
            .all(|(told, name)| told.contains(name)));
    }
}

#[test]
fn a_mirror_preview_that_adds_nothing_does_not_warn_about_an_extra_hole() {
    let mut pd = plate_with_hole([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    add(&mut pd, 501, hole_at_y(0.2));
    add(&mut pd, 502, hole_at_y(0.8));
    let session = common::drafting(ModelingOperation::Pattern(Pattern::Mirror {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLE), Uuid::from_u128(502)]),
        plane: SketchPlane::World(Plane::YZ).with_offset(0.5),
    }));
    let built = pd.build_session(&session);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let told: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        told,
        ["Instance 2 cuts nothing, as the body has no material there."]
    );
    assert!((built.shape.volume() - (0.2 - 3.0 * hole_volume())).abs() < 1e-6);
}
