use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::NoProject;
use modeling_module::number::Input;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    compute_regions, DistanceAxis, OwnedShape, Plane, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchConstraint, SketchEntity, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{
    mixed_copy_id, AngleSpread, PatternKind, PatternRow, PatternValue, SketchPattern, MAX_INSTANCES,
};
use modeling_module::operation::sketch_solve::{converged_moves, solve_sketch};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{ProfileError, StepError, WalkError};
use modeling_module::tool::sizes::only_region;
use module::DataSection;
use sketch_solver::ConstraintState;
use uuid::Uuid;

const SKETCH: u128 = 1000;
const EXTRUDE: u128 = 1001;
const PATTERN: u128 = 100;
const DEPTH: f64 = 5.0;
/// Area of one slot rectangle, 4 x 20.
const SLOT_AREA: f64 = 80.0;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// Adds a closed rectangle whose point ids start at `points` and line ids at `lines`.
fn add_rectangle(sketch: &mut Sketch, points: u128, lines: u128, from: Point2D, to: Point2D) {
    let corners = [
        (from.x, from.y),
        (to.x, from.y),
        (to.x, to.y),
        (from.x, to.y),
    ];
    for (i, (x, y)) in corners.into_iter().enumerate() {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(points + i as u128),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    for i in 0..4u128 {
        sketch.apply_change(SketchChange::AddEntity {
            id: id(lines + i),
            entity: SketchEntity::Line {
                start: id(points + i),
                end: id(points + (i + 1) % 4),
            },
        });
    }
}

fn slot_lines() -> Vec<Uuid> {
    (31..35).map(id).collect()
}

fn linear(count: u32) -> SketchPattern {
    SketchPattern::new(
        slot_lines(),
        PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count,
                spacing: 15.0,
            },
            second: None,
        },
    )
}

/// A 100 x 40 plate with one slot whose lines are 31 to 34, patterned `count` times along X.
fn plate_with_slots(count: u32) -> Sketch {
    let mut sketch = Sketch::default();
    add_rectangle(
        &mut sketch,
        1,
        11,
        Point2D::new(0.0, 0.0),
        Point2D::new(100.0, 40.0),
    );
    add_rectangle(
        &mut sketch,
        21,
        31,
        Point2D::new(10.0, 10.0),
        Point2D::new(14.0, 30.0),
    );
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: linear(count),
    });
    sketch
}

fn dof(sketch: &Sketch) -> Option<ConstraintState> {
    solve_sketch(sketch, None).state
}

#[test]
fn pattern_copies_add_no_freedom() {
    let mut sketch = plate_with_slots(2);
    let before = dof(&sketch);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: linear(6),
    });
    assert_eq!(sketch.entities.len(), 8 + 5 * 4);
    assert_eq!(dof(&sketch), before);
}

#[test]
fn editing_a_source_moves_its_copies() {
    let mut sketch = plate_with_slots(3);
    sketch.apply_change(SketchChange::MovePoint {
        id: id(21),
        pos: Point2D::new(11.0, 12.0),
    });
    let copy = sketch.point_position(mixed_copy_id(id(PATTERN), id(21), 2));
    assert_eq!(copy, Some(Point2D::new(41.0, 12.0)));
}

#[test]
fn count_change_keeps_surviving_copies_and_drops_constraints_on_removed_ones() {
    let mut sketch = plate_with_slots(4);
    let second = mixed_copy_id(id(PATTERN), id(31), 1);
    let last = mixed_copy_id(id(PATTERN), id(31), 3);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(500),
        constraint: SketchConstraint::Horizontal { line: last },
    });
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: linear(3),
    });
    assert!(sketch.entity(second).is_some());
    assert!(sketch.entity(last).is_none());
    assert!(sketch.constraints.is_empty());
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: linear(4),
    });
    assert!(sketch.entity(last).is_some());
}

#[test]
fn deleting_a_pattern_keeps_its_sources_and_copies_cannot_be_deleted_alone() {
    let mut sketch = plate_with_slots(3);
    let copy = mixed_copy_id(id(PATTERN), id(31), 1);
    sketch.apply_change(SketchChange::DeleteEntity { id: copy });
    assert!(sketch.entity(copy).is_some());
    sketch.apply_change(SketchChange::DeletePattern { id: id(PATTERN) });
    assert!(sketch.entity(copy).is_none());
    assert_eq!(sketch.entities.len(), 8);
    assert_eq!(sketch.points.len(), 8);
}

