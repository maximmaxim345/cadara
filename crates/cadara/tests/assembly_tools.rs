//! The toolbar of an Assembly and the tools `All tools` lists for its selection.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::joint::{JointChange, Snap};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::snap::SnapGeometry;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell in a window of `width` by `height` showing a plate, a pin and a bushing held by
/// two joints on cylinder ends.
fn pinned(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.add_project(
        "Pin in hole",
        include_bytes!("data/baselines/pin-in-hole.cadara"),
    );
    shell.resize(width, height);
    shell.click_text("Pin in hole");
    shell.msg("opendoc:2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

fn model(shell: &ShellHarness) -> Assembly {
    let view = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    view.open_data_by_id::<AssemblyModule>(data)
        .expect("the tab shows the Assembly")
        .persistent
        .clone()
}

#[test]
fn the_toolbar_keeps_its_place_while_a_dialog_is_open() {
    let _serial = serial();
    let mut shell = pinned(1440.0, 900.0);
    let labels = ["Export", "New part", "Insert", "Ground", "Interference"];
    let places = |shell: &ShellHarness| labels.map(|label| shell.text_bounds(label));
    let before = places(&shell);
    assert!(before.iter().all(Option::is_some), "{before:?}");

    shell.workspace_msg("joint");
    assert_eq!(places(&shell), before);
    assert_eq!(
        shell.found_tools("export"),
        [("Export".to_owned(), false)],
        "Export waits for the dialog"
    );

    shell.workspace_msg("cancel");
    assert_eq!(shell.found_tools("export"), [("Export".to_owned(), true)]);
}

#[test]
fn more_heads_the_tools_of_the_selected_parts() {
    let _serial = serial();
    let mut shell = pinned(390.0, 844.0);
    let mut more = |msg: &str| {
        shell.workspace_msg(msg);
        shell.msg("gallery:more");
        let found = ["Next", "For this selection"].map(|caption| shell.shows_text(caption));
        shell.msg("gallery:close");
        found
    };
    assert_eq!(more("part:0"), [false, true]);
    assert_eq!(more("selectjoint:0"), [false, true]);
}

#[test]
fn all_tools_deletes_the_selected_part_or_joint() {
    let _serial = serial();
    let mut shell = pinned(820.0, 1180.0);
    assert_eq!(shell.found_tools("delete"), [("Delete".to_owned(), false)]);
    assert!(!shell.shows_text("Delete"), "the toolbar has no Delete");

    shell.workspace_msg("selectjoint:0");
    assert_eq!(shell.found_tools("remove"), [("Delete".to_owned(), true)]);
    shell.msg("toolsearch");
    shell.msg("toolsearch:type:remove");
    shell.msg("toolsearch:run");
    assert_eq!(model(&shell).joints().len(), 1);

    shell.workspace_msg("part:0");
    shell.msg("gallery");
    shell.click_text("Delete");
    if model(&shell).instances().len() == 3 {
        shell.workspace_msg("confirmdelete");
    }
    assert_eq!(model(&shell).instances().len(), 2);
}

#[test]
fn the_joint_dialog_speaks_of_a_hole_only_for_a_pin_in_it() {
    let _serial = serial();
    let mut shell = pinned(1440.0, 900.0);
    shell.workspace_msg("editjoint:0");
    shell.settle();
    assert!(shell.shows_text("Seated in the hole"));
    shell.workspace_msg("flip");
    shell.settle();
    for note in ["Seated in the hole", "Not seated in a hole"] {
        assert!(!shell.shows_text(note), "Flip turns the pin out: {note}");
    }
    shell.workspace_msg("cancel");

    let joint = model(&shell).joints()[0].clone();
    let first = joint.first.expect("the joint has both snaps");
    let SnapGeometry::CylinderEnd { rim, .. } = first.at.clone() else {
        panic!("the pin is joined at a cylinder end, not {:?}", first.at);
    };
    let assembly = shell.tab_data().expect("a tab is on screen");
    shell.change_assembly(
        assembly,
        AssemblyTransaction::EditJoint {
            id: joint.id,
            change: JointChange::SetFirst(Some(Box::new(Snap {
                at: SnapGeometry::CircleCenter(rim),
                ..*first
            }))),
        },
    );
    shell.workspace_msg("editjoint:0");
    shell.settle();

    assert!(shell.shows_text("Flip"), "the dialog is open");
    for note in ["Seated in the hole", "Not seated in a hole"] {
        assert!(!shell.shows_text(note), "{note}");
    }
}

#[test]
fn enter_places_the_only_document_the_filter_leaves() {
    let _serial = serial();
    let mut shell = pinned(1440.0, 900.0);
    let before = model(&shell).instances().len();
    let view = shell.project_view().expect("a tab is on screen");
    let part = model(&shell).instances()[0].source;
    let name = (view.documents())
        .find(|document| document.primary() == part)
        .expect("the part is in the project")
        .name()
        .to_lowercase();
    let enter = |shell: &mut ShellHarness, filter: &str| {
        shell.workspace_msg("add:insert");
        shell.workspace_msg(&format!("insertfilter:{filter}"));
        shell.key_in_field("insert-filter", "Enter");
        shell.settle();
    };
    enter(&mut shell, "");
    assert!(
        shell.shows_text("From file\u{2026}"),
        "Enter picks none of several"
    );
    shell.key("Escape");
    enter(&mut shell, &name);
    assert!(!shell.shows_text("From file\u{2026}"), "the picker closed");
    shell.workspace_msg("accept");
    let placed = model(&shell);
    assert_eq!(placed.instances().len(), before + 1);
    assert_eq!(placed.instances()[before].source, part);
}
