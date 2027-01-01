use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::tool::parameters::ParameterTool;
use assembly_module::AssemblyModule;
use model_cache::ModelCache;
use modeling_module::expression::{self, Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

/// An assembly with `gap` = 10 mm and an inline cube part whose depth reads `gap`.
fn table(f: &mut Fixture) -> (DataId, DataId) {
    let (document, table) = f.document::<AssemblyModule>();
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

/// Deletes `gone` from the assembly as its Parameters panel does.
fn delete(f: &mut Fixture, table: DataId, gone: &str) {
    let view = f.view();
    let data = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    let writes = ParameterTool::of(&view, &data).delete(gone).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    writes.record(&view, &data, &mut cb);
    f.apply_in(cb, table);
}

#[test]
fn a_deleted_assembly_parameter_leaves_an_inline_part_at_the_size_it_had() {
    // A part reads less digits than the assembly has, and an area by its own names.
    for (formula, own, depth, built) in [
        ("1.4e-9", None, "gone * 1e10 mm", 10.0),
        ("gap * 5 mm", Some("20 mm"), "gone / 5 mm", 20.0),
    ] {
        let mut f = Fixture::new();
        let (table, leg) = table(&mut f);
        f.change(
            table,
            AssemblyTransaction::SetParameter(Parameter::new("gone", formula)),
        );
        if let Some(own) = own {
            f.part_change(
                leg,
                ModelingTransaction::SetParameter(Parameter::new("gap", own)),
            );
        }
        let read = Expression::new(depth, Units::default());
        let input = Input::Number(Number::Depth);
        f.part_change(
            leg,
            ModelingTransaction::SetExpression {
                step_id: Uuid::from_u128(2),
                input,
                expression: Some(read),
                settled: None,
            },
        );
        let height = |f: &Fixture| height(&ModelCache::new(modules::kinds()), f, leg);
        let before = height(&f);
        assert!((before - built).abs() < 1e-6, "{formula} {own:?}: {before}");

        delete(&mut f, table, "gone");
        let after = height(&f);
        assert!((after - built).abs() < 1e-6, "{formula} {own:?}: {after}");
        f.undo_in(table);
        assert!((height(&f) - built).abs() < 1e-6, "{formula} {own:?}");
    }
}

#[test]
fn a_deleted_assembly_parameter_leaves_the_value_an_override_had() {
    let mut f = Fixture::new();
    let (table, leg) = table(&mut f);
    let depth = Parameter::new("depth", "1 mm");
    let id = depth.id;
    f.part_change(leg, ModelingTransaction::SetParameter(depth));
    f.change(
        table,
        AssemblyTransaction::SetParameter(Parameter::new("gone", "1.4e-9")),
    );
    f.place(table, 1, leg, 0.0);
    let set = Expression::new("gone * 1e10 mm", Units::default());
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(1),
            change: InstanceChange::SetOverrides(ParameterOverrides::from([(id, set)])),
        },
    );
    let value = |f: &Fixture| {
        let view = f.view();
        let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(leg).unwrap();
        let placed = assembly.persistent.instances()[0].overrides.clone();
        let part = part.persistent.overridden(&placed);
        let outer = assembly.persistent.parameters().as_outer();
        let value = expression::parameter_value("depth", &part.parameters().scoped(&outer));
        value.unwrap().value
    };
    assert!((value(&f) - 10.0).abs() < 1e-6);
    delete(&mut f, table, "gone");
    assert!((value(&f) - 10.0).abs() < 1e-6, "{}", value(&f));
}
