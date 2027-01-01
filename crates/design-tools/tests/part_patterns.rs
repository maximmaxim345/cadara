#![cfg(not(target_arch = "wasm32"))]

#[path = "common/budget.rs"]
mod budget;

use budget::{check_budget, check_budget_with_host};
use design_tools::{
    commands::part_edit::{Edit, MAX_PATTERN_COUNT},
    part_edit::{check_result, plan},
    sketch_edit, PlanError,
};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    occurrence::Occurrence,
    operation::{
        pattern::{Axis, Pattern, PatternSource, WorldAxis},
        sketch::{Plane, SketchConstraint, SketchPlane},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, Create, LostPick, ModelingTransaction as Tx, PersistentData},
    step_error::ListPick,
    topo::name::{NameTag, SubshapeKind, TopoName},
};
use module::DataSection;
use serde_json::{json, Value};
use std::f64::consts::PI;
use uuid::Uuid;

fn edit(input: Value) -> Edit {
    serde_json::from_value(input).unwrap()
}

fn apply(part: &mut PersistentData, input: Value) -> Uuid {
    let (writes, id, _) = plan(part, &part.build(), &edit(input), Uuid::new_v4()).unwrap();
    for tx in writes {
        part.apply(tx);
    }
    id
}

fn draw(part: &mut PersistentData, seed: Uuid, input: Value) {
    let input = serde_json::from_value(input).unwrap();
    let (writes, _, _) = sketch_edit::plan(part, &part.build(), &input, seed).unwrap();
    for tx in writes {
        part.apply(tx);
    }
}

fn outline(part: &mut PersistentData) -> Uuid {
    let sketch = Uuid::new_v4();
    draw(
        part,
        sketch,
        json!({"action":"create","plane":"xy","name":"Outline"}),
    );
    sketch
}

fn block(part: &mut PersistentData, center: [f64; 2], width: f64, depth: f64, mode: &str) -> Uuid {
    let sketch = outline(part);
    draw(
        part,
        Uuid::new_v4(),
        json!({"action":"rectangle","sketch":sketch,"anchor":"center",
        "xy_mm":center,"width_mm":width,"height_mm":width}),
    );
    apply(
        part,
        json!({"action":"extrude","name":"Block","sketch":sketch,"mode":mode,"depth_mm":depth}),
    )
}

fn plate() -> PersistentData {
    let mut part = PersistentData::default();
    block(&mut part, [0., 0.], 40., 5., "new_body");
    part
}

fn bore(part: &mut PersistentData, at: [f64; 2]) -> Uuid {
    apply(
        part,
        json!({"action":"through_hole","name":"Bore","centers_mm":[at],
        "plane":"xy","diameter_mm":4}),
    )
}

fn pattern(part: &mut PersistentData, source: Uuid, mut input: Value) -> Uuid {
    input["name"] = json!("Copies");
    input["step"] = json!({"ref":"source"});
    let mut command = edit(input);
    assert!(command.valid());
    assert!(!command.clone().resolve(|_| None));
    assert!(command.resolve(|alias| (alias == "source").then_some(source)));
    let model = part.build();
    let seed = Uuid::new_v4();
    let (writes, id, result) = plan(part, &model, &command, seed).unwrap();
    assert_eq!(seed, id);
    assert_eq!(result, json!({"object":seed}));
    assert_eq!(writes, plan(part, &model, &command, seed).unwrap().0);
    let [Tx::Create(created)] = writes.as_slice() else {
        panic!("A pattern appends exactly one step.");
    };
    assert_eq!(created.id, id);
    assert_eq!(created.name, "Copies");
    assert!(created.joins_touching && created.before.is_none() && created.folder.is_none());
    assert!(created.part_number.is_some());
    assert!(matches!(created.operation, ModelingOperation::Pattern(_)));
    // Replay the serialized transaction, including all topology names in the body ID.
    let bytes = serde_json::to_vec(&writes[0]).unwrap();
    part.apply(serde_json::from_slice(&bytes).unwrap());
    id
}

fn built(part: &PersistentData, pattern: Uuid, count: u32) -> BuiltModel {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    check_result(&model, pattern, count).unwrap();
    assert!(model
        .bodies
        .iter()
        .all(|body| body.shape.is_valid() && body.shape.is_closed_solid()));
    model
}

fn close(got: f64, expected: f64) {
    assert!((got - expected).abs() < 1e-6, "{got} vs {expected}");
}

#[test]
fn the_bolt_circle_copies_the_bore_once_per_position_and_follows_its_diameter() {
    let mut part = plate();
    let hole = bore(&mut part, [10., 0.]);
    let ring = pattern(
        &mut part,
        hole,
        json!({"action":"circular_pattern","source":"feature",
        "axis":"z","count":4,"angle_deg":360}),
    );
    assert_eq!(
        part.steps().last().unwrap().operation,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![hole]),
            axis: Axis::world(WorldAxis::Z),
            count: 4,
            angle: 2. * PI,
        })
    );
    for diameter in [4., 6.] {
        if diameter > 4. {
            apply(
                &mut part,
                json!({"action":"number","step":hole,"field":"diameter","unit":"mm","value":diameter}),
            );
        }
        let model = built(&part, ring, 4);
        assert!(check_result(&model, ring, 3).is_err());
        assert!(check_result(&model, ring, 5).is_err());
        assert_eq!(model.bodies.len(), 1);
        close(
            model.shape.volume(),
            5. * (1600. - PI * diameter * diameter),
        );
        let mut walls = Vec::new();
        for (name, live) in model.names.named() {
            if name.step != ring || name.kind != SubshapeKind::Face {
                continue;
            }
            if let NameTag::PatternInstance { index } = name.tag {
                assert_eq!(name.parents[0].step, hole);
                assert!(matches!(name.parents[0].tag, NameTag::HoleWall { .. }));
                let [x, y, _] = live[0].fingerprint.centroid;
                let [cx, cy] = [[0., 10.], [-10., 0.], [0., -10.]][index as usize - 1];
                close(x, cx);
                close(y, cy);
                walls.push(index);
            }
        }
        walls.sort_unstable();
        assert_eq!(walls, [1, 2, 3]);
    }
}

