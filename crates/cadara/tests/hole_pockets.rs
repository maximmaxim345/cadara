//! The Hexagon and D shaft types of the Hole dialog, driven like a user: the sizes that fill them,
//! what switching the type keeps and how a pocket is turned.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::ModelingModule;

/// The `dump` line starting with `start`, without it.
fn dumped(part: &WorkspaceHarness, start: &str) -> String {
    let lines = part.dump();
    lines
        .iter()
        .find_map(|line| line.strip_prefix(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {lines:#?}"))
        .trim()
        .to_owned()
}

fn size(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump size:")
}

#[track_caller]
fn assert_numbers(part: &WorkspaceHarness, expected: &str) {
    assert_eq!(dumped(part, "debug dump numbers:"), expected);
}

/// Where the drag handle of the number that takes typing lies on screen.
fn handle(part: &WorkspaceHarness) -> Point {
    let line = dumped(part, "debug dump value handle:");
    let (_, grab) = line.split_once("grab=").expect("the handle is on screen");
    let numbers: Vec<f32> = grab
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|word| word.parse().ok())
        .take(2)
        .collect();
    Point::new(numbers[0], numbers[1])
}

fn click_text(part: &mut WorkspaceHarness, text: &str) {
    let at = part
        .ui_text(text)
        .unwrap_or_else(|| panic!("`{text}` shows"))
        .center();
    part.ui_click(at);
}

/// A Part with a plate `x` wide, `y` long and 20 mm thick and a Hole dialog with a hole in it.
fn plate_with_hole(x: f64, y: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(x, y);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("add:hole");
    part.click_world([10.0, 10.0, 20.0]);
    part
}

#[test]
fn a_nut_picked_from_its_tab_makes_a_hexagon_as_deep_as_the_nut() {
    let mut part = plate_with_hole(40.0, 25.0);
    click_text(&mut part, "Custom");
    click_text(&mut part, "Nut");
    click_text(&mut part, "M3");
    assert_eq!(size(&part), "M3 nut");
    assert_numbers(&part, r#"Across flats="5.8" Depth="2.65" Angle="0""#);
    assert!(part.ui_text("M3 nut").is_some(), "the field names it");
}

#[test]
fn a_type_switched_away_and_back_keeps_what_it_was() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:m5");
    part.msg("htype:counterbore");
    part.msg("value:depth=12");
    let screw = dumped(&part, "debug dump numbers:");
    click_text(&mut part, "Hexagon");
    assert_eq!(size(&part), "M5 nut", "the nut of the screw");
    assert_numbers(&part, r#"Across flats="8.3" Depth="4.95" Angle="0""#);
    part.msg("value:across_flats=9");
    click_text(&mut part, "D shaft");
    assert!(size(&part).ends_with("D shaft"), "{}", size(&part));
    click_text(&mut part, "Hexagon");
    assert_eq!(size(&part), "custom");
    assert_numbers(&part, r#"Across flats="9" Depth="4.95" Angle="0""#);
    click_text(&mut part, "Counterbore");
    assert_eq!(size(&part), "M5 Normal");
    assert_numbers(&part, &screw);
}

#[test]
fn a_type_switched_back_follows_another_size_picked_since() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:m5");
    part.msg("htype:hexagon");
    part.msg("htype:simple");
    part.msg("hsize:m3");
    part.msg("htype:hexagon");
    assert_eq!(size(&part), "M3 nut");
    part.msg("hsize:m6nut");
    part.msg("htype:simple");
    assert_eq!(size(&part), "M6 Normal");
}

#[test]
fn a_round_type_of_a_saved_nut_pocket_takes_the_screw_of_the_nut() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:m4nut");
    part.msg("accept");
    part.msg("edit:2");
    click_text(&mut part, "Simple");
    assert_eq!(size(&part), "M4 Normal");
    assert_numbers(&part, r#"Diameter="4.5" Depth="9" Tip angle="118""#);
}

#[test]
fn a_pocket_lines_up_with_the_long_side_of_the_face_it_is_placed_on() {
    let mut part = plate_with_hole(25.0, 40.0);
    part.msg("htype:hexagon");
    assert_eq!(
        dumped(&part, "debug dump pocket:"),
        "along=(0.000, 1.000) edge=stored"
    );
    part.msg("accept");
    part.msg("add:hole");
    assert_eq!(
        size(&part),
        "M5 nut",
        "the next hole starts as the last one"
    );
    assert_eq!(dumped(&part, "debug dump pocket:"), "along=none");
    part.click_world([18.0, 30.0, 20.0]);
    assert_eq!(
        dumped(&part, "debug dump pocket:"),
        "along=(0.000, 1.000) edge=stored"
    );
}

#[test]
fn the_hole_after_a_nut_pocket_starts_unturned_and_with_a_depth_of_its_own() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:m5nut");
    part.msg("value:angle=20");
    part.msg("accept");
    part.msg("add:hole");
    assert_numbers(&part, r#"Across flats="8.3" Depth="4.95" Angle="0""#);
    part.msg("hsize:6x4.5mm");
    assert_numbers(
        &part,
        r#"Diameter="6.25" Across flat="4.75" Depth="16.6" Angle="0""#,
    );
}

#[test]
fn a_nut_pocket_opened_on_a_selected_screw_hole_lines_up() {
    let mut part = plate_with_hole(25.0, 40.0);
    part.msg("hsize:m5nut");
    part.msg("accept");
    part.msg("add:hole");
    part.click_world([12.0, 28.0, 20.0]);
    part.msg("hsize:m5");
    part.msg("hextent:all");
    part.msg("accept");
    part.msg("add:hole");
    part.msg("hextent:distance");
    part.msg("hsize:m5nut");
    part.click_world([18.0, 10.0, 20.0]);
    part.msg("accept");
    part.click_world([12.0, 25.25, 20.0]);
    part.msg("add:hole");
    assert_eq!(size(&part), "M5 nut");
    assert!(dumped(&part, "debug dump fields:").contains("Center of a round edge"));
    assert_eq!(
        dumped(&part, "debug dump pocket:"),
        "along=(0.000, 1.000) edge=stored"
    );
}

#[test]
fn the_angle_handle_turns_a_pocket_in_the_view() {
    for start in [0, 30] {
        let mut part = plate_with_hole(40.0, 25.0);
        part.msg("hsize:m8nut");
        part.msg(&format!("value:angle={start}"));
        let grab = handle(&part);
        let center = part.on_screen([10.0, 10.0, 20.0]);
        let to = Point::new(
            2.0_f32.mul_add(center.x, -grab.x),
            2.0_f32.mul_add(center.y, -grab.y),
        );
        part.ui_drag(grab, to);
        let numbers = dumped(&part, "debug dump numbers:");
        let angle: f64 = numbers
            .split_once("Angle=\"")
            .and_then(|(_, rest)| rest.trim_end_matches('"').parse().ok())
            .expect("the pocket has an angle");
        assert!(
            (angle.abs() - 180.0).abs() < 45.0,
            "from {start}: {numbers}"
        );
    }
}

#[test]
fn a_nut_has_no_screw_fit_and_says_why_its_bottom_is_flat() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:m3nut");
    assert!(part.ui_text("Tap drill").is_none());
    part.msg("moreoptions");
    assert!(part
        .ui_text("Bottom, always flat for a hexagon or D")
        .is_some());
}

#[test]
fn a_flat_wider_than_the_shaft_says_what_to_enter() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:6x4.5mm");
    assert_numbers(
        &part,
        r#"Diameter="6.25" Across flat="4.75" Depth="10" Angle="0""#,
    );
    part.msg("value:across_flat=7");
    let status = dumped(&part, "debug dump status:");
    assert!(
        status.contains("The flat must cut into the round side"),
        "{status}"
    );
    assert_eq!(size(&part), "custom");
}

#[test]
fn a_small_screw_comes_back_from_both_pockets() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("hsize:m2");
    let screw = dumped(&part, "debug dump numbers:");
    for pocket in ["Hexagon", "D shaft", "Hexagon"] {
        click_text(&mut part, pocket);
    }
    assert_eq!(size(&part), "M2 nut");
    click_text(&mut part, "Simple");
    assert_eq!(size(&part), "M2 Normal");
    assert_numbers(&part, &screw);
}

#[test]
fn a_pocket_that_lost_its_edge_takes_another_one_picked_again() {
    let mut part = plate_with_hole(40.0, 25.0);
    part.msg("cancel");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-5.0, -5.0);
    part.click_sketch(45.0, 4.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("add:hole");
    part.click_world([20.0, 14.0, 20.0]);
    part.msg("hsize:6x4.5mm");
    part.msg("accept");
    part.msg("suppress:3");
    part.msg("edit:4");
    assert_eq!(
        dumped(&part, "debug dump status:"),
        "warning: Centers: The edge the pocket lines up with is on Extrude 2, which is suppressed, so the pocket keeps the direction it was placed in."
    );
    assert!(part.ui_text("Looks right").is_none(), "the edge comes back");
    assert!(part.ui_text("Pick again").is_some());
    part.msg("field:centers");
    part.click_world([30.0, 14.0, 20.0]);
    part.msg("accept");
    let built = part
        .view()
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open")
        .persistent
        .build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}