#[test]
fn a_source_opens_its_pattern_only_while_no_other_pattern_copies_it() {
    let mut sketch = plate_with_slots(3);
    let pattern = Some(OwnedShape::Pattern(id(PATTERN)));
    let copy = mixed_copy_id(id(PATTERN), id(31), 1);
    assert_eq!(sketch.shape_owning(id(31)), pattern);
    assert_eq!(sketch.shape_owning(copy), pattern);
    assert_eq!(sketch.shape_owning(id(11)), None);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN + 1),
        pattern: SketchPattern::new(
            slot_lines(),
            PatternKind::Linear {
                first: PatternRow {
                    direction: Y_AXIS,
                    count: 2,
                    spacing: 5.0,
                },
                second: None,
            },
        ),
    });
    assert_eq!(sketch.shape_owning(id(31)), None);
    assert_eq!(sketch.shape_owning(copy), pattern);
}

#[test]
fn copies_follow_the_construction_flag_of_their_source() {
    let mut sketch = plate_with_slots(3);
    let copy = mixed_copy_id(id(PATTERN), id(32), 2);
    sketch.apply_change(SketchChange::SetConstruction {
        id: id(32),
        construction: true,
    });
    assert!(sketch.construction.contains(&copy));
    sketch.apply_change(SketchChange::SetConstruction {
        id: copy,
        construction: false,
    });
    assert!(sketch.construction.contains(&copy));
}

#[test]
fn dimension_on_a_mirror_copy_drives_the_source() {
    let mut sketch = Sketch::default();
    add_rectangle(
        &mut sketch,
        21,
        31,
        Point2D::new(10.0, 10.0),
        Point2D::new(14.0, 30.0),
    );
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: SketchPattern::new(slot_lines(), PatternKind::Mirror { axis: Y_AXIS }),
    });
    let copy = mixed_copy_id(id(PATTERN), id(21), 1);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(500),
        constraint: SketchConstraint::Distance {
            a: copy,
            b: id(21),
            value: 30.0,
            axis: DistanceAxis::Aligned,
        },
    });
    for change in converged_moves(&sketch) {
        sketch.apply_change(change);
    }
    let source = sketch.point_position(id(21)).unwrap();
    assert!((source.x - 15.0).abs() < 1e-6, "{source:?}");
    let mirrored = sketch.point_position(copy).unwrap();
    assert!((mirrored.x + 15.0).abs() < 1e-6, "{mirrored:?}");
}

#[test]
fn mirrored_arc_runs_the_other_way() {
    let mut sketch = Sketch::default();
    for (n, x, y) in [(1, 0.0, 0.0), (2, 0.0, -5.0), (3, 0.0, 5.0)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(n),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: id(10),
        entity: SketchEntity::Arc {
            center: id(1),
            start: id(2),
            end: id(3),
        },
    });
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: SketchPattern::new(vec![id(10)], PatternKind::Mirror { axis: Y_AXIS }),
    });
    assert_eq!(build_profile(id(SKETCH), &sketch).regions.len(), 1);
}

/// References to the slot regions at the probes, marked by the pattern they cover.
fn slot_refs(sketch: &Sketch, probes: &[f64]) -> Vec<RegionRef> {
    let probes: Vec<Point2D> = probes.iter().map(|x| Point2D::new(*x, 20.0)).collect();
    region_refs(sketch, &probes)
}

/// References to the regions at the probes, marked by the pattern they cover.
fn region_refs(sketch: &Sketch, probes: &[Point2D]) -> Vec<RegionRef> {
    let regions = compute_regions(
        id(SKETCH),
        sketch,
        &ResolvedFrame::world(Plane::XY),
        &NoProject,
    )
    .unwrap();
    let profile = build_profile(id(SKETCH), sketch);
    let refs = probes
        .iter()
        .map(|&probe| {
            let key = profile.region_containing(probe).unwrap().key.clone();
            let hit = regions.iter().find(|r| r.key == key).unwrap();
            RegionRef::new(hit.key.clone(), probe)
        })
        .collect();
    sketch.region_picks(id(SKETCH), refs)
}