#[test]
fn a_partial_turn_includes_its_end_and_keeps_the_input_precision() {
    let mut part = PersistentData::default();
    let original = block(&mut part, [8., 0.], 2., 3., "new_body");
    let angle = 123.456_789_012_345_f64;
    let ring = pattern(
        &mut part,
        original,
        json!({"action":"circular_pattern","source":"body",
        "axis":"z","count":3,"angle_deg":angle}),
    );
    let model = built(&part, ring, 3);
    let ModelingOperation::Pattern(Pattern::Circular { angle: radians, .. }) =
        &part.steps().last().unwrap().operation
    else {
        panic!("Expected a circular pattern.");
    };
    assert_eq!(radians.to_bits(), angle.to_radians().to_bits());
    let last = model
        .bodies
        .iter()
        .find(|b| b.shape.exact_box().unwrap().1[0] < 0.)
        .unwrap();
    let [x, y, _] = last.shape.measures().unwrap().center;
    close(x, 8. * angle.to_radians().cos());
    close(y, 8. * angle.to_radians().sin());
}

#[test]
fn a_row_keeps_the_complete_body_id_and_leaves_the_other_body_alone() {
    let mut part = PersistentData::default();
    let original = block(&mut part, [0., 0.], 4., 2., "new_body");
    block(&mut part, [-20., 0.], 2., 2., "new_body");
    let before = part.build();
    let id = &before.bodies[0].id;
    assert_eq!(id.step, original);
    assert!(id.seed.is_some());
    let spacing = 12.345_678_912_3;
    let row = pattern(
        &mut part,
        original,
        json!({"action":"linear_pattern","source":"body",
        "axis":"y","count":3,"spacing_mm":spacing}),
    );
    assert_eq!(
        part.steps().last().unwrap().operation,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Bodies {
                bodies: vec![id.clone()],
                new_body: true
            },
            direction: Axis::world(WorldAxis::Y),
            count: 3,
            spacing,
            second: None,
        })
    );
    let model = built(&part, row, 3);
    assert_eq!(model.bodies.len(), 4);
    for b in &before.bodies {
        assert_eq!(model.body(&b.id).unwrap().id, b.id);
    }
    close(model.shape.volume(), 104.);
    let mut y = Vec::new();
    for b in model.bodies.iter().filter(|b| b.id.step == row) {
        assert_eq!(model.came_from(&b.id), Some(id));
        y.push(b.shape.exact_box().unwrap().0[1]);
    }
    y.sort_by(f64::total_cmp);
    close(y[0], spacing - 2.);
    close(y[1], 2. * spacing - 2.);
    let ambiguous =
        edit(json!({"action":"mirror","name":"Reflect","step":row,"source":"body","plane":"xz"}));
    assert!(matches!(
        plan(&part, &model, &ambiguous, Uuid::new_v4()),
        Err(PlanError::Design(_))
    ));
    let mut incomplete = model;
    incomplete.bodies.clear();
    assert_eq!(check_result(&incomplete, row, 3), Err(PlanError::Failed));
}

#[test]
fn a_mirrored_body_stays_separate_while_a_mirrored_boss_joins_the_plate() {
    let mut part = PersistentData::default();
    let block_id = block(&mut part, [7., 0.], 4., 2., "new_body");
    let pair = pattern(
        &mut part,
        block_id,
        json!({"action":"mirror","source":"body","plane":"yz"}),
    );
    let model = built(&part, pair, 2);
    assert_eq!(model.bodies.len(), 2);
    close(model.bodies[1].shape.exact_box().unwrap().0[0], -9.);
    let mut part = plate();
    let boss = block(&mut part, [0., 7.], 4., 8., "add");
    let pair = pattern(
        &mut part,
        boss,
        json!({"action":"mirror","source":"feature","plane":"xz"}),
    );
    assert_eq!(
        part.steps().last().unwrap().operation,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Features(vec![boss]),
            plane: SketchPlane::World(Plane::XZ),
        })
    );
    let model = built(&part, pair, 2);
    assert_eq!(model.bodies.len(), 1);
    close(model.shape.volume(), 8000. + 2. * 16. * 3.);
}

fn mirror(step: Uuid, source: &str) -> Edit {
    edit(json!({"action":"mirror","name":"Pair","step":step,"source":source,"plane":"yz"}))
}

fn reject(part: &PersistentData, model: &BuiltModel, input: &Edit) -> PlanError {
    plan(part, model, input, Uuid::new_v4()).unwrap_err()
}

