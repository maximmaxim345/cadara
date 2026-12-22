//! Projecting model edges into a sketch.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::Point2D;

/// A 40 x 20 x 10 mm plate around the origin and a sketch on its top face holding what clicks of
/// Project at `projected` took, in Select.
fn plate(projected: &[(f64, f64)]) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-20.0, -10.0);
    part.click_sketch(20.0, 10.0);
    part.msg("tool:select");
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:depth=10");
    part.msg("accept");
    part.msg("view:top");
    part.wait(1000);
    part.click_world([3.0, 2.0, 10.0]);
    part.msg("add:sketch");
    part.wait(1000);
    part.frame_sketch(Point2D::new(0.0, 0.0), 8.0);
    part.msg("tool:project");
    for (x, y) in projected {
        part.wait(1000);
        part.click_sketch(*x, *y);
    }
    part.msg("tool:select");
    part.wait(1000);
    part
}

/// The undo steps of the open sketch.
fn undo_steps(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump draft:"))
        .expect("dump names the draft")
        .split(',')
        .nth(1)
        .expect("a sketch is open")
        .trim()
        .to_owned()
}

#[test]
fn projecting_an_edge_again_adds_nothing() {
    let once = plate(&[(3.0, 10.0), (3.0, 2.0)]);
    let again = plate(&[
        (3.0, 10.0),
        (3.0, 2.0),
        (3.0, 10.0),
        (20.0, 3.0),
        (3.0, 2.0),
    ]);
    assert_eq!(undo_steps(&once), "2");
    assert_eq!(undo_steps(&again), "2");
}