fn slot_model(sketch: Sketch, refs: Vec<RegionRef>) -> PersistentData {
    let mut pd = PersistentData::default();
    for (step, operation) in [
        (SKETCH, ModelingOperation::Sketch(sketch)),
        (
            EXTRUDE,
            ModelingOperation::Extrude(Extrude {
                sketch_id: id(SKETCH),
                extent: ExtrudeExtent::Blind { depth: DEPTH },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::Regions(refs),
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: id(step),
            before: None,
            name: "x".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

fn set_count(pd: &mut PersistentData, count: u32) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::SetPattern {
            id: id(PATTERN),
            pattern: linear(count),
        }),
    });
}

fn slot_count(pd: &PersistentData) -> f64 {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.shape.volume() / (SLOT_AREA * DEPTH)
}

#[test]
fn regions_picked_in_every_instance_follow_the_count() {
    let sketch = plate_with_slots(3);
    let refs = slot_refs(&sketch, &[12.0, 27.0, 42.0]);
    assert!(refs.iter().all(|r| r.pattern.is_some_and(|p| p.follows)));
    let mut pd = slot_model(sketch, refs);
    assert!((slot_count(&pd) - 3.0).abs() < 1e-6);
    set_count(&mut pd, 5);
    assert!((slot_count(&pd) - 5.0).abs() < 1e-6);
    set_count(&mut pd, 2);
    assert!((slot_count(&pd) - 2.0).abs() < 1e-6);
}

#[test]
fn reference_to_a_removed_copy_is_missing_not_repaired_onto_the_plate() {
    let sketch = plate_with_slots(3);
    let refs = slot_refs(&sketch, &[42.0]);
    for mut pd in [
        saved_before(&sketch, &refs),
        slot_model(sketch, refs.clone()),
    ] {
        set_count(&mut pd, 2);
        let built = pd.build();
        assert!(is_lost(&built));
        assert_eq!(built.shape.solids().len(), 0);
    }
}

/// `pd` with its Extrude's picks as a project saved before `RegionRef::must_keep_half` holds them.
fn saved_before(sketch: &Sketch, refs: &[RegionRef]) -> PersistentData {
    let mut refs = refs.to_vec();
    for r in &mut refs {
        r.must_keep_half = false;
    }
    slot_model(sketch.clone(), refs)
}

fn set_pattern(pd: &mut PersistentData, pattern: SketchPattern) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::SetPattern {
            id: id(PATTERN),
            pattern,
        }),
    });
}

fn is_lost(built: &BuiltModel) -> bool {
    let lost =
        |e: &StepError| matches!(e.error, WalkError::Profile(ProfileError::MissingRegion(_)));
    built.errors.iter().any(lost)
}

const PLATE_AREA: f64 = 100.0 * 40.0;

#[test]
fn a_plate_around_six_slots_keeps_its_pick_when_two_are_left() {
    let sketch = plate_with_slots(6);
    let refs = slot_refs(&sketch, &[95.0]);
    assert_eq!(refs[0].boundary.len(), 4 + 6 * 4);
    for mut pd in [
        saved_before(&sketch, &refs),
        slot_model(sketch, refs.clone()),
    ] {
        set_count(&mut pd, 2);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
        let area = built.shape.volume() / DEPTH;
        assert!(
            (area - (PLATE_AREA - 2.0 * SLOT_AREA)).abs() < 1e-6,
            "{area}"
        );
    }
}

#[test]
fn a_plate_whose_slot_pattern_was_deleted_is_lost() {
    let sketch = plate_with_slots(6);
    let refs = slot_refs(&sketch, &[95.0]);
    let mut pd = slot_model(sketch, refs);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::DeletePattern { id: id(PATTERN) }),
    });
    assert!(is_lost(&pd.build()));
}

/// Builds `sketch` picked at `probe`, as a new and as a saved pick, once its pattern makes `count` instances.
fn picked_then_counted(sketch: &Sketch, probe: Point2D, count: u32) -> [BuiltModel; 2] {
    let refs = region_refs(sketch, &[probe]);
    let mut pattern = sketch.pattern(id(PATTERN)).unwrap().clone();
    let PatternKind::Linear { first, .. } = &mut pattern.kind else {
        panic!("a linear pattern");
    };
    first.count = count;
    [
        slot_model(sketch.clone(), refs.clone()),
        saved_before(sketch, &refs),
    ]
    .map(|mut pd| {
        assert!(pd.build().errors.is_empty());
        set_pattern(&mut pd, pattern.clone());
        pd.build()
    })
}