#[test]
fn a_missing_suppressed_consumed_or_recursive_feature_cannot_be_picked() {
    let mut part = plate();
    let sketch = part.steps()[0].id;
    let hole = bore(&mut part, [8., 0.]);
    let mut failed = part.clone();
    failed.apply(Tx::Suppress {
        step_id: sketch,
        suppressed: true,
    });
    let incomplete = failed.build();
    assert!(!incomplete.errors.is_empty());
    assert_eq!(
        reject(&failed, &incomplete, &mirror(hole, "feature")),
        PlanError::Design(
            "\"Block\": The sketch of this extrude was deleted. Pick other profiles.".into()
        )
    );
    let at = part.build();
    let why = |part, model, step| reject(part, model, &mirror(step, "feature")).to_string();
    assert_eq!(
        why(&part, &at, sketch),
        "step is a sketch, which a pattern of features cannot copy. Give the Extrude, Revolve or other step made from it."
    );
    assert_eq!(reject(&part, &at, &mirror(hole, "body")), PlanError::Stale);
    assert_eq!(
        reject(&part, &at, &mirror(Uuid::new_v4(), "feature")),
        PlanError::Stale
    );
    for seed in [hole, Uuid::nil()] {
        assert_eq!(
            plan(&part, &at, &mirror(hole, "feature"), seed).unwrap_err(),
            PlanError::Invalid
        );
    }
    let mut off = part.clone();
    off.apply(Tx::Suppress {
        step_id: hole,
        suppressed: true,
    });
    let unbuilt = off.build();
    assert_eq!(
        why(&off, &unbuilt, hole),
        "step is suppressed. Turn it on with suppress before copying it."
    );
    let mut filled = part.clone();
    block(&mut filled, [8., 0.], 6., 5., "add");
    let full = filled.build();
    assert!(full.errors.is_empty());
    assert!(full.face_of_step(hole).is_none());
    assert_eq!(
        why(&filled, &full, hole),
        "No face of this step is left in the finished Part, so it cannot be picked. Copy the whole body with source body, or give the step whose faces are left."
    );
    let pair = pattern(
        &mut part,
        hole,
        json!({"action":"mirror","source":"feature","plane":"yz"}),
    );
    let after = built(&part, pair, 2);
    assert!(after.face_of_step(pair).is_some());
    // The dialog copies a pattern like any other feature.
    plan(&part, &after, &mirror(pair, "feature"), Uuid::new_v4()).unwrap();
}

#[test]
fn builds_with_previews_occurrences_or_lost_picks_are_unavailable() {
    let part = plate();
    let source = part.steps()[1].id;
    let complete = part.build();
    let check = |model: &BuiltModel| {
        for kind in ["feature", "body"] {
            assert_eq!(
                reject(&part, model, &mirror(source, kind)),
                PlanError::Failed
            );
        }
    };
    let mut model = complete.clone();
    model.preview = Some(Default::default());
    check(&model);
    let mut model = complete.clone();
    model.unpreviewed_bodies = Some(model.bodies.clone());
    check(&model);
    let mut model = complete.clone();
    model.lost_picks.push(LostPick {
        step: source,
        pick: ListPick::Step(Uuid::new_v4()),
        suppressed: false,
    });
    check(&model);
    let mut model = complete.clone();
    model.occurrences.push(Occurrence {
        id: Uuid::new_v4(),
        data: project::DataId::from_uuid(Uuid::new_v4()),
        source: complete.into(),
        drawn: None,
        placement: nalgebra::Isometry3::identity(),
        grounded: true,
        shown: true,
        file_color: None,
        copy: None,
        document: None,
    });
    check(&model);
}

#[test]
fn coincident_or_partial_results_are_rejected_after_rebuilding() {
    let mut part = plate();
    let plate = part.steps()[1].id;
    let pair = pattern(
        &mut part,
        plate,
        json!({"action":"mirror","source":"body","plane":"yz"}),
    );
    let unchanged = part.build();
    assert!(unchanged.errors.is_empty());
    assert_eq!(unchanged.bodies.len(), 1);
    assert!(unchanged.notes.iter().any(|n| n.step == pair));
    assert!(matches!(
        check_result(&unchanged, pair, 2),
        Err(PlanError::Design(_))
    ));

    let mut part = PersistentData::default();
    block(&mut part, [0., 0.], 40., 5., "new_body");
    let hole = bore(&mut part, [0., 0.]);
    let row = pattern(
        &mut part,
        hole,
        json!({"action":"linear_pattern","source":"feature",
        "axis":"x","count":3,"spacing_mm":14}),
    );
    let short = part.build();
    assert!(short.errors.is_empty());
    assert!(short.warnings.iter().any(|w| w.step == row));
    close(short.shape.volume(), 5. * (1600. - 8. * PI));
    assert!(matches!(
        check_result(&short, row, 3),
        Err(PlanError::Design(_))
    ));
}

#[test]
fn even_a_silent_missing_copy_must_leave_evidence_on_the_result() {
    let mut part = plate();
    let boss = block(&mut part, [-10., 0.], 4., 7., "add");
    block(&mut part, [0., 0.], 6., 8., "add");
    let row = pattern(
        &mut part,
        boss,
        json!({"action":"linear_pattern","source":"feature",
        "axis":"x","count":3,"spacing_mm":10}),
    );
    let model = part.build();
    assert!(model.errors.is_empty() && model.warnings.is_empty() && model.notes.is_empty());
    close(model.shape.volume(), 8000. + 2. * 16. * 2. + 36. * 3.);
    assert!(matches!(
        check_result(&model, row, 3),
        Err(PlanError::Design(_))
    ));
}

#[test]
fn numbers_formulas_and_parameter_changes_cannot_raise_the_count_over_the_limit() {
    let mut part = plate();
    let id = part.steps()[1].id;
    let row = pattern(
        &mut part,
        id,
        json!({"action":"linear_pattern","source":"body",
        "axis":"x","count":2,"spacing_mm":50}),
    );
    let input = |n: u32| {
        edit(json!({"action":"number","step":row,"field":"count","unit":"count","value":n}))
    };
    let model = built(&part, row, 2);
    assert!(plan(&part, &model, &input(MAX_PATTERN_COUNT), Uuid::new_v4()).is_ok());
    assert!(reject(&part, &model, &input(MAX_PATTERN_COUNT + 1)).is_too_large());
    let link = |text: &str| {
        json!({"action":"expression","step":row,"field":"count",
        "unit":"count","expression":text})
    };
    let parameter = apply(
        &mut part,
        json!({"action":"add_parameter","name":"copies","expression":"3"}),
    );
    assert!(reject(&part, &part.build(), &edit(link("copies * 12"))).is_too_large());
    apply(&mut part, link("copies"));
    let model = built(&part, row, 3);
    let change = edit(json!({"action":"edit_parameter","parameter":parameter,"expression":"33"}));
    assert!(reject(&part, &model, &change).is_too_large());
}

