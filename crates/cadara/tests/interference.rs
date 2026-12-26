//! The Interference tool of a Part and an Assembly without a window
//! (`docs/specs/interference.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::workspaces::{ASSEMBLY, PART};

/// Adds a block from `from` to `to` on the XY plane, 10 mm high, as a part of its own.
fn block(part: &mut WorkspaceHarness, from: [f64; 2], to: [f64; 2]) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("snap:off");
    part.msg("tool:rect");
    part.click_sketch(from[0], from[1]);
    part.click_sketch(to[0], to[1]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("emode:newbody");
    part.msg("accept");
}

/// Three blocks in a row along X: the second starts 0.1 mm after the first, the third touches it.
fn three_blocks() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    block(&mut part, [0.0, 0.0], [20.0, 20.0]);
    block(&mut part, [20.1, 0.0], [25.0, 20.0]);
    block(&mut part, [25.0, 0.0], [45.0, 20.0]);
    part
}

/// The `dump` line of the open panel once no pair is compared any more.
fn checked(tab: &mut WorkspaceHarness) -> Option<String> {
    let start = std::time::Instant::now();
    loop {
        // Any message runs a frame, which takes over what the check found.
        tab.msg("fit");
        let line = tab
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump interference:"))?;
        if line.contains("running=false") {
            // The last pair may have landed after the frame, whose lists don't have it then.
            tab.msg("fit");
            let mut lines = tab.dump().into_iter();
            return lines.find(|line| line.starts_with("debug dump interference:"));
        }
        assert!(start.elapsed().as_secs() < 60, "{line}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn assert_shows(line: &str, shown: &[&str]) {
    for shown in shown {
        assert!(line.contains(shown), "no `{shown}` in {line}");
    }
}

#[test]
fn a_part_lists_its_gaps_and_the_parts_that_touch() {
    let mut part = three_blocks();
    part.msg("interference");

    let line = checked(&mut part).unwrap();
    assert_shows(
        &line,
        &[
            "parts=3",
            "overlaps=[]",
            "gaps=[Part 1+Part 2:0.100000]",
            "touching=[Part 2+Part 3]",
            "folded=false",
        ],
    );
}

#[test]
fn the_gap_size_decides_what_is_listed_and_a_wrong_one_changes_nothing() {
    let mut part = three_blocks();
    part.msg("interference");
    checked(&mut part);

    part.msg("interference:gap:0.05");
    assert_shows(&checked(&mut part).unwrap(), &["limit=0.05", "gaps=[]"]);
    for wrong in ["", "wide", "-1", "10.1", "2 cm"] {
        part.msg(&format!("interference:gap:{wrong}"));
        assert_shows(&checked(&mut part).unwrap(), &["limit=0.05"]);
    }
    part.msg("interference:gap:1 cm");
    let line = checked(&mut part).unwrap();
    assert_shows(
        &line,
        &["pairs=3/3", "compared=1", "Part 1+Part 3:5.000000"],
    );
}

#[test]
fn a_part_hidden_while_the_panel_is_open_leaves_the_check() {
    let mut part = three_blocks();
    part.msg("interference");
    checked(&mut part);

    part.msg("parthide:1");

    let line = checked(&mut part).unwrap();
    assert_shows(&line, &["parts=2", "gaps=[]", "touching=[]"]);
}

#[test]
fn a_selected_part_is_checked_against_the_others_only() {
    let mut part = three_blocks();
    part.msg("part:0");
    part.msg("interference");

    let line = checked(&mut part).unwrap();
    assert_shows(
        &line,
        &["pairs=1/1", "gaps=[Part 1+Part 2:0.100000]", "touching=[]"],
    );
}

#[test]
fn an_edited_step_hides_the_panel_which_checks_again_after() {
    let mut part = three_blocks();
    part.msg("interference");
    checked(&mut part);

    part.msg("edit:3");
    assert_shows(&checked(&mut part).unwrap(), &["held=true", "gaps=[]"]);
    part.msg("value:5");
    part.msg("accept");

    let line = checked(&mut part).unwrap();
    assert_shows(&line, &["held=false", "gaps=[Part 1+Part 2:0.100000]"]);
}

#[test]
fn esc_unselects_the_row_and_then_closes_the_panel() {
    let mut part = three_blocks();
    part.msg("interference");
    checked(&mut part);
    part.msg("interference:select:0");
    assert_shows(&checked(&mut part).unwrap(), &["selected=true"]);

    part.msg("escape");
    assert_shows(&checked(&mut part).unwrap(), &["selected=false"]);
    part.msg("escape");
    assert_eq!(checked(&mut part), None);
}

#[test]
fn opening_the_panel_and_typing_a_size_change_no_data() {
    let mut part = three_blocks();
    let entries = part.project().log_len();
    part.msg("interference");
    checked(&mut part);
    part.msg("interference:gap:1");
    checked(&mut part);
    part.msg("interference");

    assert_eq!(part.project().log_len(), entries);
}

#[test]
fn an_assembly_lists_the_gaps_between_its_instances() {
    let mut tab = WorkspaceHarness::assembly();
    tab.create_tab(PART, "/Block");
    block(&mut tab, [0.0, 0.0], [20.0, 20.0]);
    tab.create_tab(ASSEMBLY, "/Two blocks");
    for x in ["0", "20.15"] {
        // By name `Block` follows `Assembly`.
        tab.msg("insertsrc:1");
        tab.msg(&format!("value:x={x}"));
        tab.msg("accept");
    }
    tab.msg("interference");

    let line = checked(&mut tab).unwrap();
    assert_shows(&line, &["parts=2", "gaps=[Block+Block 2:0.150000]"]);
}

#[test]
fn an_assembly_folds_the_pairs_that_touch_until_a_press() {
    let mut tab = WorkspaceHarness::assembly();
    tab.create_tab(PART, "/Block");
    block(&mut tab, [0.0, 0.0], [20.0, 20.0]);
    tab.create_tab(ASSEMBLY, "/Two blocks");
    for x in ["0", "20"] {
        tab.msg("insertsrc:1");
        tab.msg(&format!("value:x={x}"));
        tab.msg("accept");
    }
    tab.msg("interference");
    let line = checked(&mut tab).unwrap();
    assert_shows(&line, &["touching=[Block+Block 2]", "folded=true"]);

    tab.msg("interference:touching");
    assert_shows(&checked(&mut tab).unwrap(), &["folded=false"]);
}
