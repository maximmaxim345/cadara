//! The Export dialog names the unit of an STL file, which the file can't.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

#[test]
fn the_dialog_says_millimeters_only_while_stl_is_chosen_whatever_unit_the_part_shows() {
    let mut part = WorkspaceHarness::part();
    part.msg("units:in");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(50.8, 25.4);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("accept");
    part.msg("export");

    let note = "STL has no unit. The numbers are millimeters.";
    for (format, shown) in [("STEP", false), ("STL", true), ("3MF", false)] {
        part.msg("exportformats");
        let button = part.ui_text(format).expect("the dialog offers the format");
        part.ui_click(button.center());
        assert_eq!(part.ui_text(note).is_some(), shown, "{format}");
    }
}
