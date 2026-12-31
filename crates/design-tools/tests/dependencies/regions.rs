use super::{
    cache, check, AssemblyModule, AssemblyTransaction, DataId, Expression, Fixture, Input,
    ModelingTransaction as Tx, Number, Parameter, PlanError, Units, Uuid,
};
use assembly_module::assembly::InstanceChange;
use design_tools::part_edit::check_profile_result;
use modeling_module::{
    operation::{
        extrude::{Extrude, ExtrudeMode, RegionSelection},
        pattern::{Axis, WorldAxis},
        revolve::Revolve,
        sketch::{Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint},
        ModelingChange, ModelingOperation,
    },
    profile::build_profile,
};
use project::DocumentId;
use serde_json::json;
use std::f64::consts::{PI, TAU};

const SKETCH: Uuid = Uuid::from_u128(3);
const FEATURE: Uuid = Uuid::from_u128(4);

// Two picked circles at different heights in the unit cube. The third is
// deliberately above the stock. A full turn leaves sides but no end caps.
fn circles(turn: bool, mode: ExtrudeMode) -> (Fixture, DocumentId, DataId, Parameter) {
    picked_circles(turn, mode, 1.)
}

fn picked_circles(
    turn: bool,
    mode: ExtrudeMode,
    below: f64,
) -> (Fixture, DocumentId, DataId, Parameter) {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let height = Parameter::new("height", "1 mm");
    f.part_change(data, Tx::SetParameter(height.clone()));
    f.part_change(
        data,
        Tx::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::YZ),
        ..Sketch::default()
    };
    for (id, z) in [(10, 1.5), (20, 0.25), (30, 0.75)] {
        let center = Uuid::from_u128(id);
        sketch.points.push((
            center,
            SketchPoint {
                pos: Point2D::new(0.5, z),
                fixed: false,
            },
        ));
        sketch.entities.push((
            Uuid::from_u128(id + 1),
            SketchEntity::Circle {
                center,
                radius: 0.1,
            },
        ));
    }
    let profile = build_profile(SKETCH, &sketch);
    assert_eq!(profile.regions.len(), 3);
    let picks = profile
        .regions
        .iter()
        .filter(|r| r.probe.y < below)
        .map(|r| profile.pick(r, r.probe))
        .collect();
    let regions = RegionSelection::Regions(sketch.region_picks(SKETCH, picks));
    f.step(data, 3, ModelingOperation::Sketch(sketch));
    let operation = if turn {
        ModelingOperation::Revolve(Revolve {
            sketch_id: SKETCH,
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: TAU,
            mode,
            regions,
            ..Revolve::default()
        })
    } else {
        ModelingOperation::Extrude(Extrude {
            sketch_id: SKETCH,
            picked_mode: Some(mode),
            regions,
            ..Extrude::default()
        })
    };
    f.step(data, 4, operation);
    (f, doc, data, height)
}

fn resize(f: &mut Fixture, data: DataId, height: &Parameter, size: &str) {
    f.part_change(
        data,
        Tx::SetParameter(Parameter {
            expression: Expression::new(size, Units::default()),
            ..height.clone()
        }),
    );
}

#[test]
fn each_selected_cut_must_still_remove_material_after_the_stock_shrinks() {
    for turn in [false, true] {
        let (mut f, doc, data, height) = circles(turn, ExtrudeMode::Subtract);
        let cache = cache();
        let full = f.view();
        let verify = |view, depth, holes| {
            let model = cache.built(view, data).unwrap();
            assert!(
                model.warnings.is_empty() && model.errors.is_empty(),
                "{:?} {:?}",
                model.warnings,
                model.errors
            );
            let one = if turn { PI * PI * 0.01 / 4. } else { PI * 0.01 };
            let volume: f64 = depth - holes * one;
            assert!((model.shape.volume() - volume).abs() < 1e-6);
            check_profile_result(view, data, &model, FEATURE)
        };
        verify(&full, 1., 2.).unwrap();
        resize(&mut f, data, &height, "0.5 mm");
        let shallow = f.view();
        assert!(matches!(
            verify(&shallow, 0.5, 1.),
            Err(PlanError::Design(_))
        ));
        let expected = json!({"document":doc,"kind":"profile","step":FEATURE});
        assert_eq!(
            check(&cache, &full, &shallow).introduced,
            std::slice::from_ref(&expected)
        );
        assert!(check(&cache, &shallow, &full).introduced.is_empty());
        f.part_change(data, Tx::SetParameter(Parameter::new("other", "2 mm")));
        assert!(check(&cache, &shallow, &f.view()).introduced.is_empty());
        resize(&mut f, data, &height, "0.1 mm");
        let missed = f.view();
        assert!(cache
            .built(&missed, data)
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.step == FEATURE));
        assert_eq!(check(&cache, &shallow, &missed).introduced, [expected]);
        assert!(check(&cache, &missed, &shallow).introduced.is_empty());
    }
}