#[test]
fn a_region_bounded_by_removed_copies_never_becomes_the_plate() {
    let mut overlapping = plate_with_slots(6);
    let mut close = linear(6);
    let PatternKind::Linear { first, .. } = &mut close.kind else {
        panic!("a linear pattern");
    };
    first.spacing = 3.0;
    overlapping.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: close,
    });
    // The copy at 25 becomes a pad around a hole of its own.
    let mut pad = plate_with_slots(2);
    pad.points.push((
        id(91),
        SketchPoint {
            pos: Point2D::new(27.0, 20.0),
            fixed: false,
        },
    ));
    pad.entities.push((
        id(92),
        SketchEntity::Circle {
            center: id(91),
            radius: 1.0,
        },
    ));
    for (sketch, probe) in [
        (overlapping, Point2D::new(25.5, 20.0)),
        (pad, Point2D::new(26.0, 12.0)),
    ] {
        assert_eq!(region_refs(&sketch, &[probe])[0].pattern, None);
        let [new, saved] = picked_then_counted(&sketch, probe, 1);
        assert!(is_lost(&new), "{:?}", new.warnings);
        assert_eq!(new.shape.solids().len(), 0);
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert_eq!(saved.warnings.len(), 1);
    }
}

#[test]
fn a_plate_keeps_its_pick_when_one_of_eight_notches_in_its_edge_is_left() {
    let mut sketch = plate_with_slots(1);
    let center = SketchPoint {
        pos: Point2D::new(8.0, 0.0),
        fixed: false,
    };
    sketch.points.push((id(91), center));
    let notch = SketchEntity::Circle {
        center: id(91),
        radius: 3.0,
    };
    sketch.entities.push((id(92), notch));
    let mut notches = linear(8);
    notches.sources = vec![id(92)];
    let PatternKind::Linear { first, .. } = &mut notches.kind else {
        panic!("a linear pattern");
    };
    first.spacing = 12.0;
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: notches,
    });
    for built in picked_then_counted(&sketch, Point2D::new(50.0, 20.0), 1) {
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(built.warnings.len(), 1);
        let area = built.shape.volume() / DEPTH;
        let notch = 4.5 * std::f64::consts::PI;
        assert!(
            (area - (PLATE_AREA - SLOT_AREA - notch)).abs() < 1e-6,
            "{area}"
        );
    }
}

#[test]
fn a_corner_cut_out_by_a_removed_copy_never_becomes_the_plate() {
    let mut sketch = plate_with_slots(1);
    sketch.points.push((
        id(91),
        SketchPoint {
            pos: Point2D::new(70.0, 1.0),
            fixed: false,
        },
    ));
    sketch.entities.push((
        id(92),
        SketchEntity::Circle {
            center: id(91),
            radius: 5.0,
        },
    ));
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: SketchPattern::new(
            vec![id(92)],
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count: 2,
                    spacing: 30.0,
                },
                second: None,
            },
        ),
    });
    let [new, saved] = picked_then_counted(&sketch, Point2D::new(98.0, 2.0), 1);
    assert!(is_lost(&new), "{:?}", new.warnings);
    assert!(saved.errors.is_empty(), "{:?}", saved.errors);
}

#[test]
fn count_expression_adds_copies() {
    let mut pd = slot_model(plate_with_slots(2), vec![]);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("n", "5")));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: id(SKETCH),
        input: Input::SketchPattern {
            pattern: id(PATTERN),
            value: PatternValue::Count,
        },
        expression: Some(Expression::new("n", Units::default())),
        settled: None,
    });
    let step = pd.steps().iter().find(|s| s.id == id(SKETCH)).unwrap();
    let ModelingOperation::Sketch(sketch) = pd.resolve(step, &[]).unwrap().operation else {
        panic!("the step is a sketch");
    };
    assert!(sketch
        .entity(mixed_copy_id(id(PATTERN), id(31), 4))
        .is_some());
}

#[test]
fn a_parameter_changes_both_pattern_counts_together() {
    let mut sketch = Sketch::default();
    sketch.points.push((
        id(1),
        SketchPoint {
            pos: Point2D::new(0.0, 0.0),
            fixed: false,
        },
    ));
    sketch.entities.push((
        id(11),
        SketchEntity::Circle {
            center: id(1),
            radius: 1.0,
        },
    ));
    let row = |direction, count| PatternRow {
        direction,
        count,
        spacing: 5.0,
    };
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: SketchPattern::new(
            vec![id(11)],
            PatternKind::Linear {
                first: row(X_AXIS, 2),
                second: Some(row(Y_AXIS, 23)),
            },
        ),
    });
    let count = (PatternValue::Count, "n");
    let second = (PatternValue::SecondCount, "25 - n");
    for fields in [[count, second], [second, count]] {
        let mut pd = slot_model(sketch.clone(), vec![]);
        pd.apply(ModelingTransaction::SetParameter(Parameter::new("n", "2")));
        let set = |(value, text): (PatternValue, &str)| ModelingTransaction::SetExpression {
            step_id: id(SKETCH),
            input: Input::SketchPattern {
                pattern: id(PATTERN),
                value,
            },
            expression: Some(Expression::new(text, Units::default())),
            settled: None,
        };
        for field in fields {
            pd.apply(set(field));
        }
        pd.apply(ModelingTransaction::SetParameter(Parameter::new("n", "23")));
        let resolved = pd.resolve(&pd.steps()[0], &[]).unwrap();
        let ModelingOperation::Sketch(wide) = resolved.operation else {
            panic!("the step is a sketch");
        };
        assert_eq!(wide.entities.len(), 46);
        assert!(wide
            .entity(mixed_copy_id(id(PATTERN), id(11), 22))
            .is_some());
        assert!(wide
            .entity(mixed_copy_id(id(PATTERN), id(11), 2 << 16))
            .is_none());

        pd.apply(set((PatternValue::SecondCount, "n")));
        assert!(pd.resolve(&pd.steps()[0], &[]).is_err());
    }
}

