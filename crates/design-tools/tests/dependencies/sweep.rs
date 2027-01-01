use super::{
    cache, check, instance, AssemblyModule, AssemblyTransaction, DataId, Expression, Fixture,
    Input, ModelingTransaction, Number, Parameter, Units, Uuid,
};
use modeling_module::operation::{
    extrude::ExtrudeMode,
    sketch::{Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint},
    sweep::{PartLength, RoundProfile, Sweep, SweepPart},
    ModelingOperation,
};
use project::DocumentId;
use serde_json::json;

// Pass a 0.4 mm cutter along X through the middle of the stock. Reducing
// only the extrusion depth to 0.25 mm leaves the cutter entirely above it.
fn drilled_cube() -> (Fixture, DocumentId, DataId, Parameter) {
    drill(true, None)
}

fn drill(round: bool, length: Option<f64>) -> (Fixture, DocumentId, DataId, Parameter) {
    drill_with_points(round, length, 0)
}

fn drill_with_points(
    round: bool,
    length: Option<f64>,
    extra: u32,
) -> (Fixture, DocumentId, DataId, Parameter) {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let height = Parameter::new("height", "1 mm");
    f.part_change(data, ModelingTransaction::SetParameter(height.clone()));
    f.part_change(
        data,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let path = Sketch {
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: 0.5,
        },
        points: [(10, -1.), (11, 2.)]
            .map(|(i, x)| {
                (
                    Uuid::from_u128(i),
                    SketchPoint {
                        pos: Point2D::new(x, 0.5),
                        fixed: true,
                    },
                )
            })
            .into(),
        entities: vec![(
            Uuid::from_u128(12),
            SketchEntity::Line {
                start: Uuid::from_u128(10),
                end: Uuid::from_u128(11),
            },
        )],
        ..Sketch::default()
    };
    f.step(data, 3, ModelingOperation::Sketch(path));
    if !round {
        let mut section = Sketch {
            plane: SketchPlane::Offset {
                base: Box::new(SketchPlane::World(Plane::YZ)),
                distance: -1.,
            },
            ..Sketch::default()
        };
        for (center, height) in [(20, 0.25), (22, 0.75)] {
            section.points.push((
                Uuid::from_u128(center),
                SketchPoint {
                    pos: Point2D::new(0.5, height),
                    fixed: true,
                },
            ));
            section.entities.push((
                Uuid::from_u128(center + 1),
                SketchEntity::Circle {
                    center: Uuid::from_u128(center),
                    radius: 0.1,
                },
            ));
        }
        section.points.extend((0..extra).map(|i| {
            (
                Uuid::from_u128(100 + u128::from(i)),
                SketchPoint {
                    pos: Point2D::new(f64::from(i), 2.),
                    fixed: true,
                },
            )
        }));
        f.step(data, 5, ModelingOperation::Sketch(section));
    }
    f.step(
        data,
        4,
        ModelingOperation::Sweep(Sweep {
            mode: ExtrudeMode::Subtract,
            chain: false,
            path_sketch: Uuid::from_u128(3),
            path: vec![Uuid::from_u128(12)],
            part: length.map(|mm| SweepPart {
                length: PartLength::Distance(mm),
                flipped: false,
                start: None,
            }),
            profile_sketch: if round {
                Uuid::nil()
            } else {
                Uuid::from_u128(5)
            },
            round: round.then_some(RoundProfile {
                diameter: 0.4,
                wall: None,
            }),
            ..Sweep::default()
        }),
    );
    (f, doc, data, height)
}

