//! The Thread dialog, driven like a user: what a round face fits it to, what its size, extent
//! and play change and what a new thread starts with.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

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

fn numbers(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump numbers:")
}

fn thread(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump thread:")
}

/// A Part with a rod `diameter` mm wide and `height` mm tall and an open Thread dialog.
fn rod_with_thread_dialog(diameter: f64, height: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(diameter / 2.0, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
    part.msg("add:thread");
    part
}

/// Clicks the side of the rod, 6 mm up where the starting view sees it.
fn click_side(part: &mut WorkspaceHarness, diameter: f64) {
    let across = diameter / 2.0 * std::f64::consts::FRAC_1_SQRT_2;
    part.click_world([across, -across, 6.0]);
}

/// Whether the dialog shows `text`.
fn shows(part: &mut WorkspaceHarness, text: &str) -> bool {
    part.ui_text(text).is_some()
}

#[test]
fn the_picked_rod_sets_size_and_extent() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    click_side(&mut part, 10.0);
    assert_eq!(size(&part), "M10");
    assert_eq!(thread(&part), "M10 x 1.5");
    let filled = numbers(&part);
    assert_eq!(filled, "Play=\"0.15\"", "the size gives the others");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
}

#[test]
fn a_picked_face_cleared_and_picked_again_is_measured_whole() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    click_side(&mut part, 10.0);
    assert!(
        part.view_state().inbox.preview.is_some(),
        "the thread shows while its faces are picked"
    );
    click_side(&mut part, 10.0);
    click_side(&mut part, 10.0);
    assert_eq!(size(&part), "M10");
    assert!(shows(&mut part, "1 round face"));
}

#[test]
fn a_long_rod_is_threaded_over_twice_its_diameter() {
    let mut part = rod_with_thread_dialog(10.0, 50.0);
    click_side(&mut part, 10.0);
    assert!(
        numbers(&part).contains("Length=\"20\""),
        "{}",
        numbers(&part)
    );
    part.msg("tlength:whole");
    assert!(shows(&mut part, "Whole face"));
    part.msg("tlength:distance");
    assert!(
        numbers(&part).contains("Length=\"20\""),
        "the distance comes back: {}",
        numbers(&part)
    );
}

#[test]
fn a_distance_starts_at_one_diameter() {
    let mut part = rod_with_thread_dialog(10.0, 18.0);
    click_side(&mut part, 10.0);
    assert!(!numbers(&part).contains("Length"), "{}", numbers(&part));
    part.msg("tlength:distance");
    assert!(
        numbers(&part).contains("Length=\"10\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn a_rod_of_no_screw_size_gets_a_custom_thread() {
    let mut part = rod_with_thread_dialog(13.0, 12.0);
    click_side(&mut part, 13.0);
    assert_eq!(size(&part), "custom");
    assert!(
        numbers(&part).contains("Diameter=\"13\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn a_size_picked_first_stays_when_the_face_is_picked() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    part.msg("tsize:m8");
    click_side(&mut part, 10.0);
    assert_eq!(size(&part), "M8");
}

#[test]
fn custom_keeps_the_numbers_of_the_size() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    click_side(&mut part, 10.0);
    part.msg("tsize:custom");
    assert_eq!(size(&part), "custom");
    let filled = numbers(&part);
    assert!(filled.contains("Diameter=\"10\""), "{filled}");
    assert!(filled.contains("Pitch=\"1.5\""), "{filled}");
}

#[test]
fn a_new_thread_starts_with_the_play_of_the_last_one() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    assert!(
        numbers(&part).contains("Play=\"0.15\""),
        "{}",
        numbers(&part)
    );
    click_side(&mut part, 10.0);
    part.msg("value:play=0.2");
    part.msg("accept");
    part.msg("add:thread");
    assert!(
        numbers(&part).contains("Play=\"0.2\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn a_finger_picks_a_size_and_left_hand() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    click_side(&mut part, 10.0);
    part.msg("tsize:custom");
    let field = part.ui_text("Custom").expect("the Size field shows");
    part.ui_tap(field.center());
    let row = part.ui_text("M4").expect("the list is open");
    part.ui_tap(row.center());
    assert_eq!(size(&part), "M4");
    let left = part.ui_text("Left hand").expect("the checkbox shows");
    part.ui_tap(left.center());
    assert!(thread(&part).contains("left"), "{}", thread(&part));
}

#[test]
fn undo_steps_back_through_the_dialog() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    click_side(&mut part, 10.0);
    part.msg("tsize:m8");
    part.msg("undo");
    assert_eq!(size(&part), "M10");
}