#[test]
fn the_linear_span_limit_survives_count_spacing_and_parameter_changes() {
    let mut part = plate();
    let original = part.steps()[1].id;
    let row = pattern(
        &mut part,
        original,
        json!({"action":"linear_pattern","source":"body",
        "axis":"x","count":3,"spacing_mm":500000}),
    );
    let model = built(&part, row, 3);
    let set = |field: &str, unit: &str, value: f64| {
        edit(json!({"action":"number","step":row,"field":field,"unit":unit,"value":value}))
    };
    let four = set("count", "count", 4.);
    for (outside, span) in [
        (set("spacing", "mm", 600_000.), 1_200_000),
        (four, 1_500_000),
    ] {
        let PlanError::Limit(limit) = reject(&part, &model, &outside) else {
            panic!("Expected a limit");
        };
        assert_eq!((limit.most, limit.needs), (1_000_000, Some(span)));
        assert_eq!(limit.step, Some(row));
    }
    for tiny in [-1., 0.0009] {
        let refused = reject(&part, &model, &set("spacing", "mm", tiny));
        assert!(matches!(refused, PlanError::Design(_)), "{refused}");
    }

    let pitch = apply(
        &mut part,
        json!({"action":"add_parameter","name":"pitch","expression":"400000 mm"}),
    );
    apply(
        &mut part,
        json!({"action":"expression","step":row,"field":"spacing","unit":"mm","expression":"pitch"}),
    );
    let model = built(&part, row, 3);
    let change =
        |value: &str| edit(json!({"action":"edit_parameter","parameter":pitch,"expression":value}));
    assert!(plan(&part, &model, &change("500000 mm"), Uuid::new_v4()).is_ok());
    assert!(reject(&part, &model, &change("600000 mm")).is_too_large());
}

#[test]
fn sweep_limits_match_creation_after_numeric_and_formula_edits() {
    let mut part = PersistentData::default();
    let original = block(&mut part, [8., 0.], 2., 3., "new_body");
    let ring = pattern(
        &mut part,
        original,
        json!({"action":"circular_pattern","source":"body","axis":"z","count":3,"angle_deg":180}),
    );
    let model = built(&part, ring, 3);
    let change = |degrees: f64| {
        edit(json!({"action":"number","step":ring,"field":"angle","unit":"deg","value":degrees}))
    };
    for valid in [0.001, 360.] {
        assert!(plan(&part, &model, &change(valid), Uuid::new_v4()).is_ok());
    }
    for invalid in [-90., 0.0009] {
        let refused = reject(&part, &model, &change(invalid));
        assert!(matches!(refused, PlanError::Design(_)), "{refused}");
    }
    let negative = edit(
        json!({"action":"expression","step":ring,"field":"angle","unit":"deg","expression":"-30 deg"}),
    );
    assert!(matches!(
        reject(&part, &model, &negative),
        PlanError::Design(_)
    ));
}

#[test]
fn every_region_of_a_sketch_cut_counts_towards_the_copy_limit() {
    let mut part = plate();
    let sketch = outline(&mut part);
    for i in 0..9 {
        draw(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"round_profile","sketch":sketch,"x_mm":-16 + 4*i,
                "y_mm":-16,"radius_mm":0.4}),
        );
    }
    let holes = apply(
        &mut part,
        json!({"action":"extrude","name":"Cuts","sketch":sketch,"mode":"subtract","depth_mm":5}),
    );
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    close(model.shape.volume(), 8000. - 5. * 9. * PI * 0.4 * 0.4);
    let row = |count: u32| {
        edit(
            json!({"action":"linear_pattern","name":"Rows","source":"feature",
        "step":holes,"axis":"y","count":count,"spacing_mm":1}),
        )
    };
    // Just the planning limit. Neither large array needs a kernel build.
    let (writes, _, _) = plan(&part, &model, &row(29), Uuid::new_v4()).unwrap();
    for count in [30, 32] {
        assert!(reject(&part, &model, &row(count)).is_too_large());
    }

    let mut prior = part.clone();
    for tx in writes {
        prior.apply(tx);
    }
    let ModelingOperation::Sketch(profile) = &part.steps()[2].operation else {
        panic!("Expected the cut sketch");
    };
    let mut wider = prior.clone();
    // At 4.1 mm diameter neighboring circles intersect. The resolved
    // profile has more regions, although the curve count hasn't changed.
    for (id, constraint) in &profile.constraints {
        if matches!(constraint, SketchConstraint::Radius { .. }) {
            wider.apply(Tx::SetExpression {
                step_id: sketch,
                input: Input::Dimension(*id),
                expression: Some(Expression::new("4.1 mm", Units::default())),
                settled: None,
            });
        }
    }
    let changed = wider.build_until(modeling_module::session_data::Rollback::After(sketch));
    assert!(changed.errors.is_empty(), "{:?}", changed.errors);
    let (_, solved) = changed
        .sketches
        .iter()
        .find(|(id, _)| *id == sketch)
        .unwrap();
    let regions = modeling_module::profile::build_profile(sketch, solved);
    assert_eq!(regions.regions.len(), 17);
    assert!(check_budget(&prior, &wider).unwrap_err().is_too_large());
}