#[test]
fn the_final_part_must_still_cut_material_after_changing_the_stock() {
    let (mut f, doc, data, mut height) = drilled_cube();
    let cache = cache();
    let before = f.view();
    let model = cache.built(&before, data).unwrap();
    assert!(model.warnings.is_empty() && model.errors.is_empty());
    assert!((model.shape.volume() - (1. - 0.04 * std::f64::consts::PI)).abs() < 1e-6);
    height.expression = Expression::new("0.25 mm", Units::default());
    f.part_change(data, ModelingTransaction::SetParameter(height));
    let after = f.view();
    let model = cache.built(&after, data).unwrap();
    assert!(model.errors.is_empty());
    assert!(model.warnings.iter().any(|w| w.step == Uuid::from_u128(4)));
    let trial = check(&cache, &before, &after);
    assert_eq!(
        trial.introduced,
        [json!({"document":doc,"kind":"sweep","step":Uuid::from_u128(4)})]
    );
    assert!(check(&cache, &after, &before).introduced.is_empty());
    f.part_change(
        data,
        ModelingTransaction::SetParameter(Parameter::new("unrelated", "1 mm")),
    );
    assert!(check(&cache, &after, &f.view()).introduced.is_empty());
}

#[test]
fn a_newly_missed_cut_in_one_placement_names_no_private_source() {
    let (mut f, _, data, height) = drilled_cube();
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 50, data, 0.);
    let before = f.view();
    let mut short = instance(51, data, 4.);
    short
        .overrides
        .insert(height.id, Expression::new("0.25 mm", Units::default()));
    f.change(assembly, AssemblyTransaction::AddInstance(short));
    let after = f.view();
    let cache = cache();
    let trial = check(&cache, &before, &after);
    assert_eq!(trial.introduced, [json!({"document":doc,"kind":"sweep"})]);
    assert!(trial.diagnostics.contains(
        &json!({"document":doc,"kind":"sweep","severity":"error","id":Uuid::from_u128(51)})
    ));
    assert!(check(&cache, &after, &before).introduced.is_empty());
}

#[test]
fn a_pair_of_circular_cutters_cannot_lose_only_one_hole() {
    let (mut f, doc, data, mut height) = drill(false, None);
    let cache = cache();
    let before = f.view();
    let verify = |view, depth, holes| {
        let model = cache.built(view, data).unwrap();
        assert!(
            model.warnings.is_empty() && model.errors.is_empty(),
            "{:?} {:?}",
            model.warnings,
            model.errors
        );
        let volume: f64 = depth - holes * 0.01 * std::f64::consts::PI;
        assert!((model.shape.volume() - volume).abs() < 1e-6);
    };
    verify(&before, 1., 2.);
    height.expression = Expression::new("0.5 mm", Units::default());
    f.part_change(data, ModelingTransaction::SetParameter(height));
    let after = f.view();
    verify(&after, 0.5, 1.);
    assert_eq!(
        check(&cache, &before, &after).introduced,
        [json!({"document":doc,"kind":"sweep","step":Uuid::from_u128(4)})]
    );
    assert!(check(&cache, &after, &before).introduced.is_empty());
}

#[test]
fn an_override_can_lose_one_of_two_holes_without_a_build_warning() {
    let (mut f, _, data, height) = drill(false, None);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 50, data, 0.);
    let before = f.view();
    let mut shallow = instance(51, data, 4.);
    shallow
        .overrides
        .insert(height.id, Expression::new("0.5 mm", Units::default()));
    f.change(assembly, AssemblyTransaction::AddInstance(shallow));
    let after = f.view();
    let cache = cache();
    let trial = check(&cache, &before, &after);
    assert_eq!(trial.introduced, [json!({"document":doc,"kind":"sweep"})]);
    assert!(trial.diagnostics.contains(
        &json!({"document":doc,"kind":"sweep","severity":"error","id":Uuid::from_u128(51)})
    ));
    assert!(check(&cache, &after, &before).introduced.is_empty());
}

#[test]
fn lengthening_a_short_path_is_a_partial_repair() {
    use modeling_module::operation::{sketch::SketchChange, ModelingChange};
    let (mut f, _, data, _) = drill(true, Some(5.));
    let cache = cache();
    let before = f.view();
    f.part_change(
        data,
        ModelingTransaction::Edit {
            step_id: Uuid::from_u128(3),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(11),
                pos: Point2D::new(3., 0.5),
            }),
        },
    );
    let after = f.view();
    let warning = |view| {
        let model = cache.built(view, data).unwrap();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert_eq!(model.warnings.len(), 1);
        model.warnings[0].message.clone()
    };
    assert_ne!(warning(&before), warning(&after));
    assert!(check(&cache, &before, &after).introduced.is_empty());
}

