//! The Size, Fit and Threaded of the Hole dialog, driven like a user: the numbers they fill, what
//! makes a hole a custom one, the thread it gets and the size a new hole starts with.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::ModelingOperation;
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

fn numbers(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump numbers:")
}

fn thread(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump thread:")
}

/// A Part with a 40 x 25 x 20 mm plate and an open Hole dialog, its hole 6 mm wide.
fn plate_with_hole_dialog() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("add:hole");
    part.msg("value:diameter=6");
    part
}

fn click_text(part: &mut WorkspaceHarness, text: &str) {
    let at = part
        .ui_text(text)
        .unwrap_or_else(|| panic!("`{text}` shows"))
        .center();
    part.ui_click(at);
}

#[test]
fn a_size_picked_from_the_list_fills_the_diameter() {
    let mut part = plate_with_hole_dialog();
    click_text(&mut part, "Custom");
    click_text(&mut part, "M4");
    assert_eq!(size(&part), "M4 Normal");
    assert!(
        numbers(&part).contains("Diameter=\"4.5\""),
        "{}",
        numbers(&part)
    );
    assert!(part.ui_text("M6").is_none(), "the list is closed");
}

#[test]
fn a_finger_picks_a_size() {
    let mut part = plate_with_hole_dialog();
    let field = part.ui_text("Custom").expect("the Size field shows");
    part.ui_tap(field.center());
    let row = part.ui_text("M4").expect("the list is open");
    part.ui_tap(row.center());
    assert_eq!(size(&part), "M4 Normal");
}

#[test]
fn a_typed_diameter_makes_the_hole_a_custom_one() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("value:diameter=5.6");
    assert_eq!(size(&part), "custom");
}

#[test]
fn escape_closes_the_open_list_and_keeps_the_dialog() {
    let mut part = plate_with_hole_dialog();
    click_text(&mut part, "Custom");
    assert!(part.ui_text("M5").is_some(), "the list is open");
    part.msg("escape");
    assert!(part.ui_text("M5").is_none(), "the list is closed");
    assert!(part.has_dialog());
}

#[test]
fn digits_and_enter_pick_from_the_open_list() {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hsize:m5");
    part.msg("hsize:list");
    part.ui_key("8");
    assert_eq!(size(&part), "M5 Normal", "a digit only marks a size");
    part.ui_key("Enter");
    assert_eq!(size(&part), "M8 Normal");
    assert!(part.has_dialog(), "Enter does not accept the hole");
    assert!(part.ui_text("M7").is_none(), "the list is closed");
}

#[test]
fn more_digits_find_a_longer_size() {
    let mut part = plate_with_hole_dialog();
    for (keys, found) in [
        (["1", "2"], "M12 Normal"),
        (["5", "3"], "M3 Normal"),
        (["ArrowDown", "ArrowDown"], "M4 Normal"),
        (["8", "ArrowUp"], "M7 Normal"),
    ] {
        part.msg("hsize:list");
        for key in keys {
            part.ui_key(key);
        }
        part.ui_key("Enter");
        assert_eq!(size(&part), found, "{keys:?}");
    }
}

