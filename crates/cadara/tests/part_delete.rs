//! Deleting a part keeps the parts joined to it where they show.
//!
//! The projects are those of `joint_delete.rs` and `edit_in_place_values.rs`. In the second one
//! the assembly places its inline part `Part 1` twice, and the tests join `Untitled 1 (4)` to it.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::joint::{Joint, Snap};
use assembly_module::AssemblyModule;
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::snap::SnapGeometry;
use project::DataId;
use uuid::Uuid;

/// The free box of the recovery fixture held 10 mm above the grounded one by Rigid 1.
fn stacked() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("boxselect");
    assembly.ui_drag(
        iced::Point::new(330.0, 90.0),
        iced::Point::new(1270.0, 790.0),
    );
    assembly.msg("joint");
    assembly.msg("value:offset=10");
    assembly.msg("accept");
    assembly
}

/// The world bounds `dump` gives the part `name`.
fn bounds(dump: &[String], name: &str) -> String {
    let line = dump
        .iter()
        .find(|line| line.starts_with(&format!("debug dump instance: {name} grounded=")))
        .unwrap_or_else(|| panic!("the assembly places {name}: {dump:#?}"));
    line[line.find(" bounds=").expect("bounds")..line.find(" overrides=").expect("overrides")]
        .to_owned()
}

fn stored(view: &project::ProjectView, assembly: DataId) -> Assembly {
    view.open_data_by_id::<AssemblyModule>(assembly)
        .expect("the project holds the assembly")
        .persistent
        .clone()
}

#[test]
fn deleting_the_grounded_part_keeps_the_box_on_it_and_one_undo_brings_all_back() {
    const FREE: &str = "Untitled 1 (2)";
    let mut assembly = stacked();
    let before = stored(assembly.view(), assembly.data());
    let grounded = before.instances().iter().position(|i| i.grounded);
    let held = bounds(&assembly.dump(), FREE);
    assert!(held.contains("9.99999"), "Rigid 1 lifts the box: {held}");

    assembly.msg(&format!("partdelete:{}", grounded.expect("one is")));
    assembly.msg("confirmdelete");

    let after = stored(assembly.view(), assembly.data());
    assert_eq!((after.instances().len(), after.joints().len()), (1, 0));
    assert_eq!(bounds(&assembly.dump(), FREE), held, "the box stays");
    assert_eq!(
        assembly.history_names().0.as_deref(),
        Some("deleting Untitled 1")
    );

    assembly.msg("undo");

    assert_eq!(stored(assembly.view(), assembly.data()), before);
    assert_eq!(bounds(&assembly.dump(), FREE), held);
    assembly.msg("redo");
    assert_eq!(stored(assembly.view(), assembly.data()), after);
    assert_eq!(bounds(&assembly.dump(), FREE), held);
}

const LEG: &str = "Untitled 1 (4)";

/// The shell showing the assembly whose `Untitled 1 (4)` is joined to the second `Part 1`.
fn leg_on_an_inline_part() -> (ShellHarness, DataId) {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    let data = shell.tab_data().expect("the assembly is on screen");
    let ids: Vec<Uuid> = project_assembly(&shell, data)
        .instances()
        .iter()
        .map(|i| i.id)
        .collect();
    let inserted = bounds(&shell.dump(), LEG);
    let origin = |instance| {
        let at = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(instance, at, None)))
    };
    let joint = Joint {
        id: Uuid::from_u128(7),
        name: "Rigid 1".to_owned(),
        first: origin(ids[3]),
        second: origin(ids[5]),
        ..Joint::default()
    };
    shell.change_assembly(data, AssemblyTransaction::AddJoint(joint));
    shell.settle();
    assert_ne!(bounds(&shell.dump(), LEG), inserted, "the joint moves it");
    (shell, data)
}

fn project_assembly(shell: &ShellHarness, assembly: DataId) -> Assembly {
    stored(&shell.project_view().expect("a tab is open"), assembly)
}

/// Checks that `delete`, then `undo`, keep the leg in place and bring the assembly back.
fn assert_leg_stays(delete: impl Fn(&mut ShellHarness), undo: impl Fn(&mut ShellHarness)) {
    let (mut shell, data) = leg_on_an_inline_part();
    let before = project_assembly(&shell, data);
    let held = bounds(&shell.dump(), LEG);

    delete(&mut shell);
    shell.settle();

    let after = project_assembly(&shell, data);
    assert_eq!((after.instances().len(), after.joints().len()), (4, 0));
    assert!(after.parts().is_empty());
    assert_eq!(bounds(&shell.dump(), LEG), held, "the leg stays");

    undo(&mut shell);
    shell.settle();

    assert_eq!(project_assembly(&shell, data), before);
    assert_eq!(bounds(&shell.dump(), LEG), held);
}

#[test]
fn deleting_an_inline_part_with_all_its_placements_keeps_the_part_on_one_of_them() {
    assert_leg_stays(
        |shell| {
            shell.workspace_msg("deletepart:0");
            shell.workspace_msg("confirmdelete");
        },
        |shell| shell.driver_msg("undo"),
    );
}

#[test]
fn deleting_an_inline_part_on_the_projects_page_keeps_the_part_on_one_of_them() {
    assert_leg_stays(
        |shell| {
            shell.msg("tab:0");
            shell.msg("delinline:0");
            shell.msg("confirmdel");
            shell.msg("tab:1");
        },
        |shell| {
            shell.msg("tab:0");
            shell.command_key("z");
            shell.msg("tab:1");
        },
    );
}