#[test]
fn a_new_override_and_an_override_reset_check_the_placed_cut_privately() {
    for turn in [false, true] {
        let (mut f, _, data, height) = circles(turn, ExtrudeMode::Subtract);
        let (doc, assembly) = f.document::<AssemblyModule>();
        f.place(assembly, 50, data, 0.);
        let id = Uuid::from_u128(50);
        let cache = cache();
        let before = f.view();
        let set = |value: Option<&str>| AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetOverrides(
                value
                    .into_iter()
                    .map(|size| (height.id, Expression::new(size, Units::default())))
                    .collect(),
            ),
        };
        f.change(assembly, set(Some("0.5 mm")));
        let bad = f.view();
        let verify = |old, new| {
            let trial = check(&cache, old, new);
            assert_eq!(trial.introduced, [json!({"document":doc,"kind":"profile"})]);
            assert_eq!(
                trial.diagnostics,
                [json!({"document":doc,"severity":"error","kind":"profile","id":id})]
            );
        };
        verify(&before, &bad);
        f.change(assembly, set(Some("1.2 mm")));
        assert!(check(&cache, &bad, &f.view()).introduced.is_empty());
        resize(&mut f, data, &height, "0.5 mm");
        let long = f.view();
        f.change(assembly, set(None));
        verify(&long, &f.view());
    }
}

fn move_circle(f: &mut Fixture, data: DataId, center: u128, z: f64) {
    f.part_change(
        data,
        Tx::Edit {
            step_id: SKETCH,
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(center),
                pos: Point2D::new(0.5, z),
            }),
        },
    );
}

#[test]
fn a_resize_preserves_the_picks_but_a_different_repaired_outline_is_a_regression() {
    let (mut f, doc, data, _) = circles(false, ExtrudeMode::NewBody);
    let cache = cache();
    let before = f.view();
    move_circle(&mut f, data, 20, 0.3);
    let moved = f.view();
    assert!(check(&cache, &before, &moved).introduced.is_empty());
    move_circle(&mut f, data, 10, 0.4);
    let first = f.view();
    move_circle(&mut f, data, 10, 0.85);
    let other = f.view();
    let warning = |view| {
        let model = cache.built(view, data).unwrap();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        model
            .warnings
            .iter()
            .find(|w| w.step == FEATURE)
            .unwrap()
            .message
            .clone()
    };
    assert_eq!(warning(&first), warning(&other));
    for (old, new) in [(&moved, &first), (&first, &other)] {
        assert_eq!(
            check(&cache, old, new).introduced,
            [json!({"document":doc,"kind":"profile","step":FEATURE})]
        );
    }
    assert!(check(&cache, &other, &moved).introduced.is_empty());
}

#[test]
fn adding_material_must_not_silently_bury_one_of_the_selected_profiles() {
    let (mut f, _, data, height) = circles(false, ExtrudeMode::Add);
    resize(&mut f, data, &height, "0.1 mm");
    let cache = cache();
    let full = f.view();
    resize(&mut f, data, &height, "0.5 mm");
    let hidden = f.view();
    let model = cache.built(&hidden, data).unwrap();
    assert!(model.errors.is_empty() && model.warnings.is_empty());
    assert!(matches!(
        check_profile_result(&hidden, data, &model, FEATURE),
        Err(PlanError::Design(_))
    ));
    assert_eq!(check(&cache, &full, &hidden).introduced.len(), 1);
}

#[test]
fn exchanging_lost_picks_under_the_same_step_error_is_a_regression() {
    let (mut f, doc, data, _) = circles(false, ExtrudeMode::NewBody);
    let construction = |circle, construction| Tx::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::SetConstruction {
            id: Uuid::from_u128(circle),
            construction,
        }),
    };
    f.part_change(data, construction(21, true));
    let first = f.view();
    f.part_change(data, construction(21, false));
    f.part_change(data, construction(31, true));
    let second = f.view();
    let cache = cache();
    let a = cache.built(&first, data).unwrap();
    let b = cache.built(&second, data).unwrap();
    assert_eq!(a.errors, b.errors);
    assert_ne!(a.lost_picks, b.lost_picks);
    assert_eq!(
        check(&cache, &first, &second).introduced,
        [json!({"document":doc,"kind":"profile","step":FEATURE})]
    );
}