#[test]
fn region_with_copies_as_holes_survives_a_count_decrease() {
    let sketch = plate_with_slots(3);
    let refs = slot_refs(&sketch, &[90.0]);
    let mut pd = slot_model(sketch, refs);
    set_count(&mut pd, 2);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn total_spread_ends_on_the_angle_and_a_full_turn_stops_one_step_short() {
    for (degrees, count) in [(180.0f64, 3), (360.0, 4)] {
        let mut sketch = Sketch::default();
        sketch.apply_change(SketchChange::AddPoint {
            id: id(1),
            point: SketchPoint {
                pos: Point2D::new(10.0, 0.0),
                fixed: false,
            },
        });
        sketch.apply_change(SketchChange::AddEntity {
            id: id(10),
            entity: SketchEntity::Circle {
                center: id(1),
                radius: 1.0,
            },
        });
        sketch.apply_change(SketchChange::SetPattern {
            id: id(PATTERN),
            pattern: SketchPattern::new(
                vec![id(10)],
                PatternKind::Circular {
                    center: ORIGIN,
                    count,
                    angle: degrees.to_radians(),
                    spread: AngleSpread::Total,
                },
            ),
        });
        let first = sketch
            .point_position(mixed_copy_id(id(PATTERN), id(1), 1))
            .unwrap();
        assert!(
            first.distance(Point2D::new(0.0, 10.0)) < 1e-9,
            "{degrees}: {first:?}"
        );
    }
}

#[test]
fn curve_drawn_from_a_removed_copy_point_goes_with_it() {
    let mut sketch = plate_with_slots(3);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(600),
        entity: SketchEntity::Line {
            start: mixed_copy_id(id(PATTERN), id(21), 2),
            end: id(1),
        },
    });
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: linear(2),
    });
    assert!(sketch.entity(id(600)).is_none());
}

#[test]
fn reference_to_a_copy_is_missing_after_its_pattern_is_deleted() {
    let sketch = plate_with_slots(3);
    let refs = slot_refs(&sketch, &[42.0]);
    let mut pd = slot_model(sketch, refs);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::DeletePattern { id: id(PATTERN) }),
    });
    let built = pd.build();
    assert!(built
        .errors
        .iter()
        .any(|e| matches!(e.error, WalkError::Profile(ProfileError::MissingRegion(_)))));
    assert!(built.shape.volume() < SLOT_AREA * DEPTH);
}

#[test]
fn copies_of_a_curve_drawn_on_a_removed_copy_go_too() {
    let mut sketch = plate_with_slots(3);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(600),
        entity: SketchEntity::Line {
            start: mixed_copy_id(id(PATTERN), id(21), 2),
            end: id(1),
        },
    });
    sketch.apply_change(SketchChange::SetPattern {
        id: id(601),
        pattern: SketchPattern::new(vec![id(600)], PatternKind::Mirror { axis: X_AXIS }),
    });
    sketch.apply_change(SketchChange::DeletePattern { id: id(PATTERN) });
    assert!(sketch.patterns.is_empty());
    assert!(sketch.entity(mixed_copy_id(id(601), id(600), 1)).is_none());
}

#[test]
fn two_directions_together_stay_within_the_instance_cap() {
    let kind = PatternKind::Linear {
        first: PatternRow {
            direction: X_AXIS,
            count: 30,
            spacing: 1.0,
        },
        second: Some(PatternRow {
            direction: Y_AXIS,
            count: 30,
            spacing: 1.0,
        }),
    };
    assert!(!kind.fits());
    assert!(kind.instances().len() < MAX_INSTANCES as usize);
}

