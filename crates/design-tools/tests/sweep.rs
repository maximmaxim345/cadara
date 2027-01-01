#![cfg(not(target_arch = "wasm32"))]

#[path = "common/budget.rs"]
mod budget;

use budget::check_budget;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use design_tools::{
    commands::part_edit::{valid_round, Edit},
    dependencies::{dependents, report, DependencyError},
    part_edit::{check_placed_budget, check_sweep_profiles_for, check_sweep_result, plan},
    sketch_edit, PlanError,
};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, ParameterOverrides, Units},
    operation::{
        extrude::ExtrudeMode,
        pattern::{Axis, Pattern, PatternSource, WorldAxis},
        sketch::{Point2D, SketchChange, SketchEntity, SketchPoint, X_AXIS},
        sketch_spline::SplinePoint,
        sweep::{CurveChain, PartLength, RoundProfile, Sweep, SweepChange, SweepGuide, SweepPart},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, Create, ModelingTransaction as Tx, PersistentData},
    ModelingModule,
};
use module::DataSection;
use project::ProjectView;
use serde_json::{json, Value};
use std::f64::consts::PI;
use std::sync::Arc;
use uuid::Uuid;

fn drawing(part: &PersistentData, input: Value) -> (Vec<Tx>, Uuid) {
    let edit = serde_json::from_value(input).unwrap();
    let (writes, id, result) =
        sketch_edit::plan(part, &part.build(), &edit, Uuid::new_v4()).unwrap();
    if let Some(solver) = result.get("solver") {
        assert_eq!(solver["status"], "converged");
    }
    (writes, id)
}

fn draw(part: &mut PersistentData, input: Value) -> Uuid {
    let (writes, id) = drawing(part, input);
    for tx in writes {
        part.apply(tx);
    }
    id
}

fn sketch(part: &mut PersistentData, plane: &str) -> Uuid {
    draw(
        part,
        json!({"action":"create","name":"Sketch","plane":plane}),
    )
}

fn point(part: &mut PersistentData, sketch: Uuid, xy: [f64; 2]) -> Uuid {
    draw(part, json!({"action":"point","sketch":sketch,"xy_mm":xy}))
}

fn line(part: &mut PersistentData, sketch: Uuid, start: Uuid, end: Uuid) -> Uuid {
    draw(
        part,
        json!({"action":"line","sketch":sketch,"start":start,"end":end}),
    )
}

fn straight(part: &mut PersistentData) -> (Uuid, Uuid) {
    let route = sketch(part, "xy");
    let a = point(part, route, [0., 0.]);
    let b = point(part, route, [30., 0.]);
    (route, line(part, route, a, b))
}

fn bend(part: &mut PersistentData) -> (Uuid, [Uuid; 3]) {
    let route = sketch(part, "xy");
    let [a, b, center, c, d] =
        [[0., 0.], [20., 0.], [20., 10.], [30., 10.], [30., 40.]].map(|xy| point(part, route, xy));
    let first = line(part, route, a, b);
    let arc = draw(
        part,
        json!({"action":"arc","sketch":route,"center":center,"start":b,"end":c}),
    );
    let last = line(part, route, c, d);
    (route, [first, arc, last])
}

fn edit(input: Value) -> Edit {
    serde_json::from_value(input).unwrap()
}

fn apply(part: &mut PersistentData, edit: &Edit) -> Uuid {
    let seed = Uuid::new_v4();
    let built = part.build();
    let (writes, id, result) = plan(part, &built, edit, seed).unwrap();
    if matches!(edit, Edit::Sweep { .. }) {
        assert_eq!(id, seed);
        assert_eq!(result, json!({"object":seed}));
        assert_eq!(writes, plan(part, &built, edit, seed).unwrap().0);
        let [Tx::Create(created)] = writes.as_slice() else {
            panic!("The Sweep must append one feature.");
        };
        assert_eq!(created.id, id);
        assert!(created.part_number.is_some());
        assert!(created.joins_touching && created.before.is_none() && created.folder.is_none());
    }
    for tx in writes {
        // Replay the saved transactions, including the path and profile references.
        let bytes = serde_json::to_vec(&tx).unwrap();
        part.apply(serde_json::from_slice(&bytes).unwrap());
    }
    id
}

fn solid(part: &PersistentData, step: Uuid) -> BuiltModel {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    assert_eq!(model.bodies.len(), 1);
    check_sweep_result(&model, step).unwrap();
    assert!(model.bodies[0].shape.is_valid() && model.bodies[0].shape.is_closed_solid());
    model
}

fn close(got: f64, expected: f64) {
    assert!(
        (got - expected).abs() < 1e-6 * expected.abs().max(1.),
        "{got} vs {expected}"
    );
}

fn resize(part: &mut PersistentData, step: Uuid, field: &str, value: f64) {
    assert_eq!(
        apply(
            part,
            &edit(json!({"action":"number","step":step,"field":field,"unit":"mm","value":value}))
        ),
        step
    );
}

#[test]
fn a_bent_tube_keeps_the_ordered_path_when_its_diameter_and_wall_change() {
    let mut part = PersistentData::default();
    let (route, path) = bend(&mut part);
    let mut tube = edit(json!({"action":"sweep","name":"Tube","mode":"new_body",
        "path_sketch":{"ref":"route"},"path":[{"ref":"entry"},path[1],{"ref":"exit"}],
        "profile":{"kind":"round","diameter_mm":6,"wall_mm":1}}));
    assert!(tube.valid());
    assert!(!tube.clone().resolve(|_| None));
    assert!(tube.resolve(|name| match name {
        "route" => Some(route),
        "entry" => Some(path[0]),
        "exit" => Some(path[2]),
        _ => None,
    }));
    let step = apply(&mut part, &tube);
    let length = 20. + 10. * PI / 2. + 30.;
    for (diameter, wall) in [(6., 1.), (8., 1.), (8., 1.5)] {
        if wall > 1. {
            resize(&mut part, step, "thickness", wall);
        } else if diameter > 6. {
            resize(&mut part, step, "diameter", diameter);
        }
        let model = solid(&part, step);
        assert_eq!(model.bodies[0].id.step, step);
        close(model.shape.volume(), PI * wall * (diameter - wall) * length);
        assert_eq!(
            part.steps().last().unwrap().operation,
            ModelingOperation::Sweep(Sweep {
                path_sketch: route,
                path: path.to_vec(),
                mode: ExtrudeMode::NewBody,
                chain: false,
                round: Some(RoundProfile {
                    diameter,
                    wall: Some(wall)
                }),
                ..Sweep::default()
            })
        );
    }
    let too_thick =
        edit(json!({"action":"number","step":step,"field":"thickness","unit":"mm","value":4}));
    assert!(plan(&part, &part.build(), &too_thick, Uuid::new_v4()).is_err());
}

