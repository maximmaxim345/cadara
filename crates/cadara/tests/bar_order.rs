//! The suggestion bar while nothing is selected: its tiles keep their places, and it says what to
//! do next instead of showing empty places.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};

fn bar(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .rev()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the bar is logged")
}

/// The labels between `from` and the next `]`.
fn labels(bar: &str, from: &str) -> Vec<String> {
    let start = bar.find(from).expect("the bar logs it") + from.len();
    let list = &bar[start..];
    let list = &list[list.find('[').expect("a list") + 1..];
    let list = &list[..list.find(']').expect("a list ends")];
    list.split(", ")
        .map(|label| label.trim_matches('"').to_owned())
        .filter(|label| !label.is_empty())
        .collect()
}

fn tiles(part: &WorkspaceHarness) -> Vec<String> {
    labels(&bar(part), " detail=")
}

fn greyed(part: &WorkspaceHarness) -> Vec<String> {
    labels(&bar(part), " greyed=")
}

fn sketching() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

fn rectangle(part: &mut WorkspaceHarness) {
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("tool:select");
}

fn extruded() -> WorkspaceHarness {
    let mut part = sketching();
    rectangle(&mut part);
    part.msg("suggest:1");
    part.msg("accept");
    part.msg("escape");
    part
}

#[test]
fn the_tiles_of_a_sketch_keep_their_places_while_it_is_drawn() {
    let mut part = sketching();
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("tool:select");
    assert_eq!(tiles(&part), ["Finish and extrude", "Finish", "Show free"]);
    assert_eq!(greyed(&part), ["Finish and extrude"], "nothing is closed");

    part.msg("tool:line");
    part.click_sketch(40.0, 25.0);
    part.click_sketch(0.0, 0.0);
    part.msg("tool:select");
    assert_eq!(tiles(&part), ["Finish and extrude", "Finish", "Show free"]);
    assert_eq!(greyed(&part), [""; 0], "the triangle is closed");

    part.msg("suggest:3");
    assert!(part.view_state().tools.show_free);
    assert_eq!(
        tiles(&part),
        ["Finish and extrude", "Finish", "Hide free"],
        "Hide free stands where Show free was"
    );
    part.msg("suggest:3");
    assert!(!part.view_state().tools.show_free);

    part.msg("suggest:1");
    assert!(part.ui_text("Distance").is_some(), "Extrude is open");
}

#[test]
fn an_empty_sketch_offers_what_to_draw_with() {
    let mut part = sketching();
    assert_eq!(tiles(&part), ["Line", "Rect", "Circle", "Finish"]);
    part.msg("suggest:2");
    assert!(bar(&part).contains("2-point rectangle"), "{}", bar(&part));

    let mut part = sketching();
    part.resize(390.0, 844.0, true);
    assert_eq!(tiles(&part), ["Finish"], "the strip has the drawing tools");
}

#[test]
fn a_sketch_a_step_uses_offers_no_second_extrude() {
    let mut part = extruded();
    part.msg("edit:0");

    assert_eq!(tiles(&part), ["Finish", "Show free"]);
}

#[test]
fn a_part_with_nothing_selected_says_how_to_go_on() {
    let mut part = WorkspaceHarness::part();
    assert_eq!(tiles(&part), ["Sketch", "Import"]);

    let mut drawn = sketching();
    rectangle(&mut drawn);
    drawn.msg("accept");
    drawn.msg("escape");
    assert_eq!(tiles(&drawn), ["Sketch", "Extrude", "Revolve"]);
    assert!(bar(&drawn).contains("detail=None"), "there is no face yet");

    part = extruded();
    assert_eq!(tiles(&part), ["Sketch", "Measure", "Export"]);
    let line = bar(&part);
    assert!(
        line.contains("Nothing selected") && line.contains("a face or an edge"),
        "{line}"
    );
    part.msg("suggest:3");
    assert!(part.ui_text("STEP").is_some(), "Export is open");
}

#[test]
fn a_sketch_says_in_plain_words_what_is_still_free() {
    let mut part = sketching();
    rectangle(&mut part);
    assert!(
        bar(&part).contains("sizes or places are still free"),
        "{}",
        bar(&part)
    );
    assert!(part.ui_text("Fully defined, nothing can move").is_none());
    for (x, y) in [(20.0, 0.0), (40.0, 12.0)] {
        part.click_sketch(x, y);
        part.ui_key("Enter");
        part.ui_key("Enter");
        part.click_sketch(-60.0, -40.0);
    }
    part.msg("tool:select");
    assert!(
        bar(&part).contains("Fully defined, nothing can move"),
        "{}",
        bar(&part)
    );
    assert_eq!(tiles(&part), ["Finish and extrude", "Finish"]);
}

/// Whether the group `More` starts with is called `Next`, else it is for the selection.
fn more_says_next(shell: &mut ShellHarness) -> bool {
    shell.msg("gallery:more");
    let next = shell.shows_text("Next");
    assert_ne!(next, shell.shows_text("For this selection"));
    shell.msg("gallery:close");
    next
}

#[test]
fn more_calls_its_first_group_next_while_nothing_is_selected() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    assert!(more_says_next(&mut shell), "an empty part");

    for msg in ["add:sketch", "plane:xy", "finish"] {
        shell.workspace_msg(msg);
        shell.settle_page();
    }
    shell.workspace_msg("row:0");
    shell.settle_page();
    assert!(!more_says_next(&mut shell), "the sketch is selected");

    shell.msg("newassembly");
    shell.settle_page();
    assert!(more_says_next(&mut shell), "an empty assembly");
}

#[test]
fn two_faces_offer_measure_first_and_both_are_picked() {
    let mut part = extruded();
    part.msg("fit");
    part.click_world([20.0, 12.5, 10.0]);
    part.click_world([20.0, 0.0, 5.0]);
    assert_eq!(tiles(&part)[0], "Measure");
    part.msg("suggest:1");
    assert!(part
        .dump()
        .iter()
        .any(|line| line.starts_with("debug dump measure:") && line.contains("picks=2")));
}

#[test]
fn a_closed_region_offers_extrude_and_an_edge_offers_fillet_and_chamfer() {
    let mut part = sketching();
    rectangle(&mut part);
    part.msg("finish");
    part.msg("escape");
    part.msg("fit");
    part.click_world([20.0, 12.5, 0.0]);
    assert_eq!(tiles(&part)[0], "Extrude");
    part.msg("suggest:1");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
    part.click_world([20.0, 0.0, 10.0]);
    assert_eq!(&tiles(&part)[..2], ["Fillet", "Chamfer"]);
}
