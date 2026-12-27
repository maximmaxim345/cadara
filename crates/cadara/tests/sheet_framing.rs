//! What a sheet shows of its dialog and how the view is framed beside it (`docs/specs/framing.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// A new hole in a box of 60 x 30 x 10 mm, made on an upright phone, in a window of this size.
fn new_hole(width: f32, height: f32) -> ShellHarness {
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
    for name in ["finish", "add:extrude", "accept"] {
        shell.driver_msg(name);
        shell.settle_page();
    }
    shell.resize(width, height);
    shell.settle_page();
    shell.driver_msg("add:hole");
    shell.settle_page();
    shell
}

#[test]
fn a_part_lies_above_a_sheet_taller_than_the_one_before_it() {
    let shell = new_hole(390.0, 844.0);
    let sheet = shell.text_bounds("Hole 1").expect("the sheet's title").y;
    for x in [-30.0, 30.0] {
        for y in [-15.0, 15.0] {
            let corner = shell.world_point([x, y, 0.0]);
            assert!(corner.y < sheet, "{corner:?} is under the sheet at {sheet}");
        }
    }
}

#[test]
fn a_new_hole_shows_its_size_without_scrolling() {
    // Half of a field a finger fits, which held sideways may reach under the end of the inputs.
    for (width, height, shown, half) in [
        (
            390.0,
            844.0,
            ["Type", "Size", "Diameter", "Distance", "Flip", "Depth"].as_slice(),
            22.0,
        ),
        (844.0, 390.0, &["Type", "Size"], 0.0),
    ] {
        let shell = new_hole(width, height);
        let prompt = "Pick a flat face, a cylinder or sketch points for the hole.";
        let end = shell
            .text_bounds(prompt)
            .expect("the line under the inputs");
        for label in shown {
            let row = shell.text_bounds(label).expect("a row of the dialog");
            let bottom = row.center_y() + half;
            assert!(
                bottom < end.y,
                "{width} x {height}: {label} ends at {bottom}, the inputs at {}",
                end.y
            );
        }
    }
}

#[test]
fn the_extrude_sheet_opens_through_operation_for_every_extent() {
    let mut shell = new_hole(390.0, 844.0);
    shell.driver_msg("cancel");
    shell.driver_msg("edit:1");
    for extent in ["blind", "symmetric", "through", "tonext", "toface"] {
        shell.driver_msg(&format!("extent:{extent}"));
        shell.settle_page();
        let bottom = shell.text_bounds("Accept").unwrap().y;
        for label in ["Distance", "Symmetric", "Add", "Subtract", "New body"] {
            let row = shell.text_bounds(label).unwrap();
            assert!(
                row.center_y() + 22.0 < bottom,
                "{extent}: {label} lies under the footer"
            );
        }
    }
}