#[test]
fn a_solid_rod_follows_its_spline_and_fit_points() {
    let mut part = PersistentData::default();
    let route = sketch(&mut part, "xy");
    let through =
        [[0., 0.], [14., 2.], [26., -1.], [40., 0.]].map(|xy| point(&mut part, route, xy));
    let spline = draw(
        &mut part,
        json!({"action":"spline","sketch":route,"through":through}),
    );
    let step = apply(
        &mut part,
        &edit(json!({"action":"sweep","name":"Rod","mode":"new_body",
        "path_sketch":route,"path":[spline],"profile":{"kind":"round","diameter_mm":2}})),
    );
    let before = solid(&part, step);
    assert!(before.shape.volume() > 40. * PI);
    resize(&mut part, step, "diameter", 3.);
    let resized = solid(&part, step);
    assert!((resized.shape.volume() / before.shape.volume() - 2.25).abs() < 1e-3);
    draw(
        &mut part,
        json!({"action":"move_point","sketch":route,"point":through[3],"xy_mm":[60,0]}),
    );
    let after = solid(&part, step);
    assert!(after.shape.volume() > resized.shape.volume() * 1.4);
    let ModelingOperation::Sweep(sweep) = &part.steps().last().unwrap().operation else {
        panic!("Expected a Sweep.");
    };
    assert_eq!(sweep.path, [spline]);
    assert_eq!(sweep.round.unwrap().wall, None);
    assert!(sweep.start_on_profile);
}

#[test]
fn a_rectangle_on_the_start_plane_drives_the_cross_section_after_a_parameter_change() {
    let mut part = PersistentData::default();
    let span = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"span","expression":"6 mm"})),
    );
    let (route, line) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    draw(
        &mut part,
        json!({"action":"rectangle","sketch":section,"anchor":"center",
        "xy_mm":[0,0],"width_mm":"span","height_mm":4}),
    );
    let mut sweep = edit(
        json!({"action":"sweep","name":"Bar","mode":"add","path_sketch":route,
        "path":[line],"profile":{"kind":"sketch","sketch":{"ref":"profile"}}}),
    );
    assert!(sweep.resolve(|alias| (alias == "profile").then_some(section)));
    let step = apply(&mut part, &sweep);
    close(solid(&part, step).shape.volume(), 30. * 6. * 4.);
    apply(
        &mut part,
        &edit(json!({"action":"edit_parameter","parameter":span,"expression":"1 cm"})),
    );
    let after = solid(&part, step);
    close(after.shape.volume(), 30. * 10. * 4.);
    let (min, max) = after.shape.exact_box().unwrap();
    for (actual, expected) in min.into_iter().chain(max).zip([0., -5., -2., 30., 5., 2.]) {
        close(actual, expected);
    }
    assert_eq!(
        part.steps().last().unwrap().operation,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: section,
            path_sketch: route,
            path: vec![line],
            chain: false,
            ..Sweep::default()
        })
    );
}

fn round(route: Uuid, path: &[Uuid]) -> Edit {
    edit(json!({"action":"sweep","name":"Rod","mode":"new_body",
        "path_sketch":route,"path":path,"profile":{"kind":"round","diameter_mm":2}}))
}

fn check_sweep_profiles(
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
) -> Result<(), PlanError> {
    let cache = ModelCache::new(modules::kinds());
    after
        .outdated_since(before)
        .into_iter()
        .try_for_each(|data| check_sweep_profiles_for(&cache, before, after, data))
}

fn project_with(part: &PersistentData) -> (common::Fixture, project::DataId) {
    let mut project = common::Fixture::new();
    let (_, source) = project.document::<ModelingModule>();
    for parameter in part.parameters().iter() {
        project.part_change(source, Tx::SetParameter(parameter.clone()));
    }
    for step in part.steps() {
        project.step(source, step.id.as_u128(), step.operation.clone());
        for (input, expression) in &step.expressions {
            project.part_change(
                source,
                Tx::SetExpression {
                    step_id: step.id,
                    input: *input,
                    expression: Some(expression.clone()),
                    settled: None,
                },
            );
        }
    }
    (project, source)
}

fn native_sweep(part: &mut PersistentData, sweep: Sweep) -> Uuid {
    let id = Uuid::new_v4();
    part.apply(Tx::Create(Create {
        id,
        before: None,
        folder: None,
        name: "Sweep".into(),
        part_number: Some(1),
        joins_touching: true,
        operation: ModelingOperation::Sweep(sweep),
    }));
    id
}

