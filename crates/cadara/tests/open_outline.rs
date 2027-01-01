//! What the app says while a sketch encloses nothing: in the sketch once the user stops drawing,
//! and in a step that waits for a closed shape.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

const IN_SKETCH: &str = "Open outline. Join the marked ends to extrude it.";
const IN_EXTRUDE: &str =
    "Sketch 1 has no closed shape to extrude. Join the ends marked in the view.";
const PICK: &str = "Pick the regions or faces to extrude.";

fn sketching() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// Draws one chain through `points` and ends it, which hands back to Select.
fn chain(part: &mut WorkspaceHarness, points: &[(f64, f64)]) {
    part.msg("tool:line");
    for (x, y) in points {
        part.click_sketch(*x, *y);
    }
    part.msg("tool:select");
}

fn shows(part: &mut WorkspaceHarness, text: &str) -> bool {
    part.ui_text(text).is_some()
}

/// The suggestion bar as the dump logs it last.
fn bar(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .rev()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the bar is logged")
}

/// Three sides of a rectangle.
const THREE_SIDES: [(f64, f64); 4] = [(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)];

/// Loose ends the view rings.
fn ringed(part: &WorkspaceHarness) -> usize {
    let state = part.view_state();
    state
        .inbox
        .ringed_outline
        .and_then(|sketch| {
            let open = &state.outbox.outlines.open;
            open.iter().find(|outline| outline.sketch == sketch)
        })
        .map_or(0, |outline| outline.ends.len())
}

#[test]
fn an_open_outline_says_so_once_nothing_is_drawn() {
    let mut part = sketching();
    part.msg("tool:line");
    for (x, y) in THREE_SIDES {
        part.click_sketch(x, y);
    }
    assert!(!shows(&mut part, IN_SKETCH), "the chain still runs");
    assert_eq!(ringed(&part), 0);

    part.msg("tool:select");

    assert!(shows(&mut part, IN_SKETCH));
    assert_eq!(ringed(&part), 2);

    chain(&mut part, &[(0.0, 25.0), (0.0, 0.0)]);
    assert!(!shows(&mut part, IN_SKETCH), "the outline is closed");
    assert_eq!(ringed(&part), 0);
}

#[test]
fn the_bar_calls_no_open_outline_fully_defined() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES);
    assert!(!bar(&part).contains("Open outline"), "{}", bar(&part));

    for (x, y) in [(20.0, 0.0), (40.0, 12.0), (20.0, 25.0)] {
        part.click_sketch(x, y);
        part.ui_key("Enter");
        part.ui_key("Enter");
        part.click_sketch(-60.0, -40.0);
    }

    assert!(shows(&mut part, IN_SKETCH));
    let line = bar(&part);
    assert!(
        line.contains("Open outline, join the marked ends") && !line.contains("Fully defined"),
        "{line}"
    );

    chain(&mut part, &[(0.0, 25.0), (0.0, 0.0)]);
    assert!(bar(&part).contains("Fully defined"), "{}", bar(&part));
}

#[test]
fn the_start_of_a_drawing_and_a_path_of_two_lines_say_nothing() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES[..2]);
    assert!(!shows(&mut part, IN_SKETCH), "one line");
    chain(&mut part, &THREE_SIDES[1..3]);
    assert!(!shows(&mut part, IN_SKETCH), "a corner of two lines");
}

#[test]
fn construction_lines_count_for_nothing() {
    let mut part = sketching();
    part.msg("tool:line");
    part.key("x");
    for (x, y) in THREE_SIDES {
        part.click_sketch(x, y);
    }
    part.msg("tool:select");
    assert!(!shows(&mut part, IN_SKETCH));
}

#[test]
fn extrude_names_the_open_sketch_and_opens_it() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES);
    part.msg("finish");
    assert_eq!(ringed(&part), 0, "a finished sketch is left alone");

    part.msg("add:extrude");

    assert!(shows(&mut part, IN_EXTRUDE));
    assert!(!shows(&mut part, PICK), "there is nothing to pick");
    assert_eq!(ringed(&part), 2);

    let edit = part.ui_text("Edit Sketch 1").expect("the button shows");
    part.ui_click(edit.center());

    assert!(!shows(&mut part, IN_EXTRUDE));
    assert!(shows(&mut part, IN_SKETCH), "the sketch is open");
}