#[test]
fn a_typed_number_ends_when_the_list_opens() {
    let mut part = plate_with_hole_dialog();
    // Goes on typing the 6 of the setup.
    part.ui_key("7");
    part.msg("hsize:list");
    part.ui_key("8");
    part.ui_key("Escape");
    assert!(part.has_dialog());
    assert_eq!(size(&part), "custom");
    assert!(
        numbers(&part).contains("Diameter=\"67\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn accept_closes_the_list_for_the_next_hole() {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hsize:list");
    part.msg("accept");
    part.msg("add:hole");
    assert!(part.has_dialog());
    assert!(part.ui_text("M7").is_none(), "the list is closed");
}

/// `To face` puts End face in the place of Depth, and Diameter stays.
#[test]
fn the_error_of_a_depth_goes_with_its_field() {
    let refused = |part: &WorkspaceHarness, number: &str| {
        let error = format!("{number}: Enter a length of at most 1 km.");
        part.dump().iter().any(|line| line.contains(&error))
    };
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hextent:distance");
    part.msg("value:depth=5000000");
    part.msg("value:diameter=5000000");
    assert!(refused(&part, "Depth"));
    part.msg("hextent:toface");
    assert!(!refused(&part, "Depth"));
    assert!(refused(&part, "Diameter"));
}

/// Whether the dialog shows `text`.
fn shows(part: &mut WorkspaceHarness, text: &str) -> bool {
    part.ui_text(text).is_some()
}

#[test]
fn the_line_under_size_names_a_standard_only_for_its_numbers() {
    let mut part = plate_with_hole_dialog();
    part.msg("htype:counterbore");
    part.msg("hsize:m5");
    let standard = "ISO 273, counterbore from DIN 974-1 for ISO 4762 screws.";
    let changed = "ISO 273. Counterbore changed by hand.";
    assert!(shows(&mut part, standard));
    part.msg("value:counterbore diameter=12");
    assert!(shows(&mut part, changed));
    part.msg("hfit:loose");
    assert!(shows(&mut part, changed), "another fit keeps the recess");
    part.msg("hsize:m5");
    assert!(shows(&mut part, standard));
    part.msg("htype:countersink");
    part.msg("value:countersink angle=82");
    assert!(shows(&mut part, "ISO 273. Countersink changed by hand."));
}

#[test]
fn the_first_counterbored_m10_hole_builds() {
    for steps in [
        ["htype:counterbore", "hsize:m10"],
        ["hsize:m10", "htype:counterbore"],
    ] {
        let mut part = plate_with_hole_dialog();
        part.msg("cancel");
        part.msg("add:hole");
        for step in steps {
            part.msg(step);
        }
        part.click_world([20.0, 12.0, 20.0]);
        assert!(
            numbers(&part).contains("=\"21.2\""),
            "{steps:?} {}",
            numbers(&part)
        );
        let dump = part.dump();
        let error = dump.iter().find(|l| l.contains("dump status: error"));
        assert_eq!(error, None, "{steps:?}");
    }
}

#[test]
fn one_undo_takes_back_every_number_of_a_size() {
    let mut part = plate_with_hole_dialog();
    part.msg("htype:counterbore");
    let before = numbers(&part);
    part.msg("hsize:m8");
    assert_ne!(numbers(&part), before);
    part.msg("undo");
    assert_eq!(numbers(&part), before);
    assert_eq!(size(&part), "custom");
}

#[test]
fn a_counterbore_after_another_size_takes_the_new_screws_head() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("htype:counterbore");
    part.msg("htype:simple");
    part.msg("hsize:m8");
    part.msg("htype:counterbore");
    let numbers = numbers(&part);
    assert!(numbers.contains("=\"15\""), "{numbers}");
    assert!(numbers.contains("=\"8.6\""), "{numbers}");
}

#[test]
fn a_new_hole_starts_with_the_size_of_the_last_one() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("hfit:tap");
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("accept");
    part.msg("add:hole");
    assert_eq!(size(&part), "M5 TapDrill");
    assert!(
        numbers(&part).contains("Diameter=\"4.2\""),
        "{}",
        numbers(&part)
    );
}

#[test]
fn a_selected_hole_row_names_the_size_of_the_hole() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("accept");
    part.msg("row:2");
    let bar = dumped(&part, "debug dump suggestions:");
    assert!(bar.contains("detail=Some(\"M5, normal fit\")"), "{bar}");
}

#[test]
fn a_click_on_threaded_drills_the_tap_drill_and_another_takes_the_thread_away() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    click_text(&mut part, "Threaded");
    assert_eq!(thread(&part), "M5 x 0.8");
    assert_eq!(size(&part), "M5 TapDrill");
    assert!(
        numbers(&part).contains("Diameter=\"4.2\""),
        "{}",
        numbers(&part)
    );
    click_text(&mut part, "Threaded");
    assert_eq!(thread(&part), "none");
    assert_eq!(size(&part), "M5 TapDrill");
}