#[test]
fn replacing_one_collapsed_spline_span_with_another_is_not_a_repair() {
    use modeling_module::operation::{
        sketch::SketchChange, sketch_spline::SplinePoint, ModelingChange,
    };

    let mut f = Fixture::new();
    let (doc, data) = f.document::<modeling_module::ModelingModule>();
    let ids = [11, 12, 13, 14].map(Uuid::from_u128);
    let path = Sketch {
        points: ids
            .into_iter()
            .zip([(0., 0.), (10., 0.), (10., 10.), (0., 10.)])
            .map(|(i, (x, y))| {
                (
                    i,
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: vec![(
            Uuid::from_u128(15),
            SketchEntity::Spline {
                through: ids.map(SplinePoint::new).into(),
                closed: true,
            },
        )],
        ..Sketch::default()
    };
    f.step(data, 10, ModelingOperation::Sketch(path));
    let before = f.view();
    let move_end = |x, y| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(10),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: ids[3],
            pos: Point2D::new(x, y),
        }),
    };
    f.part_change(data, move_end(0., 0.));
    let seam = f.view();
    f.part_change(data, move_end(10., 10.));
    let other = f.view();
    let cache = cache();
    let problem = json!({"document":doc,"kind":"spline","step":Uuid::from_u128(10)});
    for (old, new) in [(&before, &seam), (&seam, &other)] {
        assert_eq!(
            check(&cache, old, new).introduced,
            std::slice::from_ref(&problem)
        );
    }
    assert!(check(&cache, &other, &before).introduced.is_empty());
}

#[test]
fn the_sweep_of_a_large_desktop_sketch_cannot_bypass_a_later_pick_budget() {
    use super::{report, DependencyError, ModelingModule};
    use design_tools::part_edit::{check_budget, check_sweep_profiles_for};
    use modeling_module::inputs::NoProject;
    use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
    use modeling_module::profile::build_profile;

    let (mut f, _, data, mut height) = drill_with_points(false, None, 256);
    let cache = cache();
    let sketch_id = Uuid::from_u128(5);
    let sweep = f.view();
    let model = cache.built(&sweep, data).unwrap();
    let (_, sketch) = model
        .sketches
        .iter()
        .find(|(id, _)| *id == sketch_id)
        .unwrap();
    let profile = build_profile(sketch_id, sketch);
    let area = &profile.regions[0];
    f.step(
        data,
        6,
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            picked_mode: Some(ExtrudeMode::NewBody),
            extent: ExtrudeExtent::Blind { depth: -1. },
            regions: RegionSelection::Regions(vec![profile.pick(area, area.probe)]),
            ..Extrude::default()
        }),
    );
    let before = f.view();
    let original = sweep.open_data_by_id::<ModelingModule>(data).unwrap();
    let with_pick = before.open_data_by_id::<ModelingModule>(data).unwrap();
    assert!(
        check_budget(original.persistent, with_pick.persistent, &NoProject)
            .unwrap_err()
            .is_too_large()
    );
    f.part_change(
        data,
        ModelingTransaction::SetParameter(Parameter::new("other", "2 mm")),
    );
    assert!(check(&cache, &before, &f.view()).introduced.is_empty());
    // Changing only the stock invalidates both operations, leaving the
    // Sweep section unchanged and within its own growth limit.
    height.expression = Expression::new("0.9 mm", Units::default());
    f.part_change(data, ModelingTransaction::SetParameter(height));
    let after = f.view();
    assert!(cache.built(&after, data).unwrap().errors.is_empty());
    check_sweep_profiles_for(&cache, &before, &after, data).unwrap();
    assert!(matches!(
        report(&cache, &before, &after).unwrap_err(),
        DependencyError::Plan(e) if e.is_too_large()
    ));
}
