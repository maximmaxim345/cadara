//! Two people switching the units of one assembly at once.

use assembly_module::assembly::AssemblyTransaction::{self, SetAngleUnit, SetLengthUnit};
use assembly_module::AssemblyModule;
use modeling_module::expression::{AngleUnit, LengthUnit, Units};
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, UserId};

fn change(project: &mut Project, reg: &ModuleRegistry, data: DataId, tx: AssemblyTransaction) {
    let mut cb = ChangeBuilder::from(&*project);
    let view = project.create_view(reg).unwrap();
    view.open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .apply_persistent(tx, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

/// The units both people end with after `a` and `b` changed them at once.
fn merged(a: AssemblyTransaction, b: AssemblyTransaction) -> Units {
    let mut reg = ModuleRegistry::new();
    reg.register::<AssemblyModule>();
    let mut first = Project::new();
    let mut cb = ChangeBuilder::from(&first);
    let view = first.create_view(&reg).unwrap();
    let document = *view.create_document::<AssemblyModule>(&mut cb, "/a".try_into().unwrap());
    first.apply_changes(cb, &reg).unwrap();
    let view = first.create_view(&reg).unwrap();
    let data = view.open_document(document).unwrap().primary();
    first.reset_session();
    let mut second = first.fork_replica(UserId::new());

    change(&mut first, &reg, data, a);
    change(&mut second, &reg, data, b);
    first.merge_remote(&second, &reg).unwrap();
    second.merge_remote(&first, &reg).unwrap();
    let units = [&first, &second].map(|project| {
        let view = project.create_view(&reg).unwrap();
        let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        assembly.persistent.units()
    });
    assert_eq!(units[0], units[1]);
    units[0]
}

#[test]
fn a_length_and_an_angle_unit_switched_at_once_both_stay() {
    let both = Units {
        length: LengthUnit::Inch,
        angle: AngleUnit::Radian,
    };
    let length = || SetLengthUnit(LengthUnit::Inch);
    let angle = || SetAngleUnit(AngleUnit::Radian);
    assert_eq!(merged(length(), angle()), both);
    assert_eq!(merged(angle(), length()), both);
}