#[test]
fn only_a_screw_shows_fit_and_a_custom_diameter_keeps_its_thread_control() {
    let mut part = plate_with_hole_dialog();
    assert!(part.ui_text("Tap drill").is_none());
    assert!(part.ui_text("Threaded").is_none());
    part.msg("hsize:m5");
    assert!(part.ui_text("Tap drill").is_some());
    click_text(&mut part, "Threaded");
    part.msg("value:diameter=4.4");
    assert_eq!(size(&part), "custom");
    assert_eq!(thread(&part), "M5 x 0.8");
    assert!(part.ui_text("Tap drill").is_none());
    assert!(part.ui_text("Make printable").is_some());
    click_text(&mut part, "Threaded");
    assert_eq!(thread(&part), "none");
    assert!(part.ui_text("Threaded").is_none());
}

#[test]
fn the_diameter_keeps_the_caret_when_typing_hides_fit() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    let field = part.ui_field("step-number-Diameter").unwrap();
    part.ui_click(field.center());
    part.ui_type("7");
    assert!(!shows(&mut part, "Tap drill"));
    part.ui_type(".25");
    part.ui_key("Enter");
    assert_eq!(drafted(&part).kind, HoleKind::Simple { diameter: 7.25 });
}

#[test]
fn a_custom_hole_with_a_thread_picks_the_tap_drill_of_another_size() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("hthread:on");
    part.msg("value:diameter=4.4");
    assert_eq!(size(&part), "custom");
    assert_eq!(thread(&part), "M5 x 0.8");
    part.msg("hsize:m6");
    assert_eq!(size(&part), "M6 TapDrill");
    assert_eq!(thread(&part), "M6 x 1");
}

#[test]
fn a_new_hole_starts_with_the_thread_of_the_last_one() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("hthread:on");
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("accept");
    part.msg("add:hole");
    assert_eq!(thread(&part), "M5 x 0.8");
}

#[test]
fn a_selected_hole_row_names_the_thread_of_the_hole() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("hthread:on");
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("accept");
    part.msg("row:2");
    let bar = dumped(&part, "debug dump suggestions:");
    assert!(bar.contains("detail=Some(\"M5 x 0.8 thread\")"), "{bar}");
}

#[test]
fn an_insert_picked_from_its_tab_fills_the_hole_and_its_depth() {
    let mut part = plate_with_hole_dialog();
    click_text(&mut part, "Custom");
    click_text(&mut part, "Insert");
    assert!(part.ui_text("M36").is_none(), "only inserts are listed");
    click_text(&mut part, "M3 x 4");
    assert_eq!(size(&part), "M3 x 4 Normal");
    let filled = numbers(&part);
    assert!(filled.contains("Diameter=\"4\" Depth=\"5\""), "{filled}");
    assert!(
        part.ui_text("M3 x 4 insert").is_some(),
        "the field names it"
    );
}

#[test]
fn tab_goes_through_the_groups_and_digits_find_a_size_in_them() {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hsize:list");
    part.ui_key("Tab");
    part.ui_key("Tab");
    part.ui_key("4");
    part.ui_key("Enter");
    assert_eq!(size(&part), "4 mm Normal");
    part.msg("hsize:list");
    assert!(
        part.ui_text("3.5 mm").is_some(),
        "the list opens at the group of the size"
    );
}

#[test]
fn the_next_hole_starts_as_the_last_insert_or_wood_screw() {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hsize:m4x8.1");
    part.msg("accept");
    part.msg("add:hole");
    let filled = numbers(&part);
    assert!(
        filled.contains("Diameter=\"5.65\" Depth=\"9.1\""),
        "{filled}"
    );
    part.click_world([25.0, 10.0, 20.0]);
    part.msg("hsize:5mm");
    part.msg("accept");
    part.msg("add:hole");
    let filled = numbers(&part);
    assert!(filled.contains("Countersink diameter=\"10\""), "{filled}");
}

