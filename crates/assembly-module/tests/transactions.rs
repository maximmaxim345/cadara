use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::joint::{Joint, Snap};
use modeling_module::operation::joint::SnapGeometry;
use modeling_module::operation::pattern::WorldAxis;
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, instance};

fn origin_snap(instance: u128) -> Option<Box<Snap>> {
    Some(Box::new(Snap {
        instance: Uuid::from_u128(instance),
        at: SnapGeometry::Origin { axis: WorldAxis::Z },
        on: None,
    }))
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
    for (id, moving, fixed) in [(10, 2, 1), (11, 3, 1)] {
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(id),
            moving: origin_snap(moving),
            fixed: origin_snap(fixed),
            ..Joint::default()
        }));
    }
    assembly.apply(AssemblyTransaction::RemoveInstance(Uuid::from_u128(2)));
    let joints: Vec<Uuid> = assembly.joints().iter().map(|j| j.id).collect();
    assert_eq!(joints, [Uuid::from_u128(11)]);
}
