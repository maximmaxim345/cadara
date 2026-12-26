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

/// A Part with a round 10 mm plate, a hole `diameter` mm wide in its middle and an open Thread dialog.
fn plate_with_thread_dialog(diameter: f64) -> WorkspaceHarness {
    let mut part = rod_with_thread_dialog(diameter * 2.0, 10.0);
    part.msg("cancel");
    part.msg("add:hole");
    part.msg(&format!("value:diameter={diameter}"));
    part.click_world([0.0, 0.0, 10.0]);
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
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
fn play_and_left_hand_chosen_first_leave_the_fit_to_the_face() {
    let mut part = rod_with_thread_dialog(10.0, 50.0);
    part.msg("value:play=0.2");
    part.msg("tleft");
    click_side(&mut part, 10.0);
    assert_eq!(size(&part), "M10");
    assert!(thread(&part).contains("left"), "{}", thread(&part));
    let filled = numbers(&part);
    assert!(filled.contains("Length=\"20\""), "{filled}");
    assert!(filled.contains("Play=\"0.2\""), "{filled}");
}

#[test]
fn a_size_picked_first_leaves_the_length_to_the_face() {
    let mut part = rod_with_thread_dialog(10.0, 50.0);
    part.msg("tsize:m8");
    click_side(&mut part, 10.0);
    assert_eq!(size(&part), "M8");
    assert!(
        numbers(&part).contains("Length=\"16\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn a_length_typed_first_leaves_the_size_to_the_face() {
    let mut part = rod_with_thread_dialog(12.0, 50.0);
    part.msg("tlength:distance");
    part.msg("value:length=7");
    click_side(&mut part, 12.0);
    assert_eq!(size(&part), "M12");
    assert!(
        numbers(&part).contains("Length=\"7\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn a_hole_as_wide_as_a_screw_tells_the_size_it_takes() {
    let hint = "A 10 mm hole fits M12. M10 needs 8.5 mm.";
    let mut part = plate_with_thread_dialog(10.0);
    // The far wall of the hole, where the starting view looks into it.
    part.click_world([-3.5355, 3.5355, 9.0]);
    assert_eq!(size(&part), "M12");
    assert!(shows(&mut part, hint));
    part.msg("tsize:m14");
    assert!(!shows(&mut part, hint));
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

#[test]
fn a_wide_rod_starts_as_a_jar_lid() {
    let mut part = rod_with_thread_dialog(45.0, 14.0);
    part.click_world([15.91, -15.91, 6.0]);
    assert_eq!(thread(&part), "Jar lid, 4 mm pitch");
    let filled = numbers(&part);
    assert_eq!(filled, "Pitch=\"4\" Length=\"8\" Play=\"0.2\"");
    assert!(!shows(&mut part, "Size"));
    assert!(!shows(&mut part, "Diameter"));
    assert!(shows(
        &mut part,
        "The other half: a 47.4 mm hole in the lid with the same pitch and play."
    ));
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
}

#[test]
fn another_kind_fits_its_own_numbers() {
    let mut part = rod_with_thread_dialog(10.0, 50.0);
    click_side(&mut part, 10.0);
    assert!(shows(
        &mut part,
        "The other half: an 8.5 mm hole with an inside thread, M10."
    ));
    let lid = part.ui_text("Jar lid").expect("the Kind shows");
    part.ui_tap(lid.center());
    assert_eq!(numbers(&part), "Pitch=\"3\" Length=\"6\" Play=\"0.2\"");
    part.msg("tkind:screw");
    assert_eq!(size(&part), "M10");
    assert_eq!(numbers(&part), "Length=\"20\" Play=\"0.15\"");
    part.msg("undo");
    assert_eq!(thread(&part), "Jar lid, 3 mm pitch");
}

#[test]
fn a_kind_chosen_first_stays_and_so_does_a_typed_play() {
    let mut part = rod_with_thread_dialog(10.0, 50.0);
    part.msg("tkind:jarlid");
    part.msg("value:play=0.1");
    click_side(&mut part, 10.0);
    assert_eq!(numbers(&part), "Pitch=\"3\" Length=\"6\" Play=\"0.1\"");
    part.msg("tkind:screw");
    assert_eq!(numbers(&part), "Length=\"20\" Play=\"0.1\"");
}

#[test]
fn each_kind_starts_with_the_play_it_had_last() {
    let mut part = rod_with_thread_dialog(45.0, 14.0);
    part.click_world([15.91, -15.91, 6.0]);
    part.msg("value:play=0.3");
    part.msg("accept");
    part.msg("add:thread");
    assert!(
        numbers(&part).contains("Play=\"0.15\""),
        "{}",
        numbers(&part)
    );
    part.msg("tkind:jarlid");
    assert!(
        numbers(&part).contains("Play=\"0.3\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn the_line_for_the_other_half_follows_a_parameter() {
    let mut part = rod_with_thread_dialog(45.0, 14.0);
    part.msg("cancel");
    part.msg("addparam:p=4 mm");
    part.msg("add:thread");
    part.click_world([15.91, -15.91, 6.0]);
    part.msg("value:pitch=p");
    assert!(shows(
        &mut part,
        "The other half: a 47.4 mm hole in the lid with the same pitch and play."
    ));
    part.msg("accept");
    part.msg("editparam:p");
    part.msg("paramexpr:3 mm");
    part.msg("paramcommit");
    part.msg("edit:2");
    assert!(shows(
        &mut part,
        "The other half: a 46.8 mm hole in the lid with the same pitch and play."
    ));
}

#[test]
fn another_kind_drops_the_parameter_of_the_pitch() {
    let mut part = rod_with_thread_dialog(45.0, 14.0);
    part.msg("cancel");
    part.msg("addparam:p=2 mm");
    part.msg("add:thread");
    part.click_world([15.91, -15.91, 6.0]);
    part.msg("tkind:screw");
    part.msg("value:pitch=p");
    part.msg("tlength:distance");
    part.msg("value:length=3*p");
    part.msg("tkind:jarlid");
    let filled = numbers(&part);
    assert!(filled.contains("Pitch=\"4\""), "{filled}");
    assert!(
        filled.contains("Length=\"3*p\""),
        "a typed length stays: {filled}"
    );
    assert!(shows(
        &mut part,
        "The other half: a 47.4 mm hole in the lid with the same pitch and play."
    ));
}

#[test]
fn undo_takes_back_that_a_kind_was_chosen_by_hand() {
    let mut part = rod_with_thread_dialog(10.0, 12.0);
    part.msg("value:diameter=12");
    part.msg("tkind:jarlid");
    part.msg("undo");
    click_side(&mut part, 10.0);
    assert_eq!(thread(&part), "12 x 1.5", "the typed diameter stays");
    let mut part = rod_with_thread_dialog(45.0, 14.0);
    part.msg("tkind:jarlid");
    part.msg("tkind:screw");
    part.msg("undo");
    part.msg("undo");
    part.click_world([15.91, -15.91, 6.0]);
    assert_eq!(thread(&part), "Jar lid, 4 mm pitch");
}

#[test]
fn the_line_for_the_other_half_follows_the_units() {
    let mut part = rod_with_thread_dialog(45.0, 14.0);
    part.msg("units:in");
    part.click_world([15.91, -15.91, 6.0]);
    part.msg("tleft");
    assert!(shows(
        &mut part,
        "The other half: a 1.866 in hole in the lid with the same pitch and play, left hand."
    ));
}

#[test]
fn the_line_of_a_wide_wall_follows_the_units() {
    let mut part = rod_with_thread_dialog(16.0, 20.0);
    part.msg("tsize:m10");
    click_side(&mut part, 16.0);
    part.settle();
    assert_eq!(
        dumped(&part, "debug dump status: info:"),
        "This face is 16 mm wide, so 6.3 mm is turned off for M10."
    );
    part.msg("units:in");
    part.settle();
    assert_eq!(
        dumped(&part, "debug dump status: info:"),
        "This face is 0.6299 in wide, so 0.248 in is turned off for M10."
    );
}

/// Clicks the side of a rod `height` mm up where the starting view sees it.
fn click_rod(part: &mut WorkspaceHarness, diameter: f64, height: f64) {
    let across = diameter / 2.0 * std::f64::consts::FRAC_1_SQRT_2;
    part.click_world([across, -across, height]);
}

/// A Part with an M10 rod threaded over its upper 20 of 40 mm.
fn stud() -> WorkspaceHarness {
    let mut part = rod_with_thread_dialog(10.0, 40.0);
    click_side(&mut part, 10.0);
    part.msg("accept");
    part
}

#[test]
fn a_click_anywhere_on_a_thread_picks_all_of_it() {
    let mut part = stud();
    // Steps of less than a third of the pitch meet crests, flanks, the groove and the edges between them.
    for tenths in (240..300).step_by(4) {
        click_rod(&mut part, 9.0, f64::from(tenths) / 10.0);
        let line = dumped(&part, "debug dump suggestions:");
        assert!(
            line.starts_with("selection=Some(\"Thread M10 x 1.5\")"),
            "{tenths}: {line}"
        );
        assert!(
            line.contains("Edit thread") && line.contains("Measure"),
            "{line}"
        );
        part.msg("escape");
        // Else the next click makes a double click.
        part.wait(350);
    }
    click_rod(&mut part, 10.0, 8.0);
    let line = dumped(&part, "debug dump suggestions:");
    assert!(
        line.starts_with("selection=Some(\"1 face\")"),
        "the shank is no thread: {line}"
    );
}

/// What the suggestion bar says after a click on the thread `height` mm up the 10 mm rod.
fn picked_at(part: &mut WorkspaceHarness, height: f64) -> String {
    // Else the click makes a double click.
    part.wait(350);
    click_rod(part, 9.0, height);
    dumped(part, "debug dump suggestions:")
}

#[test]
fn a_thread_is_whole_again_after_a_field_of_features_closes() {
    for close in ["accept", "cancel"] {
        let mut part = stud();
        part.msg("add:pattern");
        part.msg("field:features");
        click_rod(&mut part, 9.0, 27.3);
        part.msg(close);
        assert!(!part.has_dialog(), "{:#?}", part.dump());
        part.msg("escape");
        let line = picked_at(&mut part, 27.3);
        assert!(
            line.starts_with("selection=Some(\"Thread"),
            "{close}: {line}"
        );
    }
}

#[test]
fn two_threads_on_one_rod_pick_apart() {
    let mut part = rod_with_thread_dialog(10.0, 24.0);
    click_side(&mut part, 10.0);
    part.msg("tlength:distance");
    part.msg("value:length=9");
    part.msg("accept");
    part.msg("add:thread");
    click_side(&mut part, 10.0);
    part.msg("tlength:distance");
    part.msg("value:length=9");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
    for (height, name) in [(20.0, "Thread 1"), (4.0, "Thread 2")] {
        let line = picked_at(&mut part, height);
        assert!(
            line.starts_with("selection=Some(\"Thread M10 x 1.5\")"),
            "{line}"
        );
        part.msg("suggest:1");
        let draft = dumped(&part, "debug dump draft:");
        assert!(draft.contains(name), "{height}: {draft}");
        part.msg("cancel");
        part.msg("escape");
    }
}

#[test]
fn a_click_beside_a_thread_takes_the_face_behind_it() {
    let mut part = rod_with_thread_dialog(30.0, 5.0);
    part.msg("cancel");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(5.0, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:25");
    part.msg("accept");
    part.msg("add:thread");
    click_rod(&mut part, 10.0, 15.0);
    part.msg("accept");
    for tool in ["extrude", "shell"] {
        part.msg(&format!("add:{tool}"));
        part.wait(350);
        // Over the plate, 6 px right of the outline of the thread.
        let beside = part.on_screen([3.44, 3.44, 5.0]) + iced::Vector::new(6.0, -30.0);
        part.move_to(beside);
        part.press();
        part.release();
        let line = dumped(&part, "debug dump selected:");
        assert!(line.contains("ExtrudeCap"), "{tool}: {line}");
        part.msg("cancel");
    }
}

#[test]
fn a_double_click_on_the_copy_of_a_thread_opens_the_thread() {
    let mut part = stud();
    click_rod(&mut part, 9.0, 27.0);
    part.msg("add:pattern");
    part.msg("value:count=2");
    part.msg("value:spacing=30");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
    part.wait(350);
    part.double_click_world([33.18, -3.18, 27.0]);
    let draft = dumped(&part, "debug dump draft:");
    assert!(draft.contains("Thread 1"), "{draft}");
}

#[test]
fn a_joint_takes_the_rim_of_the_lead_in_of_a_thread() {
    let mut part = stud();
    part.create_tab(cadara_lib::workspaces::ASSEMBLY, "/Assembly");
    for x in ["0", "30"] {
        part.msg("insertsrc:1");
        part.msg(&format!("value:x={x}"));
        part.msg("accept");
    }
    part.msg("escape");
    part.msg("joint");
    // On the cone, a little off the flat end.
    part.move_to(part.on_screen([2.86, -2.86, 39.9]));
    let line = dumped(&part, "debug dump hovered snap:");
    assert!(
        line.starts_with("CircleCenter") && line.contains("origin=(0, 0, 40)"),
        "{line}"
    );
    // Further down it is the axis of the thread.
    part.move_to(part.on_screen([3.4, -3.4, 30.0]));
    let line = dumped(&part, "debug dump hovered snap:");
    assert!(line.starts_with("CylinderAxis"), "{line}");
}

/// The dump line of Measure once the kernel answered, which it does off the drawing thread.
///
/// # Panics
/// Panics when it takes longer than 30 s.
fn measured(part: &WorkspaceHarness) -> String {
    let start = std::time::Instant::now();
    loop {
        let line = dumped(part, "debug dump measure:");
        if !line.contains("computing=true") {
            return line;
        }
        assert!(start.elapsed().as_secs() < 30, "still measuring: {line}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// The first distance in the dump line `measured` of Measure.
fn distance(measured: &str) -> f64 {
    let rest = measured.split("[Distance(").nth(1).unwrap();
    rest.split(')').next().unwrap().parse().unwrap()
}

#[test]
fn measure_takes_the_thread_as_one() {
    let mut part = stud();
    part.msg("measure");
    click_rod(&mut part, 9.0, 27.0);
    let line = measured(&part);
    assert!(
        !line.contains("Area") && line.contains("Diameter(9.7"),
        "{line}"
    );
    assert!(shows(&mut part, "Thread"));
    // The middle of the top. Only the uppermost turn begins within 1 mm of it, 4.85 mm to the side.
    part.wait(350);
    part.click_world([0.0, 0.0, 40.0]);
    let line = measured(&part);
    assert!((4.85..4.96).contains(&distance(&line)), "{line}");
}

#[test]
fn a_pattern_repeats_a_picked_thread_with_its_wall() {
    let mut part = stud();
    click_rod(&mut part, 9.0, 27.0);
    part.msg("add:pattern");
    assert!(shows(&mut part, "2 features"), "{:#?}", part.dump());
}

#[test]
fn a_field_of_features_still_takes_the_thread_alone() {
    let mut part = stud();
    part.msg("add:pattern");
    part.msg("field:features");
    // A flank, whose face the Thread step made.
    click_rod(&mut part, 9.0, 27.3);
    assert!(shows(&mut part, "1 feature"));
}

#[test]
fn a_box_over_a_part_of_a_thread_takes_all_of_it() {
    let mut part = stud();
    // To the left, so the box takes what it crosses.
    let from = part.on_screen([4.0, -4.0, 28.0]) + iced::Vector::new(6.0, 0.0);
    let to = part.on_screen([4.0, -4.0, 25.0]) - iced::Vector::new(6.0, 0.0);
    part.msg("boxselect");
    part.move_to(from);
    part.press();
    for step in 1..=6u8 {
        part.wait(30);
        part.move_to(from + (to - from) * (f32::from(step) / 6.0));
    }
    part.release();
    let line = dumped(&part, "debug dump suggestions:");
    assert!(
        line.starts_with("selection=Some(\"Thread M10 x 1.5\")"),
        "{line}"
    );
}

#[test]
fn an_axis_field_takes_the_axis_of_a_thread() {
    let mut part = stud();
    part.msg("add:pattern");
    part.msg("ptype:circular");
    part.msg("field:axis");
    // Beside the middle, where the Z axis draws.
    part.click_world([4.4, -0.9, 27.3]);
    assert!(shows(&mut part, "Thread M10 x 1.5"), "{:#?}", part.dump());
}

#[test]
fn an_assembly_picks_each_placed_thread_as_one() {
    let mut part = stud();
    part.create_tab(cadara_lib::workspaces::ASSEMBLY, "/Assembly");
    for x in ["0", "30"] {
        part.msg("insertsrc:1");
        part.msg(&format!("value:x={x}"));
        part.msg("accept");
    }
    // The placed part is still selected.
    part.msg("escape");
    part.msg("measure");
    part.click_world([33.18, -3.18, 27.0]);
    let line = measured(&part);
    assert!(line.contains("[Radius(4.8"), "{line}");
    part.wait(350);
    part.click_world([3.18, -3.18, 27.0]);
    let line = measured(&part);
    assert!((distance(&line) - 20.3).abs() < 1e-6, "{line}");
    assert!(line.contains("AxisDistance(30"), "{line}");
}
