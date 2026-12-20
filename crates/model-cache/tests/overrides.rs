use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

/// The extrude of the unit cube `Fixture::part` builds.
const EXTRUDE: u128 = 2;

/// A leg part whose cube is `depth` (1 mm) high, placed by `instances` in a table.
fn table(instances: &[u128]) -> (Fixture, project::DataId, project::DataId, Parameter) {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(
        leg,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(EXTRUDE),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let table = f.assembly();
    for id in instances {
        f.place(table, *id, leg, 0.0);
    }
    (f, leg, table, depth)
}

fn set_depth(
    f: &mut Fixture,
    table: project::DataId,
    instance: u128,
    depth: &Parameter,
    text: &str,
) {
    let overrides = ParameterOverrides::from([(depth.id, Expression::new(text, Units::default()))]);
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(instance),
            change: InstanceChange::SetOverrides(overrides),
        },
    );
}

/// The part each instance of `table` places, in instance order.
fn sources(cache: &ModelCache, f: &Fixture, table: project::DataId) -> Vec<Arc<BuiltModel>> {
    let built = cache.built(&f.view(), table).unwrap();
    built
        .occurrences
        .iter()
        .map(|o| Arc::clone(&o.source))
        .collect()
}

fn height(model: &BuiltModel) -> f64 {
    let (min, max) = model.shape.bounding_box().unwrap();
    max[2] - min[2]
}

#[test]
fn each_instance_builds_its_part_with_its_own_overrides() {
    let (mut f, _, table, depth) = table(&[1, 2, 3]);
    set_depth(&mut f, table, 2, &depth, "3 mm");
    set_depth(&mut f, table, 3, &depth, "depth * 5");
    let heights: Vec<f64> = sources(&ModelCache::new(modules::kinds()), &f, table)
        .iter()
        .map(|s| height(s))
        .collect();
    assert!(
        heights
            .iter()
            .zip([1.0, 3.0, 5.0])
            .all(|(h, want)| (h - want).abs() < 1e-6),
        "{heights:?}"
    );
}

#[test]
fn instances_with_the_same_effective_overrides_share_one_build() {
    let (mut f, leg, table, depth) = table(&[1, 2, 3, 4]);
    set_depth(&mut f, table, 1, &depth, "3 mm");
    set_depth(&mut f, table, 2, &depth, "3 mm");
    set_depth(&mut f, table, 3, &depth, "1 mm");
    let cache = ModelCache::new(modules::kinds());
    let placed = sources(&cache, &f, table);
    let plain = cache.built(&f.view(), leg).unwrap();
    assert!(Arc::ptr_eq(&placed[0], &placed[1]));
    assert!(Arc::ptr_eq(&placed[2], &plain) && Arc::ptr_eq(&placed[3], &plain));
}

#[test]
fn an_override_follows_its_parameter_through_a_rename() {
    let (mut f, leg, table, depth) = table(&[1]);
    set_depth(&mut f, table, 1, &depth, "3 mm");
    f.modeling(
        leg,
        ModelingTransaction::RenameParameter {
            from: "depth".into(),
            to: "height".into(),
        },
    );
    assert!(
        (height(&sources(&ModelCache::new(modules::kinds()), &f, table)[0]) - 3.0).abs() < 1e-6
    );
}

#[test]
fn the_assembly_build_names_the_step_only_an_override_fails() {
    let (mut f, _, table, depth) = table(&[1, 2]);
    set_depth(&mut f, table, 2, &depth, "0 mm");
    let Some(built) = ModelCache::new(modules::kinds())
        .shown(&f.view(), table)
        .and_then(|shown| shown.output::<assembly_module::build::BuiltAssembly>())
    else {
        panic!("an assembly shows as one");
    };
    assert_eq!(
        built.override_failures,
        vec![(Uuid::from_u128(2), Uuid::from_u128(EXTRUDE))]
    );
}
