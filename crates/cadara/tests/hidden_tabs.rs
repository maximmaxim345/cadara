//! What a tab off screen lets go of, on the project of `tests/edit_in_place.rs`: its document 0
//! is a Part, its document 1 an Assembly placing it twice.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The tabs [`shell`] opens. Tab 0 is the Projects page.
const PART: usize = 1;
const ASSEMBLY: usize = 2;

/// The shell with the Part and the Assembly open, the Assembly on screen.
fn shell() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle_drawn();
    shell.msg("opendoc:1");
    shell.settle_drawn();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

fn show(shell: &mut ShellHarness, tab: usize) {
    shell.msg(&format!("tab:{tab}"));
    shell.settle_drawn();
}

#[test]
fn an_assembly_hidden_for_a_minute_lets_its_mesh_go_and_comes_back_as_it_was() {
    let _serial = serial();
    let mut shell = shell();
    shell.workspace_msg("part:1");
    shell.workspace_msg("view:top");
    shell.settle_drawn();
    let camera = shell.camera().unwrap();
    let selected = shell.dump();
    let mesh = shell.drawn_mesh().unwrap();
    let vertices = mesh.mesh.vertices.clone();
    let mesh = {
        let weak = Arc::downgrade(&mesh);
        drop(mesh);
        weak
    };

    show(&mut shell, PART);
    shell.hidden_for(Duration::from_secs(30));
    assert!(mesh.upgrade().is_some());
    shell.hidden_for(Duration::from_secs(60));
    assert!(mesh.upgrade().is_none());

    show(&mut shell, ASSEMBLY);
    assert_eq!(shell.drawn_mesh().unwrap().mesh.vertices, vertices);
    assert_eq!(shell.camera().unwrap(), camera);
    assert_eq!(shell.dump(), selected);
}

#[test]
fn the_view_of_a_hidden_part_keeps_its_scene() {
    let _serial = serial();
    let mut shell = shell();
    show(&mut shell, PART);
    let mesh = Arc::downgrade(&shell.drawn_mesh().unwrap());
    show(&mut shell, ASSEMBLY);
    let held = mesh.strong_count();
    assert!(held > 1, "the mesh cache and the view hold it");
    shell.hidden_for(Duration::from_secs(3600));
    assert_eq!(mesh.strong_count(), held);
}

#[test]
fn a_part_edited_in_place_comes_back_in_its_assembly() {
    let _serial = serial();
    let mut shell = shell();
    let assembly = Arc::downgrade(&shell.drawn_mesh().unwrap());
    shell.workspace_msg("partinplace:1");
    shell.settle_drawn();
    let edited = shell.in_place();
    assert!(edited.is_some());

    show(&mut shell, PART);
    shell.hidden_for(Duration::from_secs(60));
    assert!(assembly.upgrade().is_none());

    show(&mut shell, ASSEMBLY);
    assert_eq!(shell.in_place(), edited);
    shell.msg("backtohost");
    shell.settle_drawn();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert!(!shell.drawn_mesh().unwrap().mesh.vertices.is_empty());
}