/// The slot and a 4 x 4 square at x 16 to 20, patterned together `count` times along X.
fn slot_and_square(count: u32) -> SketchPattern {
    let mut pattern = linear(count);
    pattern.sources.extend((51..55).map(id));
    pattern
}

#[test]
fn several_sources_each_follow_the_count() {
    let mut sketch = plate_with_slots(1);
    add_rectangle(
        &mut sketch,
        41,
        51,
        Point2D::new(16.0, 32.0),
        Point2D::new(20.0, 36.0),
    );
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: slot_and_square(3),
    });
    let probes: Vec<Point2D> = [0.0, 15.0, 30.0]
        .into_iter()
        .flat_map(|dx| [Point2D::new(12.0 + dx, 20.0), Point2D::new(18.0 + dx, 34.0)])
        .collect();
    let refs = region_refs(&sketch, &probes);
    assert!(refs.iter().all(|r| r.pattern.is_some_and(|p| p.follows)));
    let mut pd = slot_model(sketch, refs);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::SetPattern {
            id: id(PATTERN),
            pattern: slot_and_square(5),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - 5.0 * (SLOT_AREA + 16.0) * DEPTH).abs() < 1e-6);
}

/// Clicks the region of `sketch` around `p` into the pattern's sources.
fn toggle_at(pattern: &mut SketchPattern, sketch: &Sketch, p: Point2D) -> bool {
    let profile = build_profile(id(SKETCH), sketch);
    let boundary = profile.region_containing(p).unwrap().key.boundary.clone();
    pattern.toggle_region(sketch, &profile, &boundary)
}

fn mirror_of(sources: Vec<Uuid>) -> SketchPattern {
    SketchPattern::new(sources, PatternKind::Mirror { axis: Y_AXIS })
}

#[test]
fn region_pick_adds_its_missing_curves_then_removes_them_all() {
    let sketch = plate_with_slots(3);
    let slot = Point2D::new(12.0, 20.0);
    let mut pattern = mirror_of(vec![id(32)]);
    assert!(toggle_at(&mut pattern, &sketch, slot));
    assert_eq!(pattern.sources, [32, 31, 33, 34].map(id));
    assert!(toggle_at(&mut pattern, &sketch, slot));
    assert!(pattern.sources.is_empty());
}

#[test]
fn region_pick_never_takes_copies() {
    let sketch = plate_with_slots(3);
    let mut pattern = mirror_of(Vec::new());
    assert!(!toggle_at(&mut pattern, &sketch, Point2D::new(27.0, 20.0)));
    assert!(toggle_at(&mut pattern, &sketch, Point2D::new(90.0, 5.0)));
    let mut sources = pattern.sources.clone();
    sources.sort_unstable();
    let mut expected: Vec<Uuid> = (11..15).chain(31..35).map(id).collect();
    expected.sort_unstable();
    assert_eq!(sources, expected);
}

#[test]
fn unpicking_a_region_keeps_the_curves_of_another_picked_region() {
    let mut sketch = Sketch::default();
    add_rectangle(
        &mut sketch,
        1,
        11,
        Point2D::new(0.0, 0.0),
        Point2D::new(20.0, 10.0),
    );
    for (point, x, y) in [(5, 10.0, 0.0), (6, 10.0, 10.0)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(point),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: id(15),
        entity: SketchEntity::Line {
            start: id(5),
            end: id(6),
        },
    });
    let (a, b) = (Point2D::new(5.0, 5.0), Point2D::new(15.0, 5.0));
    let mut pattern = mirror_of(Vec::new());
    assert!(toggle_at(&mut pattern, &sketch, a));
    assert!(toggle_at(&mut pattern, &sketch, b));
    assert!(toggle_at(&mut pattern, &sketch, a));
    let mut sources = pattern.sources.clone();
    sources.sort_unstable();
    assert_eq!(sources, [11, 12, 13, 15].map(id));
}

/// A 20 x 10 rectangle from (`x`, 0), lines 11 to 14, split at its middle by line 15 into a left and a right half.
fn split_rectangle(x: f64) -> Sketch {
    let mut sketch = Sketch::default();
    add_rectangle(
        &mut sketch,
        1,
        11,
        Point2D::new(x, 0.0),
        Point2D::new(x + 20.0, 10.0),
    );
    for (n, y) in [(5, 0.0), (6, 10.0)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(n),
            point: SketchPoint {
                pos: Point2D::new(x + 10.0, y),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: id(15),
        entity: SketchEntity::Line {
            start: id(5),
            end: id(6),
        },
    });
    sketch
}