#[test]
fn a_new_curve_over_a_selection_cannot_silently_replace_its_name() {
    let (mut f, doc, data, _) = circles(false, ExtrudeMode::NewBody);
    let cache = cache();
    let before = f.view();
    move_circle(&mut f, data, 10, 0.25);
    let after = f.view();
    let model = cache.built(&after, data).unwrap();
    assert!(
        model.warnings.is_empty() && model.errors.is_empty(),
        "{:?} {:?}",
        model.warnings,
        model.errors
    );
    assert_eq!(
        check(&cache, &before, &after).introduced,
        [json!({"document":doc,"kind":"profile","step":FEATURE})]
    );
    assert!(check(&cache, &after, &before).introduced.is_empty());
}

#[test]
fn all_regions_keeps_its_existing_warning_behavior() {
    use modeling_module::operation::extrude::ExtrudeChange;
    let (mut f, _, data, height) = circles(false, ExtrudeMode::Subtract);
    f.part_change(
        data,
        Tx::Edit {
            step_id: FEATURE,
            change: ModelingChange::Extrude(ExtrudeChange::SetRegions(RegionSelection::All)),
        },
    );
    let cache = cache();
    let before = f.view();
    resize(&mut f, data, &height, "0.1 mm");
    let trial = check(&cache, &before, &f.view());
    assert!(trial.introduced.is_empty());
    assert_eq!(trial.diagnostics[0]["severity"], "warning");
}

fn cut_regions(sketch: Sketch, count: usize) -> (Fixture, DataId) {
    let mut f = Fixture::new();
    let (_, data) = f.part(0.);
    let profile = build_profile(SKETCH, &sketch);
    assert_eq!(profile.regions.len(), count);
    let picks = profile
        .regions
        .iter()
        .map(|r| profile.pick(r, r.probe))
        .collect();
    let regions = RegionSelection::Regions(sketch.region_picks(SKETCH, picks));
    f.step(data, 3, ModelingOperation::Sketch(sketch));
    let before = f.view();
    f.step(
        data,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: SKETCH,
            picked_mode: Some(ExtrudeMode::Subtract),
            regions,
            ..Extrude::default()
        }),
    );
    let after = f.view();
    let cache = cache();
    let model = cache.built(&after, data).unwrap();
    check_profile_result(&after, data, &model, FEATURE).unwrap();
    assert!(check(&cache, &before, &after).introduced.is_empty());
    (f, data)
}

#[test]
fn adjacent_picks_share_one_cut_even_if_one_half_lies_outside_the_stock() {
    // The top half of this rectangle is above the unit cube in Y.
    let mut sketch = Sketch::default();
    for (id, x, y) in [
        (1, 0.2, 0.6),
        (2, 0.8, 0.6),
        (3, 0.8, 1.),
        (4, 0.8, 1.4),
        (5, 0.2, 1.4),
        (6, 0.2, 1.),
    ] {
        sketch.points.push((
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
    }
    for (id, a, b) in [
        (11, 1, 2),
        (12, 2, 3),
        (13, 3, 4),
        (14, 4, 5),
        (15, 5, 6),
        (16, 6, 1),
        (17, 3, 6),
    ] {
        sketch.entities.push((
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(a),
                end: Uuid::from_u128(b),
            },
        ));
    }
    let (f, data) = cut_regions(sketch, 2);
    let model = cache().built(&f.view(), data).unwrap();
    assert!((model.shape.volume() - 0.76).abs() < 1e-6);
}

fn row(count: u32, spacing: f64) -> SketchChange {
    use modeling_module::operation::{
        sketch::X_AXIS,
        sketch_pattern::{PatternKind, PatternRow, SketchPattern},
    };
    SketchChange::SetPattern {
        id: Uuid::from_u128(20),
        pattern: SketchPattern::new(
            vec![Uuid::from_u128(11)],
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count,
                    spacing,
                },
                second: None,
            },
        ),
    }
}