#[test]
fn a_budget_counts_all_active_sweeps_on_appending_or_extending_the_path() {
    let mut part = PersistentData::default();
    let radius = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"size","expression":"3 mm"})),
    );
    let route = sketch(&mut part, "xy");
    let mut start = point(&mut part, route, [0., 0.]);
    let mut path = vec![];
    for i in 1..=16 {
        let next = point(&mut part, route, [f64::from(i), 0.]);
        path.push(line(&mut part, route, start, next));
        start = next;
    }
    let sections = [0, 10, 20].map(|x| {
        let section = sketch(&mut part, "yz");
        draw(
            &mut part,
            json!({"action":"regular_polygon","sketch":section,
            "x_mm":x,"y_mm":0,"radius_mm":"size","sides":32,"fit":"inscribed"}),
        );
        section
    });
    let rods = |section| {
        edit(json!({"action":"sweep","name":"Rod","mode":"new_body",
        "path_sketch":route,"path":path,"profile":{"kind":"sketch","sketch":section}}))
    };
    // Two separate additions of 32 sides along 16 curves fill the Part allowance.
    let first = apply(&mut part, &rods(sections[0]));
    apply(&mut part, &rods(sections[1]));
    let model = part.build();
    assert_eq!(model.bodies.len(), 2);
    assert!(plan(&part, &model, &rods(sections[2]), Uuid::new_v4())
        .unwrap_err()
        .is_too_large());
    assert!(
        plan(&part, &model, &round(route, &path[..1]), Uuid::new_v4())
            .unwrap_err()
            .is_too_large()
    );
    let mut three = part.clone();
    native_sweep(
        &mut three,
        Sweep {
            profile_sketch: sections[2],
            path_sketch: route,
            path: path.clone(),
            chain: false,
            mode: ExtrudeMode::NewBody,
            ..Sweep::default()
        },
    );
    assert!(check_budget(&part, &three).unwrap_err().is_too_large());

    // Existing desktop designs over the limit may still resize or shrink.
    let wider = three.overridden(&[(radius, Expression::new("4 mm", Units::default()))].into());
    check_budget(&three, &wider).unwrap();
    let mut shorter = three.clone();
    shorter.apply(Tx::Edit {
        step_id: first,
        change: ModelingChange::Sweep(SweepChange::SetPath(vec![path[0]])),
    });
    check_budget(&three, &shorter).unwrap();
    assert!(check_budget(&shorter, &three).unwrap_err().is_too_large());
}

#[test]
fn native_ring_with_chain_disabled_survives_an_unrelated_parameter_edit() {
    let mut part = PersistentData::default();
    let wheel = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"wheel","expression":"10 mm"})),
    );
    let route = sketch(&mut part, "xy");
    draw(
        &mut part,
        json!({"action":"round_profile","sketch":route,
        "x_mm":0,"y_mm":0,"radius_mm":"wheel"}),
    );
    let circle = part.build().sketches[0].1.entities[0].0;
    let step = native_sweep(
        &mut part,
        Sweep {
            path_sketch: route,
            path: vec![circle],
            chain: false,
            round: Some(RoundProfile {
                diameter: 2.,
                wall: None,
            }),
            ..Sweep::default()
        },
    );
    close(solid(&part, step).shape.volume(), 20. * PI * PI);
    apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"unused","expression":"3 mm"})),
    );
    close(solid(&part, step).shape.volume(), 20. * PI * PI);
    apply(
        &mut part,
        &edit(json!({"action":"edit_parameter","parameter":wheel,"expression":"12 mm"})),
    );
    close(solid(&part, step).shape.volume(), 24. * PI * PI);
    let mut missing = part.clone();
    missing.apply(Tx::Edit {
        step_id: route,
        change: ModelingChange::Sketch(SketchChange::DeleteEntity { id: circle }),
    });
    assert!(check_budget(&part, &missing).is_err());
}

#[test]
fn an_unrelated_parameter_does_not_resolve_a_large_unchanged_desktop_section() {
    let mut part = PersistentData::default();
    part.apply(Tx::SetParameter(Parameter::new("size", "3 mm")));
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    draw(
        &mut part,
        json!({"action":"round_profile","sketch":section,
        "x_mm":0,"y_mm":0,"radius_mm":"size"}),
    );
    for i in 0..256 {
        part.apply(Tx::Edit {
            step_id: section,
            change: ModelingChange::Sketch(SketchChange::AddPoint {
                id: Uuid::new_v4(),
                point: SketchPoint {
                    pos: Point2D::new(f64::from(i), 10.),
                    fixed: false,
                },
            }),
        });
    }
    let unswept = part.clone();
    let step = native_sweep(
        &mut part,
        Sweep {
            profile_sketch: section,
            path_sketch: route,
            path: vec![path],
            ..Sweep::default()
        },
    );
    close(solid(&part, step).shape.volume(), 30. * 9. * PI);
    assert!(check_budget(&unswept, &part).unwrap_err().is_too_large());
    let (mut project, source) = project_with(&part);
    let before = project.view();
    let unrelated = Tx::SetParameter(Parameter::new("unused", "1 mm"));
    let mut next = part.clone();
    next.apply(unrelated.clone());
    check_budget(&part, &next).unwrap();
    project.part_change(source, unrelated);
    check_sweep_profiles(&before, &project.view()).unwrap();
}

