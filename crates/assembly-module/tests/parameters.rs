use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::number::{Number, Numbered};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::persistent_data::PersistentData;
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, cube, data_id, Fixed};

/// An assembly placing a cube at X `gap * 2` with `gap` = 10 mm, and the cube's sources.
fn spaced() -> (Assembly, Fixed) {
    let mut source = PersistentData::default();
    cube(&mut source, 0.0, 1);
    let data = data_id();
    let sources = Fixed::of(&[(data, Arc::new(source.build()))]);
    let mut assembly = assembly_of(data, &[(1, 0.0, true)]);
    assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
        "gap", "10 mm",
    )));
    assembly.apply(AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(1),
        change: InstanceChange::SetExpression(
            Number::Position(0),
            Some(Expression::new("gap * 2", Units::default())),
        ),
    });
    (assembly, sources)
}

fn x(built: &BuiltAssembly) -> f64 {
    built.model.occurrences[0].placement.translation.vector.x
}

#[test]
fn a_placement_reading_a_parameter_follows_it() {
    let (mut assembly, sources) = spaced();
    assert!((x(&assembly.build(None, &sources)) - 20.0).abs() < 1e-9);
    assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
        "gap", "15 mm",
    )));
    assert!((x(&assembly.build(None, &sources)) - 30.0).abs() < 1e-9);
}

#[test]
fn renaming_a_parameter_renames_its_uses() {
    let (mut assembly, sources) = spaced();
    assembly.apply(AssemblyTransaction::RenameParameter {
        from: "gap".into(),
        to: "width".into(),
    });
    let built = assembly.build(None, &sources);
    assert!(built.input_errors.is_empty());
    assert!((x(&built) - 20.0).abs() < 1e-9);
}

#[test]
fn deleting_a_used_parameter_stores_the_value_it_gave() {
    let (mut assembly, _) = spaced();
    assembly.apply(AssemblyTransaction::DeleteParameter {
        name: "gap".into(),
        value: Some("10 mm".into()),
    });
    let instance = &assembly.instances()[0];
    assert!(instance.expressions.iter().next().is_none());
    assert_eq!(instance.value(Number::Position(0)), Some(20.0));
}

#[test]
fn a_value_set_after_removing_its_expression_stays() {
    let (mut assembly, _) = spaced();
    let mut placement = assembly.instances()[0].placement;
    placement.translation[0] = 30.0;
    for change in [
        InstanceChange::SetExpression(Number::Position(0), None),
        InstanceChange::SetPlacement(placement),
    ] {
        assembly.apply(AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(1),
            change,
        });
    }
    assert_eq!(
        assembly.instances()[0].value(Number::Position(0)),
        Some(30.0)
    );
}
