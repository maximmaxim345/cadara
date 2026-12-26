//! The settings of the app hold the unit a new document starts in.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::expression::LengthUnit;
use modeling_module::ModelingModule;

/// The shell with a new Part of a new project on screen.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell
}

fn another_part(shell: &mut ShellHarness) {
    shell.msg("tab:0");
    shell.msg("newdoc");
}

/// The length unit of the Part on screen.
fn unit(shell: &ShellHarness) -> LengthUnit {
    let view = shell.project_view().expect("a project is open");
    let data = shell.tab_data().expect("a document is on screen");
    let part = view.open_data_by_id::<ModelingModule>(data);
    part.expect("a Part is on screen").persistent.units().length
}

/// Whether the settings of the app name `unit` as the one new documents start in.
fn is_chosen(shell: &mut ShellHarness, unit: LengthUnit) -> bool {
    shell.msg("settings");
    let settings = shell.settings_dump().expect("the settings are open");
    shell.msg("settings:close");
    settings.starts_with(&format!("new documents={} ", unit.suffix()))
}

#[test]
fn a_new_part_starts_in_the_unit_chosen_and_the_ones_before_keep_theirs() {
    let mut shell = part();
    assert!(is_chosen(&mut shell, LengthUnit::Millimeter));
    shell.msg("newdocunits:in");
    assert!(is_chosen(&mut shell, LengthUnit::Inch));
    assert_eq!(unit(&shell), LengthUnit::Millimeter);

    another_part(&mut shell);
    assert_eq!(unit(&shell), LengthUnit::Inch);

    shell.msg("newdocunits:mm");
    assert_eq!(unit(&shell), LengthUnit::Inch);
    another_part(&mut shell);
    assert_eq!(unit(&shell), LengthUnit::Millimeter);
}

#[test]
fn switching_the_unit_of_a_part_leaves_the_setting_alone() {
    let mut shell = part();
    shell.workspace_msg("units:in");
    assert_eq!(unit(&shell), LengthUnit::Inch);
    assert!(is_chosen(&mut shell, LengthUnit::Millimeter));
    another_part(&mut shell);
    assert_eq!(unit(&shell), LengthUnit::Millimeter);
}

#[test]
fn the_next_start_of_the_app_remembers_the_setting() {
    let mut shell = part();
    shell.msg("newdocunits:cm");
    shell.msg("save");

    let mut next = shell.another_window();
    next.resize(1280.0, 800.0);
    next.msg("openproject:0");
    next.msg("newdoc");
    assert_eq!(unit(&next), LengthUnit::Centimeter);
}

#[test]
fn undo_takes_a_new_part_in_inches_back_in_one_step() {
    let mut shell = part();
    shell.msg("newdocunits:in");
    another_part(&mut shell);
    let documents = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a project is open");
        view.documents().count()
    };
    assert_eq!(documents(&shell), 2);
    shell.msg("tab:0");
    shell.msg("undo");
    shell.msg("tab:1");
    assert_eq!(documents(&shell), 1);
}

#[test]
fn a_new_assembly_starts_in_the_unit_chosen() {
    let mut shell = part();
    shell.msg("newdocunits:in");
    shell.msg("newassembly");
    assert!(is_chosen(&mut shell, LengthUnit::Inch));
    let view = shell.project_view().expect("a project is open");
    let data = shell.tab_data().expect("the assembly is open");
    let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(data);
    let units = assembly.expect("the tab shows it").persistent.units();
    assert_eq!(units.length, LengthUnit::Inch);
}