/// Clicks the region around `p` and stores the pattern with its copies, as the pattern dialog does.
fn click_stored(pattern: &mut SketchPattern, sketch: &mut Sketch, p: Point2D) {
    toggle_at(pattern, sketch, p);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: pattern.clone(),
    });
}

#[test]
fn a_click_on_a_piece_a_copy_cuts_off_drops_the_whole_half() {
    let mut sketch = split_rectangle(-5.0);
    let mut pattern = SketchPattern::new(
        Vec::new(),
        PatternKind::Circular {
            center: ORIGIN,
            count: 2,
            angle: 90f64.to_radians(),
            spread: AngleSpread::Total,
        },
    );
    click_stored(&mut pattern, &mut sketch, Point2D::new(-3.0, 5.0));
    // The copies of the bottom and the middle line cut this corner off the middle line.
    click_stored(&mut pattern, &mut sketch, Point2D::new(-3.0, 7.0));
    assert_eq!(pattern.sources, Vec::<Uuid>::new());
}

/// A 20 x 10 rectangle, lines 11 to 14, mirrored by pattern 100, and `other` mirrored across the Y axis by pattern 200.
fn rectangle_under_another_copy(other: SketchEntity, points: &[(u128, Point2D)]) -> Sketch {
    let mut sketch = Sketch::default();
    add_rectangle(
        &mut sketch,
        1,
        11,
        Point2D::new(0.0, 0.0),
        Point2D::new(20.0, 10.0),
    );
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern: SketchPattern::new(
            (11..15).map(id).collect(),
            PatternKind::Mirror { axis: X_AXIS },
        ),
    });
    for (point, pos) in points {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(*point),
            point: SketchPoint {
                pos: *pos,
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: id(61),
        entity: other,
    });
    sketch.apply_change(SketchChange::SetPattern {
        id: id(200),
        pattern: mirror_of(vec![id(61)]),
    });
    sketch
}

#[test]
fn a_region_click_drops_a_picked_region_another_pattern_crosses_whole() {
    let sketch = rectangle_under_another_copy(
        SketchEntity::Line {
            start: id(60),
            end: id(62),
        },
        &[
            (60, Point2D::new(-10.0, -3.0)),
            (62, Point2D::new(-10.0, 13.0)),
        ],
    );
    let mut pattern = sketch.pattern(id(PATTERN)).unwrap().clone();
    assert!(toggle_at(&mut pattern, &sketch, Point2D::new(5.0, 5.0)));
    assert!(pattern.sources.is_empty(), "{:?}", pattern.sources);
}

#[test]
fn a_click_inside_another_patterns_copy_drops_the_picked_region_around_it() {
    let sketch = rectangle_under_another_copy(
        SketchEntity::Circle {
            center: id(60),
            radius: 2.0,
        },
        &[(60, Point2D::new(-10.0, 5.0))],
    );
    let mut pattern = sketch.pattern(id(PATTERN)).unwrap().clone();
    assert!(toggle_at(&mut pattern, &sketch, Point2D::new(10.0, 5.0)));
    assert!(pattern.sources.is_empty(), "{:?}", pattern.sources);
}

#[test]
fn a_count_past_the_instance_cap_holds_at_the_most_the_other_direction_leaves() {
    let mut kind = linear(3).kind;
    if let PatternKind::Linear { second, .. } = &mut kind {
        *second = Some(PatternRow {
            direction: Y_AXIS,
            count: 4,
            spacing: 10.0,
        });
    }
    assert_eq!(
        kind.capped(PatternValue::Count, 900.0),
        f64::from(MAX_INSTANCES / 4)
    );
    assert_eq!(kind.capped(PatternValue::Spacing, 900.0), 900.0);
}

/// [`plate_with_slots`] with a line from `from` to `to` that no pattern copies.
fn slots_and_line(count: u32, from: (f64, f64), to: (f64, f64)) -> Sketch {
    let mut sketch = plate_with_slots(count);
    for (point, (x, y)) in [(81, from), (82, to)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(point),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: id(83),
        entity: SketchEntity::Line {
            start: id(81),
            end: id(82),
        },
    });
    sketch
}