fn patterned_cuts(count: u32, spacing: f64) -> (Fixture, DataId) {
    use modeling_module::operation::Operation;
    let center = Uuid::from_u128(10);
    let circle = Uuid::from_u128(11);
    let mut sketch = Sketch {
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.2, 0.5),
                fixed: false,
            },
        )],
        entities: vec![(
            circle,
            SketchEntity::Circle {
                center,
                radius: 0.05,
            },
        )],
        ..Sketch::default()
    };
    sketch.apply_change(row(count, spacing));
    cut_regions(sketch, count as usize)
}

fn resize_row(count: u32, spacing: f64) -> Tx {
    Tx::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(row(count, spacing)),
    }
}

#[test]
fn a_pick_that_follows_a_sketch_pattern_checks_the_current_members_once_each() {
    let (mut f, data) = patterned_cuts(3, 0.3);
    let cache = cache();
    let initial = f.view();
    f.part_change(data, resize_row(2, 0.3));
    let two = f.view();
    assert!(check(&cache, &initial, &two).introduced.is_empty());
    assert!(check(&cache, &two, &initial).introduced.is_empty());
    f.part_change(data, resize_row(4, 0.3));
    let four = f.view();
    let model = cache.built(&four, data).unwrap();
    assert!(model.warnings.is_empty() && model.errors.is_empty());
    let trial = check(&cache, &initial, &four);
    assert_eq!(trial.introduced.len(), 1);
    assert_eq!(trial.diagnostics.len(), 1);
    assert_eq!(trial.diagnostics[0]["kind"], "profile");
}

fn split_circle(f: &mut Fixture, data: DataId, id: u128, x: f64) {
    let mut draw = |change| {
        f.part_change(
            data,
            Tx::Edit {
                step_id: SKETCH,
                change: ModelingChange::Sketch(change),
            },
        )
    };
    let start = Uuid::from_u128(id);
    let end = Uuid::from_u128(id + 1);
    for (id, y) in [(start, 0.4), (end, 0.6)] {
        draw(SketchChange::AddPoint {
            id,
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: true,
            },
        });
    }
    draw(SketchChange::AddEntity {
        id: Uuid::from_u128(id + 2),
        entity: SketchEntity::Line { start, end },
    });
}

#[test]
fn a_second_missing_member_of_a_followed_pattern_changes_the_cut() {
    let (mut f, data) = patterned_cuts(3, 0.3);
    split_circle(&mut f, data, 30, 0.2);
    let one = f.view();
    split_circle(&mut f, data, 40, 0.5);
    let two = f.view();
    let cache = cache();
    let a = cache.built(&one, data).unwrap();
    let b = cache.built(&two, data).unwrap();
    assert_eq!(a.errors.len(), 1);
    assert_eq!(a.errors, b.errors);
    assert!(a.lost_picks.is_empty() && b.lost_picks.is_empty());
    assert!((b.shape.volume() - a.shape.volume() - PI * 0.05 * 0.05).abs() < 1e-8);
    let trial = check(&cache, &one, &two);
    assert_eq!(trial.introduced.len(), 1);
    assert_eq!(trial.introduced[0]["kind"], "profile");
    assert_eq!(trial.introduced[0]["step"], json!(FEATURE));
    assert!(check(&cache, &two, &one).introduced.is_empty());

    // Restore only the first member. The loss count now matches the
    // earlier view, but a different circle is missing.
    f.part_change(
        data,
        Tx::Edit {
            step_id: SKETCH,
            change: ModelingChange::Sketch(SketchChange::SetConstruction {
                id: Uuid::from_u128(32),
                construction: true,
            }),
        },
    );
    let other = f.view();
    assert!(check(&cache, &two, &other).introduced.is_empty());
    assert_eq!(check(&cache, &one, &other).introduced, trial.introduced);
}