#[test]
fn a_projection_only_blocks_patterns_whose_source_requires_it() {
    use modeling_module::operation::sketch::{SketchChange, SketchEntity};
    let mut part = plate();
    let plate = part.steps()[1].id;
    let sketch = outline(&mut part);
    draw(
        &mut part,
        Uuid::new_v4(),
        json!({"action":"round_profile","sketch":sketch,"x_mm":8,"y_mm":0,"radius_mm":1}),
    );
    let edge = part
        .build()
        .projectable(sketch)
        .into_iter()
        .find(|e| matches!(e.curve, Some(SketchEntity::Line { .. })))
        .unwrap();
    part.apply(Tx::Edit {
        step_id: sketch,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: edge.id,
            entity: edge.entity,
        }),
    });
    let cut = apply(
        &mut part,
        json!({"action":"extrude","name":"Cut","sketch":sketch,"mode":"subtract","depth_mm":5}),
    );
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert!(reject(&part, &model, &mirror(cut, "feature")).is_too_large());
    let row = edit(
        json!({"action":"linear_pattern","name":"Rows","source":"body",
        "step":plate,"axis":"y","count":3,"spacing_mm":50}),
    );
    assert!(plan(&part, &model, &row, Uuid::new_v4()).is_ok());
}

// A regular desktop pattern can have more instances and more sources than
// the planner exposes. These fixtures never need an oversized kernel build.
fn desktop_row(part: &mut PersistentData, source: PatternSource, count: u32) -> Uuid {
    spaced_row(part, source, count, 50.)
}

fn spaced_row(part: &mut PersistentData, source: PatternSource, count: u32, spacing: f64) -> Uuid {
    let id = Uuid::new_v4();
    part.apply(Tx::Create(Create {
        id,
        before: None,
        folder: None,
        name: "Row".into(),
        part_number: None,
        joins_touching: true,
        operation: ModelingOperation::Pattern(Pattern::Linear {
            source,
            direction: Axis::world(WorldAxis::X),
            count,
            spacing,
            second: None,
        }),
    }));
    id
}

#[test]
fn the_second_direction_of_a_desktop_pattern_obeys_the_same_span_limit() {
    use modeling_module::operation::pattern::{PatternChange, SecondDirection};
    let mut part = plate();
    let original = part.steps()[1].id;
    let row = desktop_row(&mut part, PatternSource::Features(vec![original]), 2);
    let grid = |spacing| {
        let ModelingOperation::Pattern(mut pattern) =
            part.steps().last().unwrap().operation.clone()
        else {
            panic!("Expected the desktop row");
        };
        let Pattern::Linear { second, .. } = &mut pattern else {
            panic!("Expected the desktop row");
        };
        *second = Some(SecondDirection {
            direction: Axis::world(WorldAxis::Y),
            count: 3,
            spacing,
        });
        let mut next = part.clone();
        next.apply(Tx::Edit {
            step_id: row,
            change: ModelingChange::Pattern(PatternChange::Set(pattern)),
        });
        next
    };
    let boundary = grid(500_000.);
    let outside = grid(500_001.);
    assert!(check_budget(&part, &boundary).is_ok());
    assert!(check_budget(&boundary, &outside)
        .unwrap_err()
        .is_too_large());
    assert!(check_budget(&outside, &boundary).is_ok());
    assert!(check_budget(&outside, &grid(600_000.))
        .unwrap_err()
        .is_too_large());
}

#[test]
fn inline_pattern_limits_use_the_host_scope_and_preserve_existing_desktop_spans() {
    let mut part = plate();
    let original = part.steps()[1].id;
    let row = desktop_row(&mut part, PatternSource::Features(vec![original]), 3);
    let mut linked = part.clone();
    linked.apply(Tx::SetExpression {
        step_id: row,
        input: Input::Number(Number::Spacing),
        expression: Some(Expression::new("stride", Units::default())),
        settled: None,
    });
    let host = |distance: &str| {
        [Parameter {
            id: Uuid::new_v4(),
            name: "stride".into(),
            expression: Expression::new(distance, Units::default()),
        }]
    };
    assert!(check_budget_with_host(&part, &linked, &host("500000 mm")).is_ok());
    let desktop = host("600000 mm");
    assert!(check_budget_with_host(&part, &linked, &desktop)
        .unwrap_err()
        .is_too_large());
    assert!(check_budget_with_host(&linked, &linked, &desktop).is_ok());
    assert!(check_budget_with_host(&linked, &part, &desktop).is_ok());
    let mut local = linked.clone();
    apply(
        &mut local,
        json!({"action":"add_parameter","name":"stride","expression":"3 mm"}),
    );
    assert!(check_budget_with_host(&part, &local, &desktop).is_ok());
}

#[test]
fn an_existing_large_pattern_can_stay_or_shrink_but_cannot_grow_or_be_reactivated() {
    let mut part = plate();
    let body = part.build().bodies[0].id.clone();
    let row = desktop_row(
        &mut part,
        PatternSource::Bodies {
            bodies: vec![body],
            new_body: true,
        },
        33,
    );
    let model = part.build();
    assert!(model.errors.is_empty());
    assert_eq!(model.bodies.len(), 33);
    let rename = edit(json!({"action":"rename","step":row,"name":"Many"}));
    assert!(plan(&part, &model, &rename, Uuid::new_v4()).is_ok());
    let resize = |n: u32| {
        edit(json!({"action":"number","step":row,"field":"count","unit":"count","value":n}))
    };
    assert!(plan(&part, &model, &resize(4), Uuid::new_v4()).is_ok());
    assert!(reject(&part, &model, &resize(34)).is_too_large());
    let mut suppressed = part.clone();
    suppressed.apply(Tx::Suppress {
        step_id: row,
        suppressed: true,
    });
    assert!(check_budget(&suppressed, &part).unwrap_err().is_too_large());
}

#[test]
fn restoring_a_source_or_its_sketch_cannot_reactivate_an_oversized_row() {
    let mut part = plate();
    let body = part.build().bodies[0].id.clone();
    desktop_row(
        &mut part,
        PatternSource::Bodies {
            bodies: vec![body],
            new_body: true,
        },
        300,
    );
    // No kernel build of the oversized row is needed, even before an edit.
    assert!(check_budget(&part, &part).is_ok());
    for source in &part.steps()[..2] {
        let mut idle = part.clone();
        idle.apply(Tx::Suppress {
            step_id: source.id,
            suppressed: true,
        });
        assert!(check_budget(&part, &idle).is_ok());
        assert!(check_budget(&idle, &idle).is_ok());
        assert!(check_budget(&idle, &part).unwrap_err().is_too_large());
        let restore = edit(json!({"action":"suppress","step":source.id,"suppressed":false}));
        let model = idle.build();
        assert!(reject(&idle, &model, &restore).is_too_large());
    }
}