#[test]
fn slots_follow_the_count_when_a_line_cuts_into_one_of_them() {
    // The line ends inside the source, the second slot, or a slot only a higher count makes.
    for end in [12.0, 27.0, 57.0] {
        let sketch = slots_and_line(3, (end, 5.0), (end, 20.0));
        let probes = [11.0, 26.0, 41.0].map(|x| Point2D::new(x, 25.0));
        let refs = region_refs(&sketch, &probes);
        assert!(refs.iter().all(|r| r.pattern.is_some_and(|p| p.follows)));
        let mut pd = slot_model(sketch, refs);
        for count in [3, 5, 2, 1, 4] {
            set_count(&mut pd, count);
            assert!(
                (slot_count(&pd) - f64::from(count)).abs() < 1e-6,
                "{end}, {count}"
            );
        }
    }
}

#[test]
fn halves_of_crossing_sources_follow_the_count_when_a_line_cuts_one() {
    // A bar across each slot splits it, so its sides have pieces starting at the bar.
    let mut sketch = slots_and_line(3, (24.0, 25.0), (27.0, 25.0));
    add_rectangle(
        &mut sketch,
        51,
        61,
        Point2D::new(9.0, 18.0),
        Point2D::new(15.0, 22.0),
    );
    let mut pattern = linear(3);
    pattern.sources.extend((61..65).map(id));
    set_pattern_of(&mut sketch, pattern.clone());
    let probes = [12.0, 27.0, 42.0].map(|x| Point2D::new(x, 28.0));
    let refs = region_refs(&sketch, &probes);
    assert!(refs.iter().all(|r| r.pattern.is_some_and(|p| p.follows)));
    let mut pd = slot_model(sketch, refs);
    for count in [3, 5, 2] {
        let PatternKind::Linear { first, .. } = &mut pattern.kind else {
            panic!("a linear pattern");
        };
        first.count = count;
        set_pattern(&mut pd, pattern.clone());
        let halves = slot_count(&pd) * SLOT_AREA / 32.0;
        assert!(
            (halves - f64::from(count)).abs() < 1e-6,
            "{count}: {halves}"
        );
    }
}

fn set_pattern_of(sketch: &mut Sketch, pattern: SketchPattern) {
    sketch.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern,
    });
}

#[test]
fn slots_with_one_cut_in_pieces_keep_what_was_picked() {
    let sketch = slots_and_line(3, (20.0, 20.0), (35.0, 20.0));
    let probes =
        [(12.0, 20.0), (27.0, 25.0), (27.0, 15.0), (42.0, 20.0)].map(|(x, y)| Point2D::new(x, y));
    let refs = region_refs(&sketch, &probes);
    assert!(refs.iter().all(|r| r.pattern.is_none_or(|p| !p.follows)));
    let mut pd = slot_model(sketch, refs);
    assert!((slot_count(&pd) - 3.0).abs() < 1e-6);
    set_count(&mut pd, 5);
    assert!((slot_count(&pd) - 3.0).abs() < 1e-6);
    set_count(&mut pd, 2);
    assert!(is_lost(&pd.build()));
}

#[test]
fn a_following_slot_cut_in_pieces_later_is_missing() {
    let whole = plate_with_slots(3);
    let refs = slot_refs(&whole, &[12.0, 27.0, 42.0]);
    let pd = slot_model(slots_and_line(3, (20.0, 20.0), (35.0, 20.0)), refs);
    assert!(is_lost(&pd.build()));
}

#[test]
fn slots_saved_with_a_line_cutting_one_build_as_before() {
    let sketch = slots_and_line(3, (27.0, 5.0), (27.0, 20.0));
    let probes = [11.0, 26.0, 41.0].map(|x| Point2D::new(x, 25.0));
    let mut refs = region_refs(&sketch, &probes);
    for r in &mut refs {
        r.must_keep_half = false;
    }
    let refs = sketch.region_picks(id(SKETCH), refs);
    assert!(refs.iter().all(|r| r.pattern.is_none_or(|p| !p.follows)));
    let mut pd = slot_model(sketch, refs);
    set_count(&mut pd, 5);
    assert!((slot_count(&pd) - 3.0).abs() < 1e-6);
}

#[test]
fn the_only_region_a_tool_picks_itself_follows_the_count() {
    let mut sketch = Sketch::default();
    add_rectangle(
        &mut sketch,
        21,
        31,
        Point2D::new(10.0, 10.0),
        Point2D::new(14.0, 30.0),
    );
    set_pattern_of(&mut sketch, linear(1));
    let pick = only_region(id(SKETCH), &sketch, &NoProject).unwrap();
    let mut pd = slot_model(sketch, vec![pick]);
    set_count(&mut pd, 4);
    assert!((slot_count(&pd) - 4.0).abs() < 1e-6);
}