#[test]
fn an_insert_picked_through_all_has_its_depth_once_drilled_to_one() {
    let mut part = plate_with_hole_dialog();
    part.msg("hextent:all");
    part.msg("hsize:m3x5.7");
    part.msg("hextent:distance");
    let filled = numbers(&part);
    assert!(filled.contains("Depth=\"6.7\""), "{filled}");
}

#[test]
fn a_typed_depth_comes_back_after_inserts_and_nuts_were_looked_at() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("value:depth=18");
    part.msg("hsize:m3x5.7");
    part.msg("hsize:m5nut");
    part.msg("hsize:m5");
    assert_eq!(
        numbers(&part),
        r#"Diameter="5.5" Depth="18" Tip angle="118""#
    );
    part.msg("hsize:m3x5.7");
    part.msg("hextent:all");
    part.msg("hsize:m5");
    part.msg("hextent:distance");
    assert_eq!(
        numbers(&part),
        r#"Diameter="5.5" Depth="18" Tip angle="118""#
    );
}

#[test]
fn enter_in_a_group_without_the_size_of_the_hole_changes_nothing() {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hsize:m4x8.1");
    let filled = numbers(&part);
    part.msg("hsize:list");
    part.ui_key("Tab");
    part.ui_key("Enter");
    assert_eq!(size(&part), "M4 x 8.1 Normal");
    assert_eq!(numbers(&part), filled);
    part.ui_key("4");
    part.ui_key("Enter");
    assert_eq!(size(&part), "4 mm Normal", "the list stayed open");
}

#[test]
fn the_tool_search_finds_hole_by_what_it_fits() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Search");
    shell.msg("newdoc");
    for word in [
        "nut",
        "insert",
        "heat-set insert",
        "hexagon",
        "D shaft",
        "shaft",
        "wood screw",
        "potentiometer",
    ] {
        let found = shell.found_tools(word);
        assert_eq!(
            found.first().map(|tool| tool.0.as_str()),
            Some("Hole"),
            "{word}: {found:?}"
        );
    }
}
/// Presses Tab until the ring is on the Size of the hole.
fn tab_to_size(part: &mut WorkspaceHarness) {
    for _ in 0..30 {
        part.ui_key("Tab");
        if part.ui_ring().as_deref() == Some("Size") {
            return;
        }
    }
    panic!("Tab never reaches Size");
}

#[test]
fn the_keyboard_opens_the_list_and_picks_a_size() {
    for (keys, picked) in [
        (&["ArrowDown"; 3][..], "M2.5 Normal"),
        (&["4"][..], "M4 Normal"),
    ] {
        let mut part = plate_with_hole_dialog();
        part.msg("hsize:custom");
        tab_to_size(&mut part);
        part.ui_key("Space");
        assert!(part.ui_text("M5").is_some(), "the list is open");
        for key in keys {
            part.ui_key(key);
        }
        part.ui_key("Enter");
        assert_eq!(size(&part), picked, "{keys:?}");
        assert!(part.has_dialog(), "Enter does not accept the hole");
        part.ui_key("Tab");
        assert_eq!(part.ui_ring().as_deref(), Some("Size"));
    }
}

/// The plate with an M10 hole for a thread and its open dialog.
fn plate_with_threaded_hole_dialog() -> WorkspaceHarness {
    let mut part = plate_with_hole_dialog();
    part.click_world([20.0, 12.5, 20.0]);
    part.msg("hsize:m10");
    part.msg("hthread:on");
    part
}

#[test]
fn make_printable_opens_a_thread_with_the_wall_and_size_of_the_hole() {
    let mut part = plate_with_hole_dialog();
    assert!(part.ui_text("Make printable").is_none(), "no thread yet");
    part.msg("hsize:m10");
    part.msg("hthread:on");
    let button = part.ui_text("Make printable").expect("the button shows");
    part.ui_click(button.center());
    assert!(
        dumped(&part, "debug dump draft:").contains("Hole 1"),
        "a hole without a place stays open"
    );
    part.click_world([20.0, 12.5, 20.0]);
    click_text(&mut part, "Make printable");
    assert!(part.ui_text("1 round face").is_some(), "{:#?}", part.dump());
    assert_eq!(size(&part), "M10");
    assert_eq!(thread(&part), "M10 x 1.5");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());

    // The hole leads back to its thread rather than to a second one.
    part.msg("edit:2");
    click_text(&mut part, "Edit printable thread");
    assert!(part.ui_text("1 round face").is_some(), "{:#?}", part.dump());
    part.msg("accept");
    assert_eq!(part.history_names().0.as_deref(), Some("Thread 1"));
}