#[test]
fn all_hole_centers_and_nested_pattern_copies_count_against_the_part_budget() {
    let mut part = plate();
    let centers: Vec<_> = (0..9).map(|i| [-16. + 4. * f64::from(i), 0.]).collect();
    let holes = apply(
        &mut part,
        json!({"action":"through_hole","name":"Holes","plane":"xy",
        "centers_mm":centers,"diameter_mm":2}),
    );
    let many = edit(
        json!({"action":"linear_pattern","name":"Lots","source":"feature",
        "step":holes,"axis":"y","count":32,"spacing_mm":3}),
    );
    assert!(reject(&part, &part.build(), &many).is_too_large());

    let mut first = part.clone();
    let row = desktop_row(&mut first, PatternSource::Features(vec![holes]), 6);
    assert!(check_budget(&part, &first).is_ok());
    let mut nested = first.clone();
    desktop_row(&mut nested, PatternSource::Features(vec![row]), 6);
    // 45 direct copies and 225 copies of those.
    assert!(check_budget(&first, &nested).unwrap_err().is_too_large());
    assert!(check_budget(&nested, &nested).is_ok());
}

#[test]
fn resolving_a_previously_failed_formula_charges_the_reactivated_pattern() {
    let mut part = plate();
    let body = part.build().bodies[0].id.clone();
    let row = desktop_row(
        &mut part,
        PatternSource::Bodies {
            bodies: vec![body],
            new_body: true,
        },
        33,
    );
    part.apply(Tx::SetExpression {
        step_id: row,
        input: Input::Number(Number::Count),
        expression: Some(Expression::new("copies", Units::default())),
        settled: None,
    });
    let incomplete = part.build();
    assert!(incomplete.errors.iter().any(|e| e.step == row));
    let restore = edit(json!({"action":"add_parameter","name":"copies","expression":"33"}));
    assert!(reject(&part, &incomplete, &restore).is_too_large());
}

#[test]
fn repairing_an_extrude_formula_charges_the_reactivated_body_pattern() {
    let mut part = plate();
    let body = part.build().bodies[0].id.clone();
    let source = body.step;
    desktop_row(
        &mut part,
        PatternSource::Bodies {
            bodies: vec![body],
            new_body: true,
        },
        300,
    );
    part.apply(Tx::SetExpression {
        step_id: source,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("thickness", Units::default())),
        settled: None,
    });
    let incomplete = part.build();
    assert!(incomplete.errors.iter().any(|e| e.step == source));
    let restore = edit(json!({"action":"add_parameter","name":"thickness","expression":"5 mm"}));
    assert!(reject(&part, &incomplete, &restore).is_too_large());
}

#[test]
fn nonfinite_distances_and_angles_never_reach_the_kernel() {
    use design_tools::commands::{
        part_edit::{Axis, PatternSource},
        sketch_edit::Target,
    };
    let part = plate();
    let step = Target::Id(part.steps()[1].id);
    let model = part.build();
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let row = Edit::LinearPattern {
            source: PatternSource::Body,
            step: step.clone(),
            name: "Row".into(),
            axis: Axis::X,
            count: 2,
            spacing_mm: x,
        };
        let ring = Edit::CircularPattern {
            source: PatternSource::Body,
            step: step.clone(),
            name: "Ring".into(),
            axis: Some(Axis::Z),
            around: None,
            count: 2,
            angle_deg: x,
        };
        for command in [row, ring] {
            assert_eq!(reject(&part, &model, &command), PlanError::Invalid);
        }
    }
}

#[test]
fn copying_and_joining_back_doubles_the_material_charged_at_each_round() {
    use modeling_module::operation::combine::{Combine, CombineMode};
    let mut part = plate();
    let base = part.build().bodies[0].id.clone();
    // Each copy touches the current end. The join keeps a single box
    // while the amount of material repeated doubles at each round.
    let mut width = 40.;
    for _ in 0..8 {
        let copy = spaced_row(
            &mut part,
            PatternSource::Bodies {
                bodies: vec![base.clone()],
                new_body: true,
            },
            2,
            width,
        );
        width *= 2.;
        let model = part.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        let tool = model
            .bodies
            .iter()
            .find(|b| b.id.step == copy)
            .unwrap()
            .id
            .clone();
        part.apply(Tx::Create(Create {
            id: Uuid::new_v4(),
            before: None,
            folder: None,
            name: "Join".into(),
            part_number: None,
            joins_touching: true,
            operation: ModelingOperation::Combine(Combine {
                target: Some(base.clone()),
                tools: vec![tool],
                mode: CombineMode::Join,
                keep_tools: false,
                gap: 0.,
            }),
        }));
    }
    // Eight single copies contributed 1 + 2 + ... + 128 = 255 originals.
    assert!(check_budget(&PersistentData::default(), &part).is_ok());
    let mut more = part.clone();
    desktop_row(
        &mut more,
        PatternSource::Bodies {
            bodies: vec![base],
            new_body: true,
        },
        2,
    );
    assert!(check_budget(&part, &more).unwrap_err().is_too_large());
}

// A deeply worked body can carry large names despite having few faces.
fn add_large_name(model: &mut BuiltModel) {
    let mut names = (*model.names).clone();
    let (name, live) = model.names.named().next().unwrap();
    let mut large = name.clone();
    large.parents = vec![name.clone(); 1024 * 1024 / size_of::<TopoName>()];
    names.insert(large, live[0].shape.clone());
    model.names = names.into();
}

