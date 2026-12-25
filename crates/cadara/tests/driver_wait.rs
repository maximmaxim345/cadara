//! What the debug driver's `wait` and the settling of the harness wait for.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn a_camera_move_behind_the_projects_page_is_not_waited_for() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();

    shell.workspace_msg("view:top");
    shell.msg("home");
    shell.settle_page();

    shell.msg("tab:1");
    shell.settle_page();
    let camera = shell.camera().expect("a tab is open");
    let direction = (camera.target - camera.pos).normalize();
    assert!(
        direction.z < -0.99,
        "it ends once the tab shows, {direction}"
    );
}
