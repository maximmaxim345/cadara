#![cfg(not(target_arch = "wasm32"))]

//! Measure between bodies the kernel takes seconds to compare.

use cadara_lib::harness::WorkspaceHarness;
use std::time::{Duration, Instant};
use workspace_kit::analysis::measure_computing;

/// Two plates 30 mm apart, each with `side` by `side` holes, with Measure open.
fn two_plates(side: u32) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(80.0, 80.0);
    part.msg("tool:circle");
    part.click_sketch(8.0, 8.0);
    part.click_sketch(10.5, 8.0);
    part.msg("tool:select");
    part.msg("spattern:linear");
    part.click_sketch(5.5, 8.0);
    part.msg("spfield:direction");
    part.click_sketch(40.0, 0.0);
    part.msg(&format!("value:count={side}"));
    part.msg("value:spacing=7");
    part.msg("spsecond");
    part.msg("spfield:direction2");
    part.click_sketch(80.0, 40.0);
    part.msg(&format!("value:count_2={side}"));
    part.msg("value:spacing_2=7");
    part.msg("accept");
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
    part.msg("add:extrude");
    part.msg("value:5");
    part.msg("accept");
    part.msg("add:pattern");
    part.msg("ptype:linear");
    part.msg("psource:bodies");
    part.click_world([2.0, 2.0, 5.0]);
    part.msg("axis:z");
    part.msg("value:count=2");
    part.msg("value:spacing=35");
    part.msg("pnewbody");
    part.msg("accept");
    let shown = part.view_state();
    let bodies = &shown.view.model.as_ref().expect("the part builds").0.bodies;
    let faces: Vec<usize> = bodies.iter().map(|b| b.shape.faces().count()).collect();
    let holes = usize::try_from(side * side).expect("a few holes");
    assert_eq!(faces, [6 + holes; 2], "two plates with every hole");
    part.msg("measure");
    part
}

fn measured(part: &WorkspaceHarness) -> String {
    let lines = part.dump();
    lines
        .iter()
        .find(|line| line.starts_with("debug dump measure:"))
        .unwrap_or_else(|| panic!("Measure is open: {lines:#?}"))
        .clone()
}

#[test]
fn a_distance_lands_after_the_pick() {
    let mut part = two_plates(4);
    part.msg("part:0");
    part.msg("part:1");
    let picked = Instant::now();
    while measured(&part).contains("computing=true") {
        assert!(picked.elapsed() < Duration::from_secs(60), "it never lands");
        std::thread::sleep(Duration::from_millis(5));
    }
    let measured = measured(&part);
    assert!(
        measured.contains("picks=2 quantities=[Distance(30.0"),
        "{measured}"
    );
}

#[test]
fn esc_stops_a_distance_that_takes_seconds() {
    let mut part = two_plates(10);
    part.msg("part:0");
    part.msg("part:1");
    let running = measured(&part);
    assert!(
        running.contains("picks=2 quantities=[] mass=None computing=true"),
        "the pick waited for the distance: {running}"
    );
    part.msg("escape");
    let stopped = Instant::now();
    let dropped = measured(&part);
    assert!(
        dropped.contains("picks=0 quantities=[] mass=None computing=false"),
        "{dropped}"
    );
    while measure_computing() {
        assert!(stopped.elapsed() < Duration::from_secs(2), "it still runs");
        std::thread::sleep(Duration::from_millis(5));
    }
}
