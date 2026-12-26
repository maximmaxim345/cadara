//! What Extrude says when Add closes the hollow of a box, and the notice of a step accepted
//! although it doesn't work.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

const SEALS: &str = "This closes the hollow inside the part for good. For a lid that comes off, pick New body or use the Lid tool.";

/// A block of 80 by 50 by 30.
fn block() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(80.0, 50.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part
}

/// The block hollowed to walls of 5, with a rectangle from `from` to `to` drawn on its rim and
/// extruded by 2.
fn covered(from: (f64, f64), to: (f64, f64)) -> WorkspaceHarness {
    let mut part = block();
    part.click_world([40.0, 25.0, 30.0]);
    part.msg("add:shell");
    part.msg("value:5");
    part.msg("accept");
    part.msg("escape");
    part.click_world([40.0, 2.5, 30.0]);
    part.msg("add:sketch");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:2");
    part
}

fn says(part: &mut WorkspaceHarness, text: &str) -> bool {
    part.ui_text(text).is_some()
}

#[test]
fn a_cover_added_over_a_hollow_says_that_it_seals_it() {
    let mut part = covered((0.0, 0.0), (80.0, 50.0));
    assert!(says(&mut part, SEALS), "{:?}", part.ui_texts());

    part.msg("emode:newbody");
    assert!(!says(&mut part, SEALS), "a lid of its own");
}

#[test]
fn a_cover_that_leaves_an_opening_says_nothing() {
    let mut part = covered((0.0, 0.0), (40.0, 50.0));
    assert!(!says(&mut part, SEALS));
}

/// The block with a fillet of `radius` on a front corner, accepted.
fn rounded(radius: &str) -> WorkspaceHarness {
    let mut part = block();
    part.click_world([40.0, 0.0, 30.0]);
    part.msg("add:fillet");
    part.msg(&format!("value:{radius}"));
    part.msg("accept");
    part
}

#[test]
fn a_step_accepted_with_an_error_says_so() {
    let mut part = rounded("200");
    let notice = part.notice().expect("the notice shows");
    assert!(
        notice.starts_with("Fillet 1 doesn't work yet. "),
        "{notice}"
    );

    part.msg("edit:2");
    assert_eq!(part.notice(), None, "its dialog tells the error");
    part.msg("value:2");
    part.msg("accept");
    assert_eq!(part.notice(), None, "the step works");
}

#[test]
fn a_step_that_works_says_nothing() {
    assert_eq!(rounded("2").notice(), None);
}

#[test]
fn the_notice_offers_undo_only_for_the_accept() {
    for renames in [false, true] {
        let mut part = block();
        part.hold_builds();
        part.click_world([40.0, 0.0, 30.0]);
        part.msg("add:fillet");
        part.msg("value:200");
        part.msg("accept");
        if renames {
            // While the fillet still builds.
            part.msg("rename:0");
            part.msg("renametext:Outline");
            part.msg("renamecommit");
        }
        part.land_builds();

        assert!(part.notice().is_some());
        let buttons = part.notice_buttons();
        assert_eq!(buttons.contains(&"Undo"), !renames, "{buttons:?}");
        assert!(buttons.contains(&"Edit"), "{buttons:?}");
    }
}

#[test]
fn undo_takes_the_notice_back_with_the_step() {
    let mut part = rounded("200");
    assert!(part.notice().is_some());
    part.msg("undo");
    assert_eq!(part.notice(), None);
}