#[test]
fn a_batch_can_edit_a_swept_section_one_segment_at_a_time() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    draw(
        &mut part,
        json!({"action":"round_profile","sketch":section,
        "x_mm":0,"y_mm":0,"radius_mm":2}),
    );
    let step = apply(
        &mut part,
        &edit(
            json!({"action":"sweep","name":"Rods","mode":"new_body","path_sketch":route,
        "path":[path],"profile":{"kind":"sketch","sketch":section}}),
        ),
    );
    let [a, b, c] = [[10., 0.], [20., 0.], [10., 10.]].map(|xy| point(&mut part, section, xy));
    let (mut project, source) = project_with(&part);
    let before = project.view();
    let mut stage = |input| {
        let view = project.view();
        let data = view.open_data_by_id::<ModelingModule>(source).unwrap();
        let (writes, id) = drawing(data.persistent, input);
        for tx in writes {
            project.part_change(source, tx);
        }
        (id, project.view())
    };
    let segment = |start, end| json!({"action":"line","sketch":section,"start":start,"end":end});
    let (helper, open) = stage(segment(b, c));
    assert!(matches!(
        check_sweep_profiles(&before, &open),
        Err(PlanError::Design(_))
    ));
    // A native sketch may already have loose helpers. An unrelated point
    // does not change the outline or make another curve dangle.
    let (_, point_added) = stage(json!({"action":"point","sketch":section,"xy_mm":[8,1]}));
    check_sweep_profiles(&open, &point_added).unwrap();
    let (_, marked) = stage(json!({"action":"construction","sketch":section,
        "entity":helper,"construction":true}));
    check_sweep_profiles(&before, &marked).unwrap();
    let part = marked.open_data_by_id::<ModelingModule>(source).unwrap();
    close(solid(part.persistent, step).shape.volume(), 30. * 4. * PI);
    stage(segment(a, b));
    let (_, incomplete) = stage(segment(c, a));
    assert!(matches!(
        check_sweep_profiles(&marked, &incomplete),
        Err(PlanError::Design(_))
    ));
    let (_, after) = stage(json!({"action":"construction","sketch":section,
        "entity":helper,"construction":false}));
    check_sweep_profiles(&marked, &after).unwrap();
    let model = after
        .open_data_by_id::<ModelingModule>(source)
        .unwrap()
        .persistent
        .build();
    check_sweep_result(&model, step).unwrap();
    close(model.shape.volume(), 30. * (4. * PI + 50.));
}

#[test]
fn closing_the_source_outline_is_not_enough_if_a_placed_outline_opens() {
    let mut part = PersistentData::default();
    let width = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"width","expression":"10 mm"})),
    );
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    let corner = draw(
        &mut part,
        json!({"action":"round_profile","sketch":section,
        "x_mm":"width","y_mm":0,"radius_mm":1}),
    );
    let model = part.build();
    let (_, sketch) = model
        .sketches
        .iter()
        .find(|(id, _)| *id == section)
        .unwrap();
    let circle = sketch.entities[0].0;
    draw(
        &mut part,
        json!({"action":"construction","sketch":section,
        "entity":circle,"construction":true}),
    );
    let [a, b, c, d] =
        [[0., 0.], [10., 0.], [10., 5.], [0., 5.]].map(|xy| point(&mut part, section, xy));
    for (from, to) in [(a, b), (corner, c), (c, d), (d, a)] {
        line(&mut part, section, from, to);
    }
    // This second region still makes a valid solid after the rectangle opens.
    draw(
        &mut part,
        json!({"action":"round_profile","sketch":section,
        "x_mm":-5,"y_mm":0,"radius_mm":1}),
    );
    let step = apply(
        &mut part,
        &edit(
            json!({"action":"sweep","name":"Rods","mode":"new_body","path_sketch":route,
        "path":[path],"profile":{"kind":"sketch","sketch":section}}),
        ),
    );
    close(part.build().shape.volume(), 30. * (50. + PI));
    let (mut project, source) = project_with(&part);
    let assembly = project.assembly();
    let item = common::instance(1, source, 0.);
    let id = item.id;
    project.change(assembly, AssemblyTransaction::AddInstance(item));
    let before = project.view();
    let overrides = [(width, Expression::new("12 mm", Units::default()))].into();
    close(
        solid(&part.overridden(&overrides), step).shape.volume(),
        30. * PI,
    );
    project.change(
        assembly,
        AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetOverrides(overrides),
        },
    );
    assert!(matches!(
        check_sweep_profiles(&before, &project.view()),
        Err(PlanError::Design(_))
    ));
}

#[test]
fn a_cut_must_remove_material_from_the_part() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let cut = |path| {
        edit(json!({"action":"sweep","name":"Bore","mode":"subtract",
        "path_sketch":route,"path":[path],"profile":{"kind":"round","diameter_mm":2}}))
    };
    assert!(plan(&part, &part.build(), &cut(path), Uuid::new_v4()).is_err());
    let section = sketch(&mut part, "yz");
    draw(
        &mut part,
        json!({"action":"rectangle","sketch":section,"anchor":"center",
        "xy_mm":[0,0],"width_mm":6,"height_mm":8}),
    );
    apply(
        &mut part,
        &edit(json!({"action":"extrude","name":"Stock","mode":"new_body",
        "depth_mm":20,"sketch":section})),
    );
    let step = apply(&mut part, &cut(path));
    close(solid(&part, step).shape.volume(), 20. * (48. - PI));
    let miss = apply(&mut part, &cut(path));
    let model = part.build();
    assert!(model.warnings.iter().any(|issue| issue.step == miss));
    assert!(check_sweep_result(&model, miss).is_err());
}

#[test]
fn the_path_must_be_one_ordered_unbranched_chain_in_one_sketch() {
    let mut part = PersistentData::default();
    let (route, [a, b, c]) = bend(&mut part);
    let center = point(&mut part, route, [20., 0.]);
    let end = point(&mut part, route, [20., -10.]);
    let branch = line(&mut part, route, center, end);
    let circle = draw(
        &mut part,
        json!({"action":"circle","sketch":route,"center":end,"radius_mm":2}),
    );
    let (_, other) = straight(&mut part);
    let model = part.build();
    assert!(model.errors.is_empty() && model.warnings.is_empty());
    assert!(plan(&part, &model, &round(route, &[c, b, a]), Uuid::new_v4()).is_ok());
    for path in [
        vec![],
        vec![a, a],
        vec![a, c],
        vec![a, c, b],
        vec![a, b, branch],
        vec![center],
        vec![circle],
        vec![X_AXIS],
        vec![other],
        vec![Uuid::new_v4()],
    ] {
        assert!(
            plan(&part, &model, &round(route, &path), Uuid::new_v4()).is_err(),
            "{path:?}"
        );
    }
    assert!(plan(&part, &model, &round(route, &[a]), a).is_err());
    draw(
        &mut part,
        json!({"action":"construction","sketch":route,"entity":a,"construction":true}),
    );
    let command = round(route, &[a]);
    assert_eq!(
        plan(&part, &model, &command, Uuid::new_v4()).unwrap_err(),
        PlanError::Stale
    );
    assert!(plan(&part, &part.build(), &command, Uuid::new_v4()).is_err());
}

