//! The toolbar of a Wide window: every group keeps its tools in its row, a group too long for
//! the room scrolls them sideways instead of folding into a menu.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn a_sketch_at_1440_shows_dimension_first_in_constrain() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let constrain = shell
        .text_bounds("Constrain")
        .expect("the Constrain group shows");
    let dimension = shell
        .text_bounds("Dimension")
        .expect("Dimension shows in the toolbar");
    assert!(
        (dimension.x - constrain.x).abs() < 40.0
            && dimension.y > constrain.y
            && dimension.x + dimension.width < 1440.0,
        "Dimension at {dimension:?} is not the first tool under Constrain at {constrain:?}"
    );
    assert!(
        shell.text_bounds("Tools").is_none(),
        "a group folded into a Tools menu"
    );
}
