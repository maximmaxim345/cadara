//! Where an inserted part goes when its model is built only after the Insert dialog opened.

use cadara_lib::harness::ShellHarness;
use std::path::Path;

/// A new assembly with the part placed once, then opened again, `held` with its builds held back.
fn assembly(held: bool) -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    // A project without a tab gets another cache.
    shell.msg("opendoc:0");
    shell.msg("newassembly");
    insert(&mut shell);
    shell.settle();
    if held {
        shell.msg("closetab:2");
        shell.hold_first_builds();
        shell.msg("opendoc:2");
    }
    shell
}

fn insert(shell: &mut ShellHarness) {
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
}

/// Where each placed part of the tab on screen stands.
fn places(shell: &ShellHarness) -> Vec<[f64; 3]> {
    let lines = shell.dump().into_iter();
    let parts = lines.filter(|line| line.starts_with("debug dump instance:"));
    parts.map(|line| translation(&line)).collect()
}

fn translation(line: &str) -> [f64; 3] {
    let place = line.split("translation: [").nth(1);
    let numbers = place.and_then(|place| place.split(']').next());
    let numbers = numbers.expect("the line has the place").split(", ");
    let numbers: Vec<f64> = numbers.map(|n| n.parse().expect("a number")).collect();
    numbers.try_into().expect("three numbers")
}

/// Where the second part goes with nothing held back.
fn beside_the_first() -> [f64; 3] {
    let mut shell = assembly(false);
    insert(&mut shell);
    shell.settle();
    let place = places(&shell)[1];
    assert!(place[0] > 10.0, "beside the first: {place:?}");
    place
}

#[test]
fn an_accepted_part_goes_beside_the_others_once_built() {
    let beside = beside_the_first();
    let mut shell = assembly(true);
    insert(&mut shell);
    assert_ne!(places(&shell)[1], beside, "nothing is built yet");

    shell.land_builds();
    assert_eq!(places(&shell)[1], beside);

    shell.msg("undo");
    shell.land_builds();
    assert_eq!(places(&shell).len(), 1, "one undo takes the part away");
    shell.msg("redo");
    shell.land_builds();
    assert_eq!(places(&shell)[1], beside);
}

#[test]
fn the_part_of_the_open_dialog_goes_beside_the_others_once_built() {
    let beside = beside_the_first();
    let mut shell = assembly(true);
    shell.workspace_msg("insertsrc:0");
    shell.land_builds();
    // A typed position keeps the part from being placed at Accept.
    shell.workspace_msg("value:y=5");
    shell.workspace_msg("accept");
    shell.land_builds();
    assert_eq!(places(&shell)[1], [beside[0], 5.0, beside[2]]);
}

#[test]
fn a_typed_position_stays_once_built() {
    let mut shell = assembly(true);
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("value:x=3");
    shell.land_builds();
    shell.workspace_msg("accept");
    shell.land_builds();
    assert_eq!(places(&shell)[1], [3.0, 0.0, 0.0]);
}

#[test]
fn a_part_stays_once_something_else_changed() {
    let mut shell = assembly(true);
    insert(&mut shell);
    let before = places(&shell);
    shell.workspace_msg("ground:1");
    shell.land_builds();
    assert_eq!(places(&shell), before);
}