#[test]
fn stale_and_ambiguous_path_entities_and_unresolved_endpoints_are_rejected() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let command = round(route, &[path]);
    let invalid = |data: &PersistentData, model: &BuiltModel| {
        assert!(plan(data, model, &command, Uuid::new_v4()).is_err());
    };
    let built = part.build();
    let mut ambiguous = built.clone();
    ambiguous.sketches.push(built.sketches[0].clone());
    invalid(&part, &ambiguous);
    let mut duplicate = built.clone();
    duplicate.sketches[0]
        .1
        .entities
        .push(built.sketches[0].1.entities[0].clone());
    invalid(&part, &duplicate);
    let mut preview = built.clone();
    preview.unpreviewed_bodies = Some(vec![]);
    invalid(&part, &preview);
    let mut suppressed = part.clone();
    suppressed.apply(Tx::Suppress {
        step_id: route,
        suppressed: true,
    });
    invalid(&suppressed, &built);
    let start = built.sketches[0].1.points[0].0;
    for end in [start, Uuid::new_v4()] {
        part.apply(Tx::Edit {
            step_id: route,
            change: ModelingChange::Sketch(SketchChange::SetEntity {
                id: path,
                entity: SketchEntity::Line { start, end },
            }),
        });
        invalid(&part, &part.build());
    }
}

#[test]
fn a_whole_profile_must_be_closed_and_meet_the_path_plane() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    let command = edit(
        json!({"action":"sweep","name":"Bar","mode":"new_body","path_sketch":route,
        "path":[path],"profile":{"kind":"sketch","sketch":section}}),
    );
    let invalid = |part: &PersistentData| {
        assert!(plan(part, &part.build(), &command, Uuid::new_v4()).is_err());
    };
    invalid(&part);
    let a = point(&mut part, section, [10., 0.]);
    let b = point(&mut part, section, [20., 0.]);
    let loose = line(&mut part, section, a, b);
    invalid(&part);
    draw(
        &mut part,
        json!({"action":"round_profile","sketch":section,"x_mm":0,"y_mm":0,"radius_mm":2}),
    );
    invalid(&part);
    draw(
        &mut part,
        json!({"action":"construction","sketch":section,"entity":loose,"construction":true}),
    );
    let mut shifted = part.clone();
    draw(
        &mut shifted,
        json!({"action":"offset","sketch":section,"offset_mm":50}),
    );
    let step = apply(&mut shifted, &command);
    let model = shifted.build();
    assert!(model.warnings.iter().any(|issue| issue.step == step));
    assert!(check_sweep_result(&model, step).is_err());
    let step = apply(&mut part, &command);
    close(solid(&part, step).shape.volume(), 30. * 4. * PI);
}

#[test]
fn alias_collisions_and_invalid_tube_dimensions_are_refused() {
    let command = edit(json!({"action":"sweep","name":"Bar","mode":"new_body",
        "path_sketch":{"ref":"route"},"path":[{"ref":"a"},{"ref":"b"}],
        "profile":{"kind":"sketch","sketch":{"ref":"section"}}}));
    for (first, second) in [
        ("a", "b"),
        ("route", "section"),
        ("a", "section"),
        ("route", "b"),
    ] {
        let collision = Uuid::new_v4();
        assert!(!command
            .clone()
            .resolve(|alias| Some(if alias == first || alias == second {
                collision
            } else {
                Uuid::new_v4()
            })));
    }
    for value in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0009,
        -1.,
        1_000_001.,
    ] {
        assert!(!valid_round(value, None));
        assert!(!valid_round(10., Some(value)));
    }
    assert!(valid_round(0.001, None));
    assert!(valid_round(1_000_000., Some(0.001)));
    assert!(!valid_round(10., Some(5. - 1e-10)));
}

#[test]
fn a_desktop_feature_pattern_pays_for_every_region_of_the_sweep_it_copies() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    for i in 0..9 {
        draw(
            &mut part,
            json!({"action":"round_profile","sketch":section,"x_mm":3*i,"y_mm":0,"radius_mm":1}),
        );
    }
    let sweep = apply(
        &mut part,
        &edit(
            json!({"action":"sweep","name":"Rods","mode":"new_body","path_sketch":route,
        "path":[path],"profile":{"kind":"sketch","sketch":section}}),
        ),
    );
    let row = |count| {
        let mut next = part.clone();
        next.apply(Tx::Create(Create {
            id: Uuid::new_v4(),
            before: None,
            folder: None,
            name: "Row".into(),
            part_number: None,
            joins_touching: true,
            operation: ModelingOperation::Pattern(Pattern::Linear {
                source: PatternSource::Features(vec![sweep]),
                direction: Axis::world(WorldAxis::Z),
                count,
                spacing: 50.,
                second: None,
            }),
        }));
        next
    };
    // 28 copies of nine rods fit under 256. A further copy exceeds it.
    check_budget(&part, &row(29)).unwrap();
    assert!(check_budget(&part, &row(30)).unwrap_err().is_too_large());
}