#[test]
fn the_copy_limit_includes_the_source_names_and_their_parents() {
    let part = plate();
    let mut model = part.build();
    let request = edit(
        json!({"action":"linear_pattern","name":"Array","source":"body",
        "step":part.steps()[1].id,"axis":"x","count":32,"spacing_mm":50}),
    );
    assert!(plan(&part, &model, &request, Uuid::new_v4()).is_ok());

    add_large_name(&mut model);
    assert!(reject(&part, &model, &request).is_too_large());
}

#[test]
fn a_small_boss_repeats_often_on_a_stock_with_large_names() {
    let mut part = plate();
    let boss = block(&mut part, [100., 0.], 2., 3., "new_body");
    let mut model = part.build();
    add_large_name(&mut model);
    let request = |step: Uuid| {
        edit(
            json!({"action":"linear_pattern","name":"Array","source":"body",
            "step":step,"axis":"y","count":32,"spacing_mm":5}),
        )
    };
    plan(&part, &model, &request(boss), Uuid::new_v4()).unwrap();

    // Copying the stock itself repeats its large name each time.
    let stock = reject(&part, &model, &request(part.steps()[1].id));
    let PlanError::Limit(limit) = &stock else {
        panic!("Expected a limit, not {stock}");
    };
    assert_eq!(limit.most, 16 * 1024 * 1024);
    assert!(limit.needs.unwrap() > 31 * 1024 * 1024);
    let text = stock.to_string();
    assert!(
        text.contains("16777216") && text.contains("names"),
        "{text}"
    );
}

#[test]
fn the_name_limit_also_applies_to_count_edits_and_parameters() {
    let mut part = plate();
    let source = part.steps()[1].id;
    let request = json!({"action":"linear_pattern","name":"Array","source":"body",
        "step":source,"axis":"x","count":2,"spacing_mm":50});
    let mut model = part.build();
    add_large_name(&mut model);
    let (changes, row, _) = plan(&part, &model, &edit(request), Uuid::new_v4()).unwrap();
    for change in changes {
        part.apply(change);
    }
    let parameter = apply(
        &mut part,
        json!({"action":"add_parameter","name":"copies","expression":"2"}),
    );
    let mut model = built(&part, row, 2);
    add_large_name(&mut model);
    let count = |n: u32| {
        edit(json!({"action":"number","step":row,"field":"count","unit":"count","value":n}))
    };
    let formula = |text: &str| json!({"action":"expression","step":row,"field":"count","unit":"count","expression":text});
    assert!(plan(&part, &model, &count(3), Uuid::new_v4()).is_ok());
    assert!(reject(&part, &model, &count(32)).is_too_large());
    assert!(reject(&part, &model, &edit(formula("copies * 16"))).is_too_large());
    apply(&mut part, formula("copies"));
    let change = edit(json!({"action":"edit_parameter","parameter":parameter,"expression":"32"}));
    assert!(reject(&part, &model, &change).is_too_large());
}

#[test]
fn a_placement_checks_the_prefix_before_replaying_an_earlier_large_pattern() {
    let mut part = plate();
    let body = part.build().bodies[0].id.clone();
    let source = PatternSource::Bodies {
        bodies: vec![body],
        new_body: true,
    };
    desktop_row(&mut part, source.clone(), 33);
    let row = desktop_row(&mut part, source, 2);
    let mut changed = part.clone();
    changed.apply(Tx::SetExpression {
        step_id: row,
        input: Input::Number(Number::Count),
        expression: Some(Expression::new("copies", Units::default())),
        settled: None,
    });
    let host = |n: &str| {
        [Parameter {
            id: Uuid::new_v4(),
            name: "copies".into(),
            expression: Expression::new(n, Units::default()),
        }]
    };
    assert!(check_budget_with_host(&part, &changed, &host("2")).is_ok());
    assert!(check_budget_with_host(&part, &changed, &host("3"))
        .unwrap_err()
        .is_too_large());
}

/// A plate with `count` through holes. The names around a hole repeat those of both caps, which
/// list all sides of the outline.
fn drilled(count: u32) -> PersistentData {
    let mut part = PersistentData::default();
    let sketch = outline(&mut part);
    draw(
        &mut part,
        Uuid::new_v4(),
        json!({"action":"regular_polygon","sketch":sketch,"x_mm":0,"y_mm":0,
            "radius_mm":20,"sides":32,"fit":"inscribed"}),
    );
    apply(
        &mut part,
        json!({"action":"extrude","name":"Plate","sketch":sketch,"mode":"new_body","depth_mm":5}),
    );
    let centers: Vec<_> = (0..count)
        .map(|i| [3 * (i % 8), 3 * (i / 8)].map(|at| f64::from(at) - 10.))
        .collect();
    apply(
        &mut part,
        json!({"action":"through_hole","name":"Holes","centers_mm":centers,
            "plane":"xy","diameter_mm":1}),
    );
    part
}

#[test]
fn the_name_limit_uses_the_effective_override_and_inline_source() {
    let mut part = drilled(64);
    let parameter = apply(
        &mut part,
        json!({"action":"add_parameter","name":"copies","expression":"2"}),
    );
    let body = part.build().bodies[0].id.clone();
    let depth = body.step;
    let source = PatternSource::Bodies {
        bodies: vec![body],
        new_body: true,
    };
    let row = desktop_row(&mut part, source, 2);
    for (step_id, field, formula) in [
        (depth, Number::Depth, "thickness"),
        (row, Number::Count, "copies"),
    ] {
        part.apply(Tx::SetExpression {
            step_id,
            input: Input::Number(field),
            expression: Some(Expression::new(formula, Units::default())),
            settled: None,
        });
    }
    let host = [Parameter {
        id: Uuid::new_v4(),
        name: "thickness".into(),
        expression: Expression::new("5 mm", Units::default()),
    }];
    let placed =
        |n: &str| part.overridden(&[(parameter, Expression::new(n, Units::default()))].into());
    let small = placed("3");
    let large = placed("32");
    assert_eq!(check_budget_with_host(&part, &small, &host), Ok(()));
    assert!(check_budget_with_host(&part, &large, &host)
        .unwrap_err()
        .is_too_large());
    // Reading unchanged placements and reducing counts require no replay.
    assert_eq!(check_budget_with_host(&large, &large, &host), Ok(()));
    assert_eq!(check_budget_with_host(&large, &small, &host), Ok(()));
}

