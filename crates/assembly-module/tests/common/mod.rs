#![allow(dead_code)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use modeling_module::operation::insert::Placement;
use modeling_module::ModelingModule;
use module::DataSection;
use uuid::Uuid;

/// A fresh data id of a project nobody keeps.
pub fn data_id() -> project::DataId {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.create_data::<ModelingModule>(&mut cb)
}

pub fn at(x: f64) -> Placement {
    Placement {
        translation: [x, 0.0, 0.0],
        rotation_deg: [0.0; 3],
    }
}

pub fn instance(id: u128, source: project::DataId, x: f64, grounded: bool) -> Instance {
    Instance {
        id: Uuid::from_u128(id),
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        placement: at(x),
        grounded,
    }
}

/// An assembly placing `source` once per `(id, x, grounded)`.
pub fn assembly_of(source: project::DataId, instances: &[(u128, f64, bool)]) -> Assembly {
    let mut assembly = Assembly::default();
    for (id, x, grounded) in instances {
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            *id, source, *x, *grounded,
        )));
    }
    assembly
}