#[test]
fn changing_an_override_cannot_multiply_the_regions_of_a_sweep_without_a_pattern() {
    let mut part = PersistentData::default();
    let radius = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"bore","expression":"1 mm"})),
    );
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    for i in 0..9 {
        draw(
            &mut part,
            json!({"action":"round_profile","sketch":section,"x_mm":3*i,"y_mm":0,"radius_mm":"bore"}),
        );
    }
    let (mut project, source) = project_with(&part);
    let assembly = project.assembly();
    let mut instance = common::instance(1, source, 0.);
    instance
        .overrides
        .insert(radius, Expression::new("2 mm", Units::default()));
    // Adjacent circles overlap only in the placement. Nine circles bound 17 regions there.
    let before = project
        .view()
        .open_data_by_id::<ModelingModule>(source)
        .unwrap()
        .persistent
        .clone();
    let larger = before.overridden(&instance.overrides);
    let placed = larger.build();
    let (_, profile) = placed
        .sketches
        .iter()
        .find(|(id, _)| *id == section)
        .unwrap();
    assert_eq!(
        modeling_module::profile::build_profile(section, profile)
            .regions
            .len(),
        17
    );
    project.change(assembly, AssemblyTransaction::AddInstance(instance));
    let mut after = before.clone();
    let sweep = edit(
        json!({"action":"sweep","name":"Rods","mode":"new_body","path_sketch":route,
        "path":[path],"profile":{"kind":"sketch","sketch":section}}),
    );
    let step = apply(&mut after, &sweep);
    check_budget(&before, &after).unwrap();
    let model = after.build();
    check_sweep_result(&model, step).unwrap();
    assert_eq!(model.bodies.len(), 9);
    close(model.shape.volume(), 9. * 30. * PI);
    assert!(
        check_placed_budget(&project.view(), source, &before, &after)
            .unwrap_err()
            .is_too_large()
    );
    let change = edit(json!({"action":"edit_parameter","parameter":radius,"expression":"2 mm"}));
    assert!(plan(&after, &model, &change, Uuid::new_v4())
        .unwrap_err()
        .is_too_large());
}

#[test]
fn checking_a_receipt_or_a_later_override_catches_a_gap_in_the_resolved_path() {
    let mut part = PersistentData::default();
    let span = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"span","expression":"10 mm"})),
    );
    let route = sketch(&mut part, "xy");
    let [a, b, d] = [[0., 0.], [10., 0.], [30., 0.]].map(|xy| point(&mut part, route, xy));
    // The start of the second line follows a dimensioned center. It only
    // meets the first line at the original 10 mm parameter value.
    let c = draw(
        &mut part,
        json!({"action":"round_profile","sketch":route,"x_mm":"span","y_mm":0,"radius_mm":2}),
    );
    let ab = line(&mut part, route, a, b);
    let cd = line(&mut part, route, c, d);
    let before = part.clone();
    let step = apply(&mut part, &round(route, &[ab, cd]));
    close(solid(&part, step).shape.volume(), 30. * PI);
    let overrides = [(span, Expression::new("12 mm", Units::default()))].into();
    let placed = part.overridden(&overrides);
    for prior in [&part, &before.overridden(&overrides)] {
        assert!(matches!(
            check_budget(prior, &placed),
            Err(PlanError::Design(_))
        ));
    }
    part.apply(Tx::Edit {
        step_id: route,
        change: ModelingChange::Sketch(SketchChange::DeleteEntity { id: ab }),
    });
    assert_eq!(check_budget(&before, &part), Err(PlanError::Stale));
}

#[test]
fn a_spline_that_would_skip_one_of_its_fit_points_is_not_a_valid_path() {
    let mut part = PersistentData::default();
    let route = sketch(&mut part, "xy");
    let [a, b, c] = [[0., 0.], [1e-8, 0.], [30., 0.]].map(|xy| point(&mut part, route, xy));
    for middle in [b, Uuid::new_v4()] {
        let path = Uuid::new_v4();
        let mut malformed = part.clone();
        malformed.apply(Tx::Edit {
            step_id: route,
            change: ModelingChange::Sketch(SketchChange::AddEntity {
                id: path,
                entity: SketchEntity::Spline {
                    through: vec![a, middle, c]
                        .into_iter()
                        .map(SplinePoint::new)
                        .collect(),
                    closed: false,
                },
            }),
        });
        let model = malformed.build();
        assert!(plan(&malformed, &model, &round(route, &[path]), Uuid::new_v4()).is_err());
    }
}

#[test]
fn a_placed_tube_cannot_lose_its_bore_when_the_wall_is_linked() {
    let mut part = PersistentData::default();
    let wall = apply(
        &mut part,
        &edit(json!({"action":"add_parameter","name":"gauge","expression":"1 mm"})),
    );
    let (route, path) = straight(&mut part);
    let step = apply(
        &mut part,
        &edit(json!({"action":"sweep","name":"Tube","mode":"new_body",
        "path_sketch":route,"path":[path],"profile":{"kind":"round","diameter_mm":8,"wall_mm":2}})),
    );
    let before = part.clone();
    apply(
        &mut part,
        &edit(
            json!({"action":"expression","step":step,"field":"thickness","unit":"mm","expression":"gauge"}),
        ),
    );
    close(solid(&part, step).shape.volume(), 30. * PI * (16. - 9.));
    let override_wall =
        |value| part.overridden(&[(wall, Expression::new(value, Units::default()))].into());
    check_budget(&before, &override_wall("3 mm")).unwrap();
    assert!(matches!(
        check_budget(&part, &override_wall("4 mm")),
        Err(PlanError::Input(_))
    ));
    assert!(matches!(
        check_budget(&part, &override_wall("0.0005 mm")),
        Err(PlanError::Input(_))
    ));
}

#[test]
fn the_command_cannot_set_hidden_sweep_options_or_substitute_an_edge() {
    let curve = Uuid::new_v4();
    let input = json!({"action":"sweep","name":"Rod","mode":"new_body",
        "path_sketch":Uuid::new_v4(),"path":[curve],"profile":{"kind":"round","diameter_mm":2}});
    for (field, value) in [
        ("chain", json!(true)),
        ("guide", json!({})),
        ("start_on_profile", json!(false)),
        (
            "path",
            json!([{"id":curve,"kind":"edge","document":Uuid::new_v4(),"snapshot":Uuid::new_v4(),"path":[]}]),
        ),
        ("mode", json!({"add":null})),
        ("profile", json!({"kind":0,"diameter_mm":2})),
        ("profile", json!(["round", 2])),
        (
            "profile",
            json!({"kind":"round","diameter_mm":2,"wall_mm":null}),
        ),
    ] {
        let mut malformed = input.clone();
        malformed[field] = value;
        assert!(
            serde_json::from_value::<Edit>(malformed.clone()).is_err(),
            "{malformed}"
        );
    }
}