#[test]
fn make_printable_takes_the_copies_of_a_pattern_too() {
    let mut part = plate_with_threaded_hole_dialog();
    part.msg("accept");
    part.msg("row:2");
    part.msg("add:pattern");
    part.msg("value:count=3");
    part.msg("value:spacing=12");
    part.msg("accept");
    part.msg("edit:2");
    click_text(&mut part, "Make printable");
    assert!(part.ui_text("2 round faces").is_some());
}

/// The plate with a printable M10 hole at x = 10 and the dialog of the hole open again.
fn plate_with_printable_hole_dialog() -> WorkspaceHarness {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 12.5, 20.0]);
    part.msg("hsize:m10");
    part.msg("hthread:on");
    click_text(&mut part, "Make printable");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
    part.msg("edit:2");
    part
}

#[test]
fn a_hole_of_another_size_says_what_its_thread_still_is() {
    let mut part = plate_with_printable_hole_dialog();
    let line = "The printable thread is still M10. Edit it to match.";
    assert!(!shows(&mut part, line));
    part.msg("hsize:m8");
    assert!(shows(&mut part, line), "{:#?}", part.dump());
    click_text(&mut part, "Edit printable thread");
    assert_eq!(thread(&part), "M8 x 1.25");
    assert!(shows(&mut part, "1 round face"));

    // The step only changes when it is accepted.
    part.msg("cancel");
    part.msg("edit:2");
    assert!(shows(&mut part, line));
    click_text(&mut part, "Edit printable thread");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
    part.msg("edit:2");
    assert!(!shows(&mut part, line));
}

#[test]
fn a_hole_with_one_more_copy_says_so_and_its_thread_takes_it() {
    let mut part = plate_with_hole_dialog();
    part.click_world([9.0, 12.5, 20.0]);
    part.msg("hsize:m10");
    part.msg("hthread:on");
    part.msg("accept");
    part.msg("row:2");
    part.msg("add:pattern");
    part.msg("value:count=2");
    part.msg("value:spacing=11");
    part.msg("accept");
    part.msg("edit:2");
    click_text(&mut part, "Make printable");
    assert!(shows(&mut part, "2 round faces"));
    part.msg("accept");
    // The pattern of the hole comes before its thread, which does not follow it.
    part.msg("edit:3");
    part.msg("value:count=3");
    part.msg("accept");
    part.msg("edit:2");
    let line = "The printable thread leaves out a hole. Edit it to match.";
    assert!(shows(&mut part, line), "{:#?}", part.dump());
    click_text(&mut part, "Edit printable thread");
    assert!(shows(&mut part, "3 round faces"), "{:#?}", part.dump());
    part.msg("accept");
    part.msg("edit:2");
    assert!(!shows(&mut part, line));
}

#[test]
fn a_suppressed_thread_is_no_thread_of_its_hole() {
    let mut part = plate_with_printable_hole_dialog();
    part.msg("cancel");
    part.msg("suppress:3");
    part.msg("edit:2");
    assert!(shows(&mut part, "Make printable"));
}

#[test]
fn a_shelled_hole_threads_its_bore_alone() {
    let mut part = plate_with_threaded_hole_dialog();
    part.msg("hextent:all");
    part.msg("accept");
    part.msg("add:shell");
    part.msg("value:thickness=2");
    part.wait(350);
    part.click_world([5.0, 5.0, 20.0]);
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
    part.msg("edit:2");
    click_text(&mut part, "Make printable");
    assert!(shows(&mut part, "1 round face"), "{:#?}", part.dump());
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
}