#[test]
fn a_missing_new_member_is_identified_even_without_a_stored_pick_of_its_own() {
    for originals_lost in [false, true] {
        let (mut f, data) = patterned_cuts(2, 0.15);
        f.part_change(data, resize_row(5, 0.15));
        // The walk can still use the remaining copies with both original
        // members missing. Neither has a direct hit in the region lookup.
        if originals_lost {
            split_circle(&mut f, data, 50, 0.2);
            split_circle(&mut f, data, 60, 0.35);
        }
        split_circle(&mut f, data, 30, 0.5);
        let one = f.view();
        split_circle(&mut f, data, 40, 0.8);
        let two = f.view();
        let cache = cache();
        let a = cache.built(&one, data).unwrap();
        let b = cache.built(&two, data).unwrap();
        assert_eq!(a.errors.len(), 1);
        assert_eq!(a.errors, b.errors);
        assert!(a.lost_picks.is_empty() && b.lost_picks.is_empty());
        assert!((b.shape.volume() - a.shape.volume() - PI * 0.05 * 0.05).abs() < 1e-8);
        let trial = check(&cache, &one, &two);
        assert_eq!(trial.introduced.len(), 1);
        assert_eq!(trial.introduced[0]["kind"], "profile");
        f.part_change(data, resize_row(4, 0.15));
        let reduced = f.view();
        assert!(check(&cache, &two, &reduced).introduced.is_empty());
        assert!(check(&cache, &one, &reduced).introduced.is_empty());
    }
}

#[test]
fn surviving_copies_must_still_cut_when_both_original_picks_are_missing() {
    let (mut f, data) = patterned_cuts(2, 0.3);
    f.part_change(data, resize_row(3, 0.3));
    split_circle(&mut f, data, 30, 0.2);
    split_circle(&mut f, data, 40, 0.5);
    let three = f.view();
    // The third circle at 0.8 cuts. The fourth at 1.1 misses the cube.
    f.part_change(data, resize_row(4, 0.3));
    let four = f.view();
    let cache = cache();
    let a = cache.built(&three, data).unwrap();
    let b = cache.built(&four, data).unwrap();
    assert_eq!(a.errors.len(), 1);
    assert_eq!(a.errors, b.errors);
    assert!(a.warnings.is_empty() && b.warnings.is_empty());
    assert!((b.shape.volume() - a.shape.volume()).abs() < 1e-8);
    let trial = check(&cache, &three, &four);
    assert_eq!(trial.introduced.len(), 1);
    assert_eq!(trial.introduced[0]["kind"], "profile");
    assert!(check(&cache, &four, &three).introduced.is_empty());
}

#[test]
fn an_existing_lost_pick_does_not_hide_a_second_missed_cut() {
    for turn in [false, true] {
        let (mut f, doc, data, height) = picked_circles(turn, ExtrudeMode::Subtract, 1.8);
        resize(&mut f, data, &height, "1.8 mm");
        let cache = cache();
        assert!(cache.built(&f.view(), data).unwrap().errors.is_empty());
        f.part_change(
            data,
            Tx::Edit {
                step_id: SKETCH,
                change: ModelingChange::Sketch(SketchChange::SetConstruction {
                    id: Uuid::from_u128(11),
                    construction: true,
                }),
            },
        );
        let two = f.view();
        resize(&mut f, data, &height, "0.5 mm");
        let one = f.view();
        let a = cache.built(&two, data).unwrap();
        let b = cache.built(&one, data).unwrap();
        assert!(!a.errors.is_empty());
        assert_eq!(a.lost_picks.len(), 1);
        assert_eq!(a.lost_picks, b.lost_picks);
        assert_eq!(a.errors, b.errors);
        assert!(a.warnings.is_empty() && b.warnings.is_empty());
        assert_eq!(
            check(&cache, &two, &one).introduced,
            [json!({"document":doc,"kind":"profile","step":FEATURE})]
        );
        assert!(check(&cache, &one, &two).introduced.is_empty());
    }
}

fn section(radii: &[f64]) -> Sketch {
    let center = Uuid::from_u128(10);
    Sketch {
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.5, 0.5),
                fixed: true,
            },
        )],
        entities: (11..)
            .zip(radii)
            .map(|(id, &radius)| (Uuid::from_u128(id), SketchEntity::Circle { center, radius }))
            .collect(),
        ..Sketch::default()
    }
}

fn selected_extrude(sketch: &Sketch, mode: ExtrudeMode) -> ModelingOperation {
    use modeling_module::operation::extrude::ExtrudeExtent;
    let profile = build_profile(SKETCH, sketch);
    let at = Point2D::new(0.8, 0.5);
    let area = profile.region_containing(at).unwrap();
    ModelingOperation::Extrude(Extrude {
        sketch_id: SKETCH,
        picked_mode: Some(mode),
        extent: ExtrudeExtent::Blind { depth: 0.5 },
        regions: RegionSelection::Regions(vec![profile.pick(area, area.probe)]),
        owns_faces: mode == ExtrudeMode::NewBody,
        ..Extrude::default()
    })
}

