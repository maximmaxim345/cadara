use assembly_module::assembly::{AssemblyTransaction, InlinePart};
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::persistent_data::ModelingTransaction;
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

/// An assembly with `gap` = 10 mm and an inline cube part whose depth reads `gap`.
fn table(f: &mut Fixture) -> (DataId, DataId) {
    let (document, table) = f.document::<assembly_module::AssemblyModule>();
    let leg = f.inline_part(document);
    f.change(
        table,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data: leg,
            name: "Leg".into(),
        }),
    );
    f.change(
        table,
        AssemblyTransaction::SetParameter(Parameter::new("gap", "10 mm")),
    );
    f.part_change(
        leg,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("gap", Units::default())),
            settled: None,
        },
    );
    (table, leg)
}

fn height(cache: &ModelCache, f: &Fixture, data: DataId) -> f64 {
    let built = cache.built(&f.view(), data).unwrap();
    built
        .shape
        .mesh()
        .expect("the leg meshes")
        .vertices()
        .iter()
        .fold(f64::NEG_INFINITY, |hi, v| hi.max(v.z()))
}

#[test]
fn an_inline_part_builds_again_when_an_assembly_parameter_it_reads_changes() {
    let mut f = Fixture::new();
    let (table, leg) = table(&mut f);
    let cache = ModelCache::new(modules::kinds());
    assert!((height(&cache, &f, leg) - 10.0).abs() < 1e-6);
    f.change(
        table,
        AssemblyTransaction::SetParameter(Parameter::new("gap", "20 mm")),
    );
    assert!((height(&cache, &f, leg) - 20.0).abs() < 1e-6);
}

#[test]
fn an_assembly_parameter_an_inline_part_does_not_read_keeps_its_build() {
    let mut f = Fixture::new();
    let (table, leg) = table(&mut f);
    let cache = ModelCache::new(modules::kinds());
    let before = cache.built(&f.view(), leg).unwrap();
    f.change(
        table,
        AssemblyTransaction::SetParameter(Parameter::new("width", "3 mm")),
    );
    assert!(Arc::ptr_eq(&before, &cache.built(&f.view(), leg).unwrap()));
}

#[test]
fn an_inline_parts_own_parameter_hides_the_assembly_one() {
    let mut f = Fixture::new();
    let (_, leg) = table(&mut f);
    f.part_change(
        leg,
        ModelingTransaction::SetParameter(Parameter::new("gap", "4 mm")),
    );
    assert!((height(&ModelCache::new(modules::kinds()), &f, leg) - 4.0).abs() < 1e-6);
}