#[test]
fn a_batch_keeps_a_native_path_with_unordered_picks_when_an_unrelated_point_is_added() {
    let mut part = PersistentData::default();
    let (route, [a, b, c]) = bend(&mut part);
    let sweep = native_sweep(
        &mut part,
        Sweep {
            path_sketch: route,
            path: vec![a, c, b],
            mode: ExtrudeMode::NewBody,
            chain: false,
            round: Some(RoundProfile {
                diameter: 2.,
                wall: None,
            }),
            ..Sweep::default()
        },
    );
    let volume = PI * (50. + 5. * PI);
    close(solid(&part, sweep).shape.volume(), volume);
    let extra = point(&mut part, route, [100., 90.]);
    close(solid(&part, sweep).shape.volume(), volume);
    assert!(plan(
        &part,
        &part.build(),
        &round(route, &[a, c, b]),
        Uuid::new_v4()
    )
    .is_err());
    // A native pick order does not allow turning a path segment into a helper.
    let mut helper = part.clone();
    helper.apply(Tx::Edit {
        step_id: route,
        change: ModelingChange::Sketch(SketchChange::SetConstruction {
            id: a,
            construction: true,
        }),
    });
    assert!(check_budget(&part, &helper).is_err());
    let mut disconnected = part.clone();
    let sketch = &part.build().sketches[0].1;
    let Some(SketchEntity::Line { end, .. }) = sketch.entity(c) else {
        panic!("Expected an exit line.")
    };
    disconnected.apply(Tx::Edit {
        step_id: route,
        change: ModelingChange::Sketch(SketchChange::SetEntity {
            id: c,
            entity: SketchEntity::Line { start: extra, end },
        }),
    });
    assert!(check_budget(&part, &disconnected).is_err());
}

fn sweep_with_extra_circle(part: &mut PersistentData, route: Uuid, path: Uuid, section: Uuid) {
    draw(
        part,
        json!({"action":"round_profile","sketch":section,
        "x_mm":-5,"y_mm":0,"radius_mm":1}),
    );
    native_sweep(
        part,
        Sweep {
            profile_sketch: section,
            path_sketch: route,
            path: vec![path],
            mode: ExtrudeMode::NewBody,
            ..Sweep::default()
        },
    );
}

#[test]
fn a_batch_must_preserve_existing_participation_of_overshooting_lines() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let section = sketch(&mut part, "yz");
    let [tip, ..] = [
        ([-1., 0.], [11., 0.]),
        ([-1., 5.], [11., 5.]),
        ([0., -1.], [0., 6.]),
        ([10., -1.], [10., 6.]),
    ]
    .map(|(from, to)| {
        let start = point(&mut part, section, from);
        let end = point(&mut part, section, to);
        line(&mut part, section, start, end);
        end
    });
    sweep_with_extra_circle(&mut part, route, path, section);
    close(part.build().shape.volume(), 30. * (50. + PI));
    let (mut project, source) = project_with(&part);
    let before = project.view();
    let shorten = |x| Tx::Edit {
        step_id: section,
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: tip,
            pos: Point2D::new(x, 0.),
        }),
    };
    project.part_change(source, shorten(10.5));
    check_sweep_profiles(&before, &project.view()).unwrap();
    project.part_change(source, shorten(9.));
    let after = project.view();
    let changed = after
        .open_data_by_id::<ModelingModule>(source)
        .unwrap()
        .persistent;
    let model = changed.build();
    assert!(model.errors.is_empty() && model.warnings.is_empty());
    close(model.shape.volume(), 30. * PI);
    assert!(matches!(
        check_sweep_profiles(&before, &after),
        Err(PlanError::Design(_))
    ));
}

// A line projected from this block moves from x = 10 to x = 12 when the
// width grows from 10 to 14. Nothing in the section itself references width.
fn section_on_block(part: &mut PersistentData) -> (Uuid, Parameter) {
    let width = Parameter::new("width", "10 mm");
    part.apply(Tx::SetParameter(width.clone()));
    let base = sketch(part, "yz");
    draw(
        part,
        json!({"action":"rectangle","sketch":base,"anchor":"center",
        "xy_mm":[5,2.5],"width_mm":"width","height_mm":5}),
    );
    apply(
        part,
        &edit(json!({"action":"extrude","name":"Base","mode":"new_body",
        "sketch":base,"depth_mm":-2})),
    );
    let section = sketch(part, "yz");
    let right = part
        .build()
        .projectable(section)
        .into_iter()
        .find(|edge| {
            matches!(edge.curve, Some(SketchEntity::Line { .. }))
                && edge.points.iter().all(|(_, p)| (p.x - 10.).abs() < 1e-6)
        })
        .unwrap();
    part.apply(Tx::Edit {
        step_id: section,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: right.id,
            entity: right.entity,
        }),
    });
    (section, width)
}

fn projected_rectangle() -> (PersistentData, Uuid, Parameter) {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let (section, width) = section_on_block(&mut part);
    let [a, b, c, d] =
        [[0., 0.], [10., 0.], [10., 5.], [0., 5.]].map(|xy| point(&mut part, section, xy));
    for (from, to) in [(a, b), (c, d), (d, a)] {
        line(&mut part, section, from, to);
    }
    sweep_with_extra_circle(&mut part, route, path, section);
    (part, section, width)
}

