//! The view framed beside a bottom sheet (`docs/specs/framing.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn a_part_lies_above_a_sheet_taller_than_the_one_before_it() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for name in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.driver_msg(name);
        shell.settle_page();
    }
    for (x, y) in [(-30.0, -15.0), (30.0, 15.0)] {
        let corner = shell.sketch_point(x, y);
        shell.page_click(corner);
    }
    for name in ["finish", "add:extrude", "accept", "add:hole"] {
        shell.driver_msg(name);
        shell.settle_page();
    }
    let sheet = shell.text_bounds("Hole").expect("the sheet's title").y;
    for x in [-30.0, 30.0] {
        for y in [-15.0, 15.0] {
            let corner = shell.world_point([x, y, 0.0]);
            assert!(corner.y < sheet, "{corner:?} is under the sheet at {sheet}");
        }
    }
}
