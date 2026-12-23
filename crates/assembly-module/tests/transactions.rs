use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::joint::{Joint, Snap};
use assembly_module::number::{Number, Numbered};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, instance};

fn origin_snap(instance: u128) -> Option<Box<Snap>> {
    Some(Box::new(Snap::new(
        Uuid::from_u128(instance),
        SnapGeometry::Origin { axis: WorldAxis::Z },
        None,
    )))
}

#[test]
fn only_the_first_added_instance_is_grounded() {
    let source = data_id();
    let mut assembly = Assembly::default();
    for id in [1, 2] {
        let add = assembly.add_instance(instance(id, source, 0.0, false));
        assembly.apply(add);
    }
    let grounded: Vec<bool> = assembly.instances().iter().map(|i| i.grounded).collect();
    assert_eq!(grounded, [true, false]);
}

#[test]
fn removing_an_instance_removes_the_joints_on_it() {
    let mut assembly = assembly_of(
        data_id(),
        &[(1, 0.0, true), (2, 0.0, false), (3, 0.0, false)],
    );
    for (id, first, second) in [(10, 2, 1), (11, 3, 1)] {
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(id),
            first: origin_snap(first),
            second: origin_snap(second),
            ..Joint::default()
        }));
    }
    assembly.apply(AssemblyTransaction::RemoveInstance(Uuid::from_u128(2)));
    let joints: Vec<Uuid> = assembly.joints().iter().map(|j| j.id).collect();
    assert_eq!(joints, [Uuid::from_u128(11)]);
}

/// Another device may name a fourth axis.
#[test]
fn a_value_for_an_axis_there_is_not_moves_nothing() {
    for text in ["5", "w"] {
        for number in [Number::Position(3), Number::Rotation(usize::MAX)] {
            let mut assembly = assembly_of(data_id(), &[(1, 7.0, true)]);
            let expression = Expression::new(text, Units::default());
            assembly.apply(AssemblyTransaction::SetParameter(Parameter::new("w", "5")));
            assembly.apply(AssemblyTransaction::EditInstance {
                id: Uuid::from_u128(1),
                change: InstanceChange::SetExpression(number, Some(expression)),
            });
            let placed = &assembly.instances()[0];
            assert_eq!(placed.value(number), None);
            assert_eq!(placed.placement.translation, [7.0, 0.0, 0.0]);
            assert_eq!(placed.placement.rotation_deg, [0.0; 3]);
        }
    }
}