#[test]
fn undo_and_redo_step_through_make_printable() {
    let mut part = plate_with_threaded_hole_dialog();
    click_text(&mut part, "Make printable");
    part.msg("accept");
    let undone = |part: &WorkspaceHarness| part.history_names().0;
    assert_eq!(undone(&part).as_deref(), Some("Thread 1"));
    part.msg("undo");
    part.msg("edit:2");
    assert!(shows(&mut part, "Make printable"), "{:#?}", part.dump());
    part.msg("cancel");
    part.msg("undo");
    assert_eq!(undone(&part).as_deref(), Some("Extrude 1"));
    part.msg("redo");
    part.msg("redo");
    assert_eq!(undone(&part).as_deref(), Some("Thread 1"));
    part.msg("edit:2");
    assert!(shows(&mut part, "Edit printable thread"));
}

/// The hole of the open dialog.
fn drafted(part: &WorkspaceHarness) -> Hole {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::Hole(hole) = &draft.item.operation else {
        panic!("a hole, got {:?}", draft.item.operation);
    };
    hole.clone()
}

/// Accepts the hole of the open dialog at `at` and opens the next one.
fn next_hole(part: &mut WorkspaceHarness, at: [f64; 3]) {
    part.click_world(at);
    part.msg("accept");
    part.msg("add:hole");
}

#[test]
fn a_new_hole_starts_with_the_type_and_extent_of_the_last_one() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m4");
    part.msg("htype:countersink");
    part.msg("hextent:all");
    let last = drafted(&part);
    next_hole(&mut part, [10.0, 10.0, 20.0]);
    let new = drafted(&part);
    assert!(!new.is_placed(), "the place is no part of it");
    assert_eq!(new.kind, last.kind);
    assert!(matches!(new.kind, HoleKind::Countersink { .. }));
    assert_eq!(new.extent, ExtrudeExtent::ThroughAll);
    assert_eq!(size(&part), "M4 Normal");
}

#[test]
fn a_new_hole_keeps_a_recess_changed_by_hand_and_has_room_for_it() {
    let mut part = plate_with_hole_dialog();
    part.msg("hsize:m5");
    part.msg("htype:counterbore");
    part.msg("value:depth=18");
    part.msg("value:counterbore_depth=14");
    next_hole(&mut part, [10.0, 10.0, 20.0]);
    let new = drafted(&part);
    assert!(
        matches!(new.kind, HoleKind::Counterbore { bore_depth, .. } if (bore_depth - 14.0).abs() < 1e-9),
        "{:?}",
        new.kind
    );
    assert_eq!(new.extent, ExtrudeExtent::Blind { depth: 28.0 });
}

#[test]
fn the_hole_after_one_to_a_face_starts_at_a_distance() {
    let mut part = plate_with_hole_dialog();
    part.click_world([10.0, 10.0, 20.0]);
    part.msg("hextent:toface");
    part.msg("view:bottom");
    part.click_world([20.0, 10.0, 0.0]);
    assert!(drafted(&part).extent.ends_on_face_or_datum());
    part.msg("accept");
    part.msg("add:hole");
    // The face was a pick of the last hole, and twice the diameter is the depth a hole starts with.
    assert_eq!(drafted(&part).extent, ExtrudeExtent::Blind { depth: 12.0 });
}

#[test]
fn a_hole_on_a_face_says_how_to_make_the_next() {
    const NEXT: &str = "One hole for each step. Press Accept, then Hole again for the next.";
    let mut part = plate_with_hole_dialog();
    assert!(part.ui_text(NEXT).is_none(), "no hole yet");
    part.click_world([10.0, 10.0, 20.0]);
    assert!(part.ui_text(NEXT).is_some());
    let first = drafted(&part);
    part.click_world([25.0, 10.0, 20.0]);
    assert_eq!(drafted(&part), first, "a further click changes nothing");
    part.click_world([20.0, 0.0, 20.0]);
    part.click_world([25.0, 10.0, 20.0]);
    let hole = drafted(&part);
    assert_eq!(hole.references.len(), 1, "only the clicked edge");
    assert_eq!(hole.centers, first.centers);
}