#[test]
fn a_new_row_checks_names_in_larger_placements_too() {
    let mut part = drilled(12);
    let parameter = apply(
        &mut part,
        json!({"action":"add_parameter","name":"copies","expression":"2"}),
    );
    let body = part.build().bodies[0].id.clone();
    let original = body.step;
    let source = PatternSource::Bodies {
        bodies: vec![body],
        new_body: true,
    };
    for stride in [17, 19, 23, 29, 31, 37] {
        let row = spaced_row(&mut part, source.clone(), 2, 50. * f64::from(stride));
        part.apply(Tx::SetExpression {
            step_id: row,
            input: Input::Number(Number::Count),
            expression: Some(Expression::new("copies", Units::default())),
            settled: None,
        });
    }
    let before = part.clone();
    pattern(
        &mut part,
        original,
        json!({"action":"linear_pattern","source":"body","axis":"y","count":32,"spacing_mm":50}),
    );
    assert_eq!(check_budget_with_host(&before, &part, &[]), Ok(()));
    // The placement has 6 * 15 + 31 copies. Only its name estimate is too large.
    let overrides = [(parameter, Expression::new("16", Units::default()))].into();
    assert!(check_budget_with_host(
        &before.overridden(&overrides),
        &part.overridden(&overrides),
        &[]
    )
    .unwrap_err()
    .is_too_large());
}

#[test]
fn a_pattern_counts_each_revolved_region() {
    let mut part = PersistentData::default();
    let sketch = outline(&mut part);
    for i in 0..9 {
        draw(
            &mut part,
            Uuid::new_v4(),
            json!({"action":"round_profile","sketch":sketch,"x_mm":3*i,"y_mm":5,"radius_mm":1}),
        );
    }
    let rings = apply(
        &mut part,
        json!({"action":"revolve","name":"Rings","sketch":sketch,"mode":"new_body",
            "axis":"x","angle_deg":360}),
    );
    let model = part.build();
    assert!(model.errors.is_empty());
    plan(&part, &model, &mirror(rings, "feature"), Uuid::new_v4()).unwrap();
    let row = |count| {
        let mut next = part.clone();
        desktop_row(&mut next, PatternSource::Features(vec![rings]), count);
        next
    };
    check_budget(&part, &row(29)).unwrap();
    assert!(check_budget(&part, &row(30)).unwrap_err().is_too_large());
}

#[test]
fn an_override_cannot_push_an_existing_pick_past_the_crossing_limit() {
    use modeling_module::operation::{
        extrude::{Extrude, RegionSelection},
        sketch::{Point2D, Sketch, SketchChange, SketchEntity, SketchPoint},
    };
    let mut part = PersistentData::default();
    let size = Parameter::new("diameter", "0.1 mm");
    part.apply(Tx::SetParameter(size.clone()));
    let id = Uuid::from_u128(1);
    let mut sketch = Sketch::default();
    // Forty circles intersect pairwise twice after the override.
    for i in 0..40_u32 {
        let center = Uuid::from_u128(10 + u128::from(i));
        let entity = Uuid::from_u128(60 + u128::from(i));
        let dimension = Uuid::from_u128(110 + u128::from(i));
        sketch.points.push((
            center,
            SketchPoint {
                pos: Point2D::new(f64::from(i) * 0.2, 0.),
                fixed: true,
            },
        ));
        sketch.entities.push((
            entity,
            SketchEntity::Circle {
                center,
                radius: 0.05,
            },
        ));
        sketch.constraints.push((
            dimension,
            SketchConstraint::Radius {
                entity,
                value: 0.05,
            },
        ));
    }
    let profile = modeling_module::profile::build_profile(id, &sketch);
    let area = &profile.regions[0];
    let picked = RegionSelection::Regions(vec![profile.pick(area, area.probe)]);
    let create = |id, operation| {
        Tx::Create(Create {
            id,
            operation,
            before: None,
            name: "Outline".into(),
            part_number: None,
            joins_touching: true,
            folder: None,
        })
    };
    part.apply(create(id, ModelingOperation::Sketch(sketch)));
    for i in 110..150 {
        part.apply(Tx::SetExpression {
            step_id: id,
            input: Input::Dimension(Uuid::from_u128(i)),
            expression: Some(Expression::new("diameter", Units::default())),
            settled: None,
        });
    }
    let before = part.clone();
    part.apply(create(
        Uuid::from_u128(2),
        ModelingOperation::Extrude(Extrude {
            sketch_id: id,
            regions: picked,
            ..Extrude::default()
        }),
    ));
    check_budget(&before, &part).unwrap();
    let large = part.overridden(&[(size.id, Expression::new("14 mm", Units::default()))].into());
    assert!(check_budget(&part, &large).unwrap_err().is_too_large());
    check_budget(&large, &part).unwrap();
    let mut unrelated = large.clone();
    unrelated.apply(Tx::SetParameter(Parameter::new("other", "3 mm")));
    check_budget(&large, &unrelated).unwrap();
    // A sketch can have no closed regions midway through a batch.
    let mut open = part.clone();
    for circle in 60..100 {
        open.apply(Tx::Edit {
            step_id: id,
            change: ModelingChange::Sketch(SketchChange::SetConstruction {
                id: Uuid::from_u128(circle),
                construction: true,
            }),
        });
    }
    check_budget(&part, &open).unwrap();
}