#[test]
fn a_batch_edit_of_width_cannot_open_an_unchanged_projected_section() {
    let (part, section, mut width) = projected_rectangle();
    let original = part.build();
    assert!(
        original.errors.is_empty() && original.warnings.is_empty(),
        "{:?} {:?}",
        original.errors,
        original.warnings
    );
    close(original.shape.volume(), 100. + 30. * (50. + PI));
    let (mut project, source) = project_with(&part);
    let before = project.view();
    width.expression = Expression::new("14 mm", Units::default());
    project.part_change(source, Tx::SetParameter(width));
    let after = project.view();
    let changed = after
        .open_data_by_id::<ModelingModule>(source)
        .unwrap()
        .persistent;
    let model = changed.build();
    assert!(
        model.errors.is_empty() && model.warnings.is_empty(),
        "{:?} {:?}",
        model.errors,
        model.warnings
    );
    close(model.shape.volume(), 140. + 30. * PI);
    let stored = before
        .open_data_by_id::<ModelingModule>(source)
        .unwrap()
        .persistent;
    assert_eq!(stored.steps(), changed.steps());
    assert_ne!(
        original.sketches.iter().find(|(id, _)| *id == section),
        model.sketches.iter().find(|(id, _)| *id == section)
    );
    let cache = ModelCache::new(modules::kinds());
    assert!(matches!(
        check_sweep_profiles_for(&cache, &before, &after, source),
        Err(PlanError::Design(_))
    ));
    assert!(matches!(
        dependents(&cache, &before, &after),
        Err(DependencyError::Plan(PlanError::Design(_)))
    ));
    let trial = report(&cache, &before, &after).unwrap();
    assert_eq!(
        trial.introduced,
        [json!({"document":after.owner_of(source).unwrap(),"kind":"sweep"})]
    );
}

#[test]
fn resetting_an_override_compares_the_projected_edge_in_the_placed_models() {
    let (part, _, mut width) = projected_rectangle();
    let (mut project, source) = project_with(&part);
    let assembly = project.assembly();
    let mut item = common::instance(1, source, 0.);
    let id = item.id;
    item.overrides.insert(width.id, width.expression.clone());
    width.expression = Expression::new("14 mm", Units::default());
    project.part_change(source, Tx::SetParameter(width));
    project.change(assembly, AssemblyTransaction::AddInstance(item));
    let before = project.view();
    project.change(
        assembly,
        AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetOverrides(ParameterOverrides::new()),
        },
    );
    let after = project.view();
    let cache = ModelCache::new(modules::kinds());
    let volume = |view| {
        cache.built(view, assembly).unwrap().occurrences[0]
            .source
            .shape
            .volume()
    };
    close(volume(&before), 100. + 30. * (50. + PI));
    close(volume(&after), 140. + 30. * PI);
    assert!(matches!(
        check_sweep_profiles_for(&cache, &before, &after, assembly),
        Err(PlanError::Design(_))
    ));
    check_sweep_profiles_for(&cache, &after, &before, assembly).unwrap();
}

#[test]
fn a_projected_edge_can_split_an_area_and_exceed_the_region_budget() {
    let mut part = PersistentData::default();
    let (route, path) = straight(&mut part);
    let (section, mut width) = section_on_block(&mut part);
    for i in 0..15 {
        draw(
            &mut part,
            json!({"action":"round_profile","sketch":section,
            "x_mm":12 + 3*i,"y_mm":2.5,"radius_mm":1}),
        );
    }
    sweep_with_extra_circle(&mut part, route, path, section);
    let (mut project, source) = project_with(&part);
    let before = project.view();
    width.expression = Expression::new("11 mm", Units::default());
    project.part_change(source, Tx::SetParameter(width.clone()));
    let shifted = project.view();
    width.expression = Expression::new("14 mm", Units::default());
    project.part_change(source, Tx::SetParameter(width));
    let after = project.view();
    let cache = ModelCache::new(modules::kinds());
    let areas = |view| {
        let built = cache.built(view, source).unwrap();
        let (_, sketch) = built
            .sketches
            .iter()
            .find(|(id, _)| *id == section)
            .unwrap();
        modeling_module::profile::build_profile(section, sketch)
            .regions
            .len()
    };
    assert_eq!(areas(&before), 16);
    assert_eq!(areas(&shifted), 16);
    check_sweep_profiles_for(&cache, &before, &shifted, source).unwrap();
    assert_eq!(areas(&after), 17);
    assert!(check_sweep_profiles_for(&cache, &before, &after, source)
        .unwrap_err()
        .is_too_large());
}

#[test]
fn a_changed_length_leaves_how_a_guide_rail_scales_as_it_was_saved() {
    for (scales_from_profile, radii) in [(false, [0.5, 1.0]), (true, [1.0, 2.0])] {
        let mut part = PersistentData::default();
        let route = sketch(&mut part, "xy");
        let [far, near] = [[30., 0.], [0., 0.]].map(|xy| point(&mut part, route, xy));
        // Drawn toward the profile.
        let path = line(&mut part, route, far, near);
        let [from, to] = [[0., 5.], [30., 10.]].map(|xy| point(&mut part, route, xy));
        let rail = line(&mut part, route, from, to);
        let guide = SweepGuide {
            rail: CurveChain {
                sketch: route,
                curves: vec![rail],
            },
            scale: true,
            scales_from_profile,
        };
        let section = sketch(&mut part, "yz");
        draw(
            &mut part,
            json!({"action":"round_profile","sketch":section,"x_mm":0,"y_mm":0,"radius_mm":1}),
        );
        let step = native_sweep(
            &mut part,
            Sweep {
                profile_sketch: section,
                path_sketch: route,
                path: vec![path],
                guide: Some(guide.clone()),
                part: Some(SweepPart {
                    length: PartLength::Share(50.),
                    flipped: false,
                    start: None,
                }),
                ..Sweep::default()
            },
        );
        let change = json!({
            "action":"number","step":step,"field":"share","unit":"percent","value":100
        });
        apply(&mut part, &edit(change));
        let Some(ModelingOperation::Sweep(sweep)) = part.steps().last().map(|s| &s.operation)
        else {
            panic!("The last step is the Sweep.");
        };
        assert_eq!(sweep.guide.as_ref(), Some(&guide));
        let [a, b] = radii;
        let volume = solid(&part, step).bodies[0].shape.volume();
        assert!(
            (volume - PI * 10. * (a * a + a * b + b * b)).abs() < 1e-2,
            "{volume}"
        );
    }
}
