//! An assembly beside the part of a [`Peer`], for the merge tests.

#![allow(dead_code, reason = "each test file uses its own part of it")]

use crate::peers::Peer;
use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::AssemblyModule;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use project::{ChangeBuilder, DataId, ModuleRegistry};
use uuid::Uuid;

pub const LEG: Uuid = Uuid::from_u128(0x501);
pub const TOP: Uuid = Uuid::from_u128(0x502);
pub const JOINT: Uuid = Uuid::from_u128(0x503);

pub fn new_assembly(peer: &mut Peer, reg: &ModuleRegistry, path: &str) -> DataId {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let path = path.try_into().unwrap();
    let made = view
        .create_document::<AssemblyModule>(&mut cb, path)
        .primary;
    peer.project.apply_changes(cb, reg).unwrap();
    made
}

/// Writes `all` to the assembly `table` as one entry.
pub fn assemble(
    peer: &mut Peer,
    reg: &ModuleRegistry,
    table: DataId,
    all: impl IntoIterator<Item = AssemblyTransaction>,
) {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    for args in all {
        data.apply_persistent(args, &mut cb);
    }
    peer.project.apply_changes_in(cb, table, reg).unwrap();
}

pub fn instance(id: Uuid, source: DataId, name: &str, x: f64) -> Instance {
    Instance {
        id,
        source,
        target: InstanceTarget::Whole,
        name: name.into(),
        number: 1,
        placement: Placement {
            translation: [x, 0.0, 0.0],
            rotation_deg: [0.0; 3],
        },
        grounded: id == LEG,
        expressions: Default::default(),
        overrides: ParameterOverrides::new(),
        flexible: None,
        origin: None,
    }
}

/// A rigid joint of Leg and Top.
pub fn joint(first: SnapGeometry, second: SnapGeometry) -> Joint {
    Joint {
        id: JOINT,
        name: "Joint 1".into(),
        kind: JointKind::Rigid,
        first: Some(Box::new(Snap::new(LEG, first, None))),
        second: Some(Box::new(Snap::new(TOP, second, None))),
        axis: Default::default(),
        offset: [0.0; 3],
        angle_deg: 0.0,
        flip: false,
        limits: Default::default(),
        expressions: Default::default(),
        swing: Default::default(),
        together: false,
    }
}

pub const fn origin() -> SnapGeometry {
    SnapGeometry::Origin { axis: WorldAxis::Z }
}