#[test]
fn a_chord_in_the_bore_splits_fragments_without_changing_the_selected_ring() {
    let mut f = Fixture::new();
    let (_, data) = f.document::<modeling_module::ModelingModule>();
    let mut ring = section(&[0.4, 0.2]);
    let start = Uuid::from_u128(20);
    let end = Uuid::from_u128(21);
    for (id, x) in [(start, 0.3), (end, 0.7)] {
        ring.points.push((
            id,
            SketchPoint {
                pos: Point2D::new(x, 0.5),
                fixed: true,
            },
        ));
    }
    let body = selected_extrude(&ring, ExtrudeMode::NewBody);
    f.step(data, 3, ModelingOperation::Sketch(ring));
    f.step(data, 4, body);
    let before = f.view();
    f.part_change(
        data,
        Tx::Edit {
            step_id: SKETCH,
            change: ModelingChange::Sketch(SketchChange::AddEntity {
                id: Uuid::from_u128(22),
                entity: SketchEntity::Line { start, end },
            }),
        },
    );
    let after = f.view();
    let cache = cache();
    let a = cache.built(&before, data).unwrap();
    let b = cache.built(&after, data).unwrap();
    assert!(b.warnings.is_empty() && b.errors.is_empty());
    assert!((a.shape.volume() - b.shape.volume()).abs() < 1e-8);
    check_profile_result(&after, data, &b, FEATURE).unwrap();
    assert!(check(&cache, &before, &after).introduced.is_empty());
    assert!(check(&cache, &after, &before).introduced.is_empty());
}

#[test]
fn removing_or_suppressing_an_oversized_desktop_pick_is_a_repair() {
    use modeling_module::persistent_data::Delete;
    let mut f = Fixture::new();
    let (_, data) = f.part(0.);
    let mut sketch = section(&[0.4]);
    sketch.points.extend((0..256_u32).map(|i| {
        (
            Uuid::from_u128(100 + u128::from(i)),
            SketchPoint {
                pos: Point2D::new(f64::from(i), 2.),
                fixed: true,
            },
        )
    }));
    let cut = selected_extrude(&sketch, ExtrudeMode::Subtract);
    f.step(data, 3, ModelingOperation::Sketch(sketch));
    f.step(data, 4, cut);
    let before = f.view();
    let cache = cache();
    f.part_change(
        data,
        Tx::Suppress {
            step_id: FEATURE,
            suppressed: true,
        },
    );
    let off = f.view();
    assert!(check(&cache, &before, &off).introduced.is_empty());
    assert!(matches!(
        super::report(&cache, &off, &before).unwrap_err(),
        super::DependencyError::Plan(e) if e.is_too_large()
    ));
    f.part_change(
        data,
        Tx::Delete(Delete {
            id: FEATURE,
            name: "Step 4".to_owned(),
        }),
    );
    assert!(check(&cache, &before, &f.view()).introduced.is_empty());
}

#[test]
fn adding_a_plug_that_fills_a_closed_cavity_has_volume_but_no_surviving_faces() {
    let mut f = Fixture::new();
    let (_, data) = f.part(0.);
    let mut sketch = section(&[0.4]);
    sketch.plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 0.25,
    };
    let cut = selected_extrude(&sketch, ExtrudeMode::Subtract);
    let plug = selected_extrude(&sketch, ExtrudeMode::Add);
    f.step(data, 3, ModelingOperation::Sketch(sketch));
    f.step(data, 4, cut);
    let before = f.view();
    f.step(data, 5, plug.clone());
    let after = f.view();
    let cache = cache();
    let a = cache.built(&before, data).unwrap();
    let b = cache.built(&after, data).unwrap();
    let id = Uuid::from_u128(5);
    assert!(b.warnings.is_empty() && b.errors.is_empty());
    assert!(b.body_of_steps(&[id]).is_none());
    assert!((b.shape.volume() - a.shape.volume() - PI * 0.08).abs() < 1e-8);
    check_profile_result(&after, data, &b, id).unwrap();
    assert!(check(&cache, &before, &after).introduced.is_empty());

    // The same plug cannot add that volume a second time.
    f.step(data, 6, plug);
    let again = f.view();
    let unchanged = cache.built(&again, data).unwrap();
    assert!((unchanged.shape.volume() - b.shape.volume()).abs() < 1e-8);
    assert!(check_profile_result(&again, data, &unchanged, Uuid::from_u128(6)).is_err());
}
