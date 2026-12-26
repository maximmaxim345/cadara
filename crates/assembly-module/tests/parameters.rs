use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits};
use assembly_module::number::{Number, Numbered};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::persistent_data::PersistentData;
use modeling_module::placement::MovedNumbers;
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

/// `spaced`'s assembly with a slider along Z whose Offset is `gap * 2`, held below `max`.
fn sliding(max: Option<f64>) -> Assembly {
    let (mut assembly, _) = spaced();
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: Uuid::from_u128(7),
        kind: JointKind::Slider,
        limits: JointLimits {
            offset: Limits { min: None, max },
            ..JointLimits::default()
        },
        ..Joint::default()
    }));
    edit_joint(
        &mut assembly,
        JointChange::SetExpression(
            Number::Offset,
            Some(Expression::new("gap * 2", Units::default())),
        ),
    );
    assembly
}

fn edit_joint(assembly: &mut Assembly, change: JointChange) {
    assembly.apply(AssemblyTransaction::EditJoint {
        id: Uuid::from_u128(7),
        change,
    });
}

#[test]
fn a_joint_number_whose_expression_passes_a_limit_holds_the_limit() {
    let assembly = sliding(Some(15.0));
    assert_eq!(assembly.joints()[0].value(Number::Offset), Some(15.0));
}

#[test]
fn switching_a_joint_axis_keeps_the_offset_expression_on_the_new_axis() {
    let mut assembly = sliding(None);
    edit_joint(&mut assembly, JointChange::SetAxis(JointAxis::X));
    assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
        "gap", "6 mm",
    )));
    assert_eq!(assembly.joints()[0].offset[0], 12.0);
}

#[test]
fn moving_an_instance_stores_the_moved_value_in_place_of_its_expression() {
    let (mut assembly, sources) = spaced();
    let instance = assembly.instance(Uuid::from_u128(1)).unwrap().clone();
    let mut placement = instance.placement;
    placement.translation[0] = 7.0;
    placement.translation[1] = 3.0;
    for change in instance.moved_to(placement) {
        assembly.apply(AssemblyTransaction::EditInstance {
            id: instance.id,
            change,
        });
    }
    assert!((x(&assembly.build(None, &sources)) - 7.0).abs() < 1e-9);
    assert!(assembly
        .instance(instance.id)
        .unwrap()
        .expressions
        .get(Number::Position(0))
        .is_none());
}

#[test]
fn a_move_writes_only_the_numbers_it_changed() {
    let (assembly, _) = spaced();
    let instance = assembly.instance(Uuid::from_u128(1)).unwrap();
    assert_eq!(instance.moved_to(instance.placement), []);
    // The rounding of the math behind a drag moves nothing.
    let mut placement = instance.placement;
    placement.translation[0] += 1e-12;
    placement.rotation_deg[2] -= 1e-12;
    assert_eq!(instance.moved_to(placement), []);
    placement.translation[1] = 3.0;
    let moved = MovedNumbers {
        translation: [None, Some(3.0), None],
        rotation_deg: None,
    };
    assert_eq!(
        instance.moved_to(placement),
        [InstanceChange::MoveNumbers(moved)]
    );
    // The angles only mean something together.
    placement.translation = instance.placement.translation;
    placement.rotation_deg = [0.0, 0.0, 30.0];
    let turned = MovedNumbers {
        translation: [None; 3],
        rotation_deg: Some([0.0, 0.0, 30.0]),
    };
    assert_eq!(
        instance.moved_to(placement),
        [InstanceChange::MoveNumbers(turned)]
    );
}
