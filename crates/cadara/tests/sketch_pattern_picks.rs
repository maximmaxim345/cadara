//! Picks the sketch pattern dialog refuses say why: a polygon clicked into Curves, its region
//! and its sides selected before the dialog opens.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

const REFUSED: &str = "Polygon 1 can't be copied.";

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

/// The `debug dump patterns:` line, with the open dialog's field and curve count.
fn patterns(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump patterns:"))
        .expect("dump lists the patterns")
}

fn notice(part: &WorkspaceHarness) -> String {
    part.notice().unwrap_or_default()
}

#[test]
fn a_click_inside_a_polygon_says_why_its_region_is_not_copied() {
    for kind in ["mirror", "linear", "circular"] {
        let mut part = hexagon();
        part.msg(&format!("spattern:{kind}"));
        part.click_sketch(-5.0, 5.0);
        assert!(
            patterns(&part).contains("sources=0"),
            "{kind}: {}",
            patterns(&part)
        );
        assert!(
            notice(&part).starts_with(REFUSED),
            "{kind}: {:?}",
            part.notice()
        );
    }
}

#[test]
fn a_click_on_a_polygon_side_says_why_it_is_not_copied() {
    let mut part = hexagon();
    part.msg("spattern:mirror");
    part.click_sketch(0.0, 17.32);
    assert!(patterns(&part).contains("sources=0"), "{}", patterns(&part));
    assert!(notice(&part).starts_with(REFUSED), "{:?}", part.notice());
}

#[test]
fn a_selected_polygon_side_says_why_the_pattern_leaves_it_out() {
    let mut part = hexagon();
    part.click_sketch(0.0, 17.32);
    part.msg("spattern:mirror");
    assert!(
        patterns(&part).contains("field=Some(Curves) sources=0"),
        "{}",
        patterns(&part)
    );
    assert!(notice(&part).starts_with(REFUSED), "{:?}", part.notice());
}

#[test]
fn a_box_around_a_polygon_and_a_line_takes_the_line_and_says_why() {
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
    assert!(patterns(&part).contains("sources=1"), "{}", patterns(&part));
    assert!(notice(&part).starts_with(REFUSED), "{:?}", part.notice());
}

#[test]
fn a_region_around_a_polygon_takes_its_other_curves_and_says_why_the_sides_stay_out() {
    let mut part = hexagon();
    part.msg("tool:rect");
    part.click_sketch(-25.0, -25.0);
    part.click_sketch(25.0, 25.0);
    part.msg("tool:select");
    part.msg("spattern:circular");
    part.click_sketch(-22.0, 22.0);
    assert!(patterns(&part).contains("sources=4"), "{}", patterns(&part));
    assert!(
        notice(&part).starts_with("Polygon 1 can't be copied, so its sides were left out."),
        "{:?}",
        part.notice()
    );
}