#[test]
fn extrude_says_nothing_while_a_shown_sketch_has_a_shape() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES);
    part.msg("finish");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(60.0, 0.0);
    part.click_sketch(80.0, 10.0);
    part.msg("finish");

    part.msg("add:extrude");

    assert!(!shows(&mut part, IN_EXTRUDE));
    part.msg("clear:profiles");
    assert!(shows(&mut part, PICK), "{:?}", part.ui_texts());
    assert!(!shows(&mut part, IN_EXTRUDE));
    assert_eq!(ringed(&part), 0);
}

#[test]
fn a_sketch_of_one_line_needs_a_closed_shape_and_no_joined_ends() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES[..2]);
    part.msg("finish");

    part.msg("add:extrude");

    let line = "Sketch 1 has no closed shape to extrude. Draw a closed shape in it.";
    assert!(shows(&mut part, line), "{:?}", part.ui_texts());
    assert_eq!(ringed(&part), 0);
}

#[test]
fn a_sweep_leaves_its_open_path_alone() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES);
    part.msg("finish");

    part.msg("add:sweep");

    let line = "The profile needs a closed shape. Draw one in another sketch, or pick Round.";
    assert!(shows(&mut part, line), "{:?}", part.ui_texts());
    assert!(!shows(&mut part, "Edit Sketch 1"));
    assert_eq!(ringed(&part), 0);

    part.msg("sweepprofile:round");
    assert!(!shows(&mut part, line));
}

#[test]
fn a_path_a_step_follows_says_nothing_when_edited() {
    let mut part = sketching();
    chain(&mut part, &THREE_SIDES);
    part.msg("finish");
    part.msg("add:sweep");
    part.msg("sweepprofile:round");
    assert!(!shows(&mut part, IN_EXTRUDE), "a path is all it needs");
    part.click_world([40.0, 12.0, 0.0]);
    part.msg("accept");
    assert!(
        part.dump().iter().any(|line| line.contains("Sweep 1")),
        "the sweep was made"
    );

    part.msg("edit:0");

    assert!(!shows(&mut part, IN_SKETCH));
    assert_eq!(ringed(&part), 0);
}

#[test]
fn extrude_says_that_the_sketch_is_empty_and_opens_it() {
    const EMPTY: &str = "Sketch 1 is empty. Draw a closed shape in it.";
    for step in ["extrude", "revolve"] {
        let mut part = sketching();
        part.msg("finish");
        part.msg(&format!("add:{step}"));

        assert!(shows(&mut part, EMPTY), "{step}");
        assert!(!shows(&mut part, PICK), "there is nothing to pick");
        let edit = part.ui_text("Edit Sketch 1").expect("the button shows");
        part.ui_click(edit.center());

        assert!(!part.dump().iter().any(|line| line.contains(EMPTY)));
        chain(
            &mut part,
            &[(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 0.0)],
        );
        part.msg("finish");
        part.msg(&format!("add:{step}"));
        assert!(!shows(&mut part, EMPTY), "{step} has a shape to pick");
    }
}

/// The first step is Sketch 1, which is empty, the second Sketch 2, which a new step can't use.
#[test]
fn extrude_offers_no_sketch_it_cannot_build_on() {
    for (drawn, out) in [
        (false, "rollback:0"),
        (true, "rollback:0"),
        (false, "suppress:1"),
        (true, "suppress:1"),
    ] {
        let mut part = sketching();
        part.msg("finish");
        part.msg("add:sketch");
        part.msg("plane:xy");
        if drawn {
            part.msg("tool:rect");
            part.click_sketch(0.0, 0.0);
            part.click_sketch(40.0, 25.0);
        }
        part.msg("finish");
        part.msg(out);
        part.ui_key("Escape");
        part.msg("add:extrude");

        let case = format!("{out} with a shape {drawn}: {:?}", part.ui_texts());
        assert!(
            shows(&mut part, "Sketch 1 is empty. Draw a closed shape in it."),
            "{case}"
        );
        let edit = part.ui_text("Edit Sketch 1").expect("the button shows");
        part.ui_click(edit.center());
        let draft = part
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump draft:"))
            .expect("the draft is logged");
        assert!(draft.contains("Sketch 1"), "{case}: {draft}");
    }
}
