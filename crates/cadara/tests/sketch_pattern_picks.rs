//! A polygon picked into the Curves of a sketch pattern dialog goes in whole, as one polygon:
//! clicked on a side or inside, in a region it bounds, selected before the dialog opens or in a
//! box.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

/// A Part sketching a hexagon of 20 mm radius on the origin and a line beside it, in Select.
fn hexagon() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:polygon");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("tool:line");
    part.click_sketch(30.0, -10.0);
    part.click_sketch(30.0, 10.0);
    part.msg("tool:select");
    part
}

/// The `debug dump patterns:` line, with the open dialog's field, curve count and the names
/// its Curves field counts, its quotes unescaped.
fn patterns(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump patterns:"))
        .expect("dump lists the patterns")
        .replace("\\\"", "\"")
}

/// The six sides and the circle of the hexagon.
const WHOLE: &str = "sources=7 ";
/// The hexagon named once in the Curves field.
const NAMED: &str = r#"curves=["Polygon 1"]"#;

#[test]
fn a_click_inside_a_polygon_takes_the_whole_polygon() {
    for kind in ["mirror", "linear", "circular"] {
        let mut part = hexagon();
        part.msg(&format!("spattern:{kind}"));
        part.click_sketch(-5.0, 5.0);
        let dump = patterns(&part);
        assert!(
            dump.contains(WHOLE) && dump.contains(NAMED),
            "{kind}: {dump}"
        );
        assert_eq!(part.notice(), None, "{kind}");
    }
}

#[test]
fn a_click_on_a_polygon_side_takes_the_whole_polygon_and_a_second_drops_it() {
    let mut part = hexagon();
    part.msg("spattern:mirror");
    part.click_sketch(0.0, 17.32);
    let dump = patterns(&part);
    assert!(dump.contains(WHOLE) && dump.contains(NAMED), "{dump}");
    assert_eq!(part.notice(), None);

    part.wait(600);
    part.click_sketch(0.0, -17.32);
    assert!(
        patterns(&part).contains("sources=0 "),
        "{}",
        patterns(&part)
    );
}

#[test]
fn a_selected_polygon_side_seeds_the_whole_polygon() {
    let mut part = hexagon();
    part.click_sketch(0.0, 17.32);
    part.msg("spattern:mirror");
    let dump = patterns(&part);
    assert!(dump.contains(WHOLE) && dump.contains(NAMED), "{dump}");
    assert_eq!(part.notice(), None);
}

#[test]
fn a_box_around_a_polygon_and_a_line_takes_both() {
    let mut part = hexagon();
    let from = part.sketch_on_screen(-30.0, -30.0);
    let to = part.sketch_on_screen(40.0, 30.0);
    part.msg("boxselect");
    part.move_to(from);
    part.press();
    for step in 1..=6u8 {
        part.wait(30);
        part.move_to(from + (to - from) * (f32::from(step) / 6.0));
    }
    part.wait(30);
    part.release();
    part.msg("spattern:linear");
    let dump = patterns(&part);
    assert!(
        dump.contains("sources=8 ") && dump.contains(r#"curves=["Polygon 1", "Line 7"]"#),
        "{dump}"
    );
    assert_eq!(part.notice(), None);
}

#[test]
fn a_region_around_a_polygon_takes_its_other_curves_and_the_whole_polygon() {
    let mut part = hexagon();
    part.msg("tool:rect");
    part.click_sketch(-25.0, -25.0);
    part.click_sketch(25.0, 25.0);
    part.msg("tool:select");
    part.msg("spattern:circular");
    part.click_sketch(-22.0, 22.0);
    let dump = patterns(&part);
    assert!(
        dump.contains("sources=11 ")
            && dump.contains(r#""Polygon 1""#)
            && dump.matches("\"Line ").count() == 4,
        "{dump}"
    );
    assert_eq!(part.notice(), None);
}
