//! The sketch drag scenarios of `docs/specs/drag-constrain.md`, driven through the Part workspace
//! without a window: sketches drawn with the tools, points dragged with the Select tool like a hand
//! on a touchpad, on the harness clock, and the stored sketch read back.
//!
//! Square = (20,15)-(35,30), P1 bottom left, P2 top right, P3 bottom right, P4 top left, the left
//! edge is Line 4. The circle center P5 starts at (8,25), radius 3. Points and curves are counted
//! from 1 in the order the sketch stores them, as the debug driver's dump names them.
#![cfg(debug_driver)]

mod hand;
mod sketch;

use cadara_lib::harness::WorkspaceHarness;
use hand::{drag, Hand, PX_PER_MM};
use modeling_module::operation::sketch::{Point2D, SketchConstraint, ORIGIN};
use sketch::{
    arcs, circle, has, has_automatic, line, moved, naming, near, p, pid, sketch, stored,
    violations, Checks,
};

/// A Part with a sketch open on the XY plane, framed at the scale the scenarios were written at.
fn start() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(17.5, 15.0), PX_PER_MM);
    part
}

/// Clicks the sketch point `(x, y)` a moment after the last action, as a hand does.
fn click(part: &mut WorkspaceHarness, (x, y): (f64, f64)) {
    part.wait(600);
    part.click_sketch(x, y);
}

fn tool(part: &mut WorkspaceHarness, tool: &str, clicks: &[(f64, f64)]) {
    part.msg(&format!("tool:{tool}"));
    for at in clicks {
        click(part, *at);
    }
    part.msg("escape");
}

fn lines(part: &mut WorkspaceHarness, corners: &[(f64, f64)]) {
    tool(part, "line", corners);
}

fn circle_at(part: &mut WorkspaceHarness, (x, y): (f64, f64), radius: f64) {
    tool(part, "circle", &[(x, y), (x + radius, y)]);
}

/// Arms the Select tool and parks the pointer at the sketch point `park`, away from the geometry.
fn select(part: &mut WorkspaceHarness, park: (f64, f64)) {
    part.msg("tool:select");
    let at = part.sketch_on_screen(park.0, park.1);
    part.move_to(at);
}

/// The free square (20,15)-(35,30) and the circle of radius 3 around (8,25).
fn square_and_circle(part: &mut WorkspaceHarness) {
    tool(part, "rect", &[(20.0, 15.0), (35.0, 30.0)]);
    circle_at(part, (8.0, 25.0), 3.0);
    select(part, (46.0, 44.0));
}

fn on_left_edge(part: &WorkspaceHarness, point: usize) -> SketchConstraint {
    let sketch = sketch(part);
    SketchConstraint::PointOnEntity {
        point: pid(&sketch, point),
        entity: line(&sketch, 4),
    }
}

fn left_edge_midpoint(part: &WorkspaceHarness) -> SketchConstraint {
    let sketch = sketch(part);
    SketchConstraint::Midpoint {
        point: pid(&sketch, 5),
        line: line(&sketch, 4),
    }
}

fn is_midpoint(c: &SketchConstraint) -> bool {
    matches!(
        c,
        SketchConstraint::Midpoint { .. } | SketchConstraint::MidpointBetween { .. }
    )
}

fn is_perpendicular(c: &SketchConstraint) -> bool {
    matches!(c, SketchConstraint::Perpendicular { .. })
}

fn is_parallel(c: &SketchConstraint) -> bool {
    matches!(c, SketchConstraint::Parallel { .. })
}

fn is_tangent(c: &SketchConstraint) -> bool {
    matches!(c, SketchConstraint::Tangent { .. })
}

fn naming_origin(c: &SketchConstraint) -> bool {
    c.refs().contains(&ORIGIN)
}

#[test]
fn s01_far_end_slide() {
    let mut part = start();
    lines(
        &mut part,
        &[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 8.0),
            (8.0, 8.0),
            (8.0, 30.0),
            (0.0, 30.0),
            (0.0, 0.0),
        ],
    );
    select(&mut part, (60.0, 44.0));
    let base = sketch(&part);
    drag(&mut part, (40.0, 8.0), (42.0, 6.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(near(p(&sk, 3), (42.0, 6.0), 0.25), || {
        format!("dragged P3 at {:?}, not (42,6)", p(&sk, 3))
    });
    let mv = moved(&sk, &base, &[1, 2, 4, 5, 6], 0.1);
    c.check(mv.is_empty(), || {
        format!("points {mv:?} moved without being dragged")
    });
    c.check(violations(&sk).is_empty(), || {
        format!("stored constraints violated {:?}", violations(&sk))
    });
    c.done();
}

#[test]
fn s02_owner_midpoint_attach() {
    let mut part = start();
    square_and_circle(&mut part);
    let base = sketch(&part);
    let first = drag(&mut part, (8.0, 25.0), (20.0, 22.5)).first_held_px(is_midpoint);
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(has_automatic(&sk, &left_edge_midpoint(&part)), || {
        format!("no automatic Midpoint stored, got {:?}", sk.constraints)
    });
    c.check(first.is_some_and(|px| (8.0..=12.0).contains(&px)), || {
        format!("Midpoint first held at {first:?} px, the zone is 10 px")
    });
    c.check(near(p(&sk, 5), (20.0, 22.5), 0.25), || {
        format!("center at {:?}", p(&sk, 5))
    });
    c.check(moved(&sk, &base, &[1, 2, 3, 4], 0.1).is_empty(), || {
        "square moved".into()
    });
    c.done();
}

#[test]
fn s03_owner_poc_attach() {
    let mut part = start();
    square_and_circle(&mut part);
    let base = sketch(&part);
    drag(&mut part, (8.0, 25.0), (20.0, 19.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(has_automatic(&sk, &on_left_edge(&part, 5)), || {
        format!("no automatic Point on curve, got {:?}", sk.constraints)
    });
    c.check(stored(&sk, false, is_midpoint).is_empty(), || {
        "a Midpoint was stored away from the midpoint".into()
    });
    c.check(near(p(&sk, 5), (20.0, 19.0), 0.25), || {
        format!("center at {:?}", p(&sk, 5))
    });
    c.check(moved(&sk, &base, &[1, 2, 3, 4], 0.1).is_empty(), || {
        "square moved".into()
    });
    c.done();
}

/// [`square_and_circle`] with the center dragged onto the left edge at `at`, and whether `attached` was stored.
fn attached_at(
    at: (f64, f64),
    attached: fn(&WorkspaceHarness) -> SketchConstraint,
) -> (WorkspaceHarness, bool) {
    let mut part = start();
    square_and_circle(&mut part);
    drag(&mut part, (8.0, 25.0), at);
    let stored = has(&sketch(&part), &attached(&part));
    (part, stored)
}

fn center_on_edge(part: &WorkspaceHarness) -> SketchConstraint {
    on_left_edge(part, 5)
}

/// Pulls the attached center from `from` to `to` and checks the square stays and the attachment goes.
fn pull_center_away(
    from: (f64, f64),
    to: (f64, f64),
    attached: fn(&WorkspaceHarness) -> SketchConstraint,
) {
    let (mut part, ok0) = attached_at(from, attached);
    let base = sketch(&part);
    drag(&mut part, from, to);
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || "setup: the first drag stored no attachment".into());
    c.check(near(p(&sk, 5), to, 0.3), || {
        format!(
            "center at {:?}, not following the cursor to {to:?}",
            p(&sk, 5)
        )
    });
    let mv = moved(&sk, &base, &[1, 2, 3, 4], 0.1);
    c.check(mv.is_empty(), || {
        format!("square points {mv:?} moved with the circle")
    });
    let left = naming(&sk, pid(&sk, 5));
    c.check(left.is_empty(), || {
        format!("attachment still stored {left:?}")
    });
    c.done();
}

#[test]
fn s04_owner_midpoint_drag_away() {
    pull_center_away((20.0, 22.5), (4.0, 22.5), left_edge_midpoint);
}

#[test]
fn s05_owner_poc_drag_away() {
    pull_center_away((20.0, 19.0), (4.0, 19.0), center_on_edge);
}

#[test]
fn s06_owner_poc_square_carries() {
    let (mut part, ok0) = attached_at((20.0, 19.0), center_on_edge);
    let base = sketch(&part);
    drag(&mut part, (20.0, 30.0), (24.0, 33.0));
    let sk = sketch(&part);
    let edge_x = f64::midpoint(p(&sk, 1).0, p(&sk, 4).0);
    let center = p(&sk, 5);
    let mut c = Checks::default();
    c.check(ok0, || "setup: Point on curve was not stored".into());
    c.check(near(p(&sk, 4), (24.0, 33.0), 0.3), || {
        format!("dragged corner at {:?}", p(&sk, 4))
    });
    c.check(
        (center.0 - edge_x).abs() < 0.1 && (edge_x - 24.0).abs() < 0.3,
        || {
            format!(
                "center x {:.2}, edge x {edge_x:.2}, the circle was left behind",
                center.0
            )
        },
    );
    c.check(
        p(&sk, 1).1 - 0.1 <= center.1 && center.1 <= p(&sk, 4).1 + 0.1,
        || format!("center y {:.2} left the edge", center.1),
    );
    let (radius, was) = (circle(&sk, 1).2, circle(&base, 1).2);
    c.check((radius - was).abs() < 0.01, || {
        format!("radius {radius:.3} was {was:.3}")
    });
    c.check(has(&sk, &on_left_edge(&part, 5)), || {
        "attachment dropped".into()
    });
    c.done();
}

#[test]
fn s07_owner_midpoint_square_carries() {
    let (mut part, ok0) = attached_at((20.0, 22.5), left_edge_midpoint);
    drag(&mut part, (20.0, 30.0), (24.0, 34.0));
    let sk = sketch(&part);
    let middle = (
        f64::midpoint(p(&sk, 1).0, p(&sk, 4).0),
        f64::midpoint(p(&sk, 1).1, p(&sk, 4).1),
    );
    let mut c = Checks::default();
    c.check(ok0, || "setup: Midpoint was not stored".into());
    c.check(near(p(&sk, 4), (24.0, 34.0), 0.3), || {
        format!("dragged corner at {:?}", p(&sk, 4))
    });
    c.check(near(p(&sk, 5), middle, 0.1), || {
        format!("center {:?} is not the midpoint {middle:?}", p(&sk, 5))
    });
    c.check(has(&sk, &left_edge_midpoint(&part)), || {
        "Midpoint dropped".into()
    });
    c.done();
}

/// The center on the left edge at (20,19) and a line from (8,12) to the circle's rim at (17,19), its end P7.
fn chain() -> WorkspaceHarness {
    let (mut part, _) = attached_at((20.0, 19.0), center_on_edge);
    lines(&mut part, &[(8.0, 12.0), (17.0, 19.0)]);
    select(&mut part, (46.0, 44.0));
    part
}

#[test]
fn s08_chain_square_carries() {
    let mut part = chain();
    let base = sketch(&part);
    let (rim, end_line) = (circle(&base, 1).0, line(&base, 5));
    let on_rim = stored(&base, true, |c| {
        let refs = c.refs();
        refs.contains(&rim) && (refs.contains(&end_line) || refs.contains(&pid(&base, 7)))
    });
    drag(&mut part, (20.0, 30.0), (24.0, 33.0));
    let sk = sketch(&part);
    let (_, center, radius) = circle(&sk, 1);
    let (end, middle) = (p(&sk, 7), p(&sk, center));
    let distance = (end.0 - middle.0).hypot(end.1 - middle.1);
    let mut c = Checks::default();
    c.check(!on_rim.is_empty(), || {
        format!(
            "setup: the line end has no automatic constraint with the circle, got {:?}",
            base.constraints
        )
    });
    c.check(near(p(&sk, 4), (24.0, 33.0), 0.3), || {
        format!("dragged corner at {:?}", p(&sk, 4))
    });
    c.check((middle.0 - 24.0).abs() < 0.3, || {
        format!("circle center x {:.2}, left behind", middle.0)
    });
    c.check((distance - radius).abs() < 0.05, || {
        format!("line end is {distance:.2} from the center, radius {radius:.2}")
    });
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

#[test]
fn s09_chain_leaf_drag_away() {
    let mut part = chain();
    let base = sketch(&part);
    drag(&mut part, (17.0, 19.0), (12.0, 16.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(near(p(&sk, 7), (12.0, 16.0), 0.3), || {
        format!("line end at {:?}", p(&sk, 7))
    });
    let mv = moved(&sk, &base, &[1, 2, 3, 4, 5, 6], 0.1);
    c.check(mv.is_empty(), || {
        format!("points {mv:?} moved by the leaf drag")
    });
    let left = naming(&sk, pid(&sk, 7));
    c.check(left.is_empty(), || {
        format!("attachment of the dragged end still stored {left:?}")
    });
    c.done();
}

/// Lines A (5,8)-(25,14) and B (10,25)-(14,32).
fn two_lines() -> WorkspaceHarness {
    let mut part = start();
    lines(&mut part, &[(5.0, 8.0), (25.0, 14.0)]);
    lines(&mut part, &[(10.0, 25.0), (14.0, 32.0)]);
    select(&mut part, (46.0, 44.0));
    part
}

fn end_on_a(part: &WorkspaceHarness) -> SketchConstraint {
    let sketch = sketch(part);
    SketchConstraint::PointOnEntity {
        point: pid(&sketch, 4),
        entity: line(&sketch, 1),
    }
}

#[test]
fn s10_line_end_on_line_target_carries() {
    let mut part = two_lines();
    let base0 = sketch(&part);
    drag(&mut part, (14.0, 32.0), (13.0, 10.4));
    let base = sketch(&part);
    let ok0 = has(&base, &end_on_a(&part));
    drag(&mut part, (25.0, 14.0), (25.0, 20.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || "setup: Point on curve not stored".into());
    c.check(moved(&base, &base0, &[1, 2, 3], 0.1).is_empty(), || {
        "setup: the attach drag moved line A or B's start".into()
    });
    c.check(near(p(&base, 4), (13.0, 10.4), 0.25), || {
        format!("setup: P4 attached at {:?}", p(&base, 4))
    });
    c.check(near(p(&sk, 2), (25.0, 20.0), 0.3), || {
        format!("dragged end at {:?}", p(&sk, 2))
    });
    c.check(has(&sk, &end_on_a(&part)), || {
        "attachment dropped when its target moved".into()
    });
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.check(!moved(&sk, &base, &[4], 0.1).is_empty(), || {
        "P4 stayed in place instead of being carried with line A".into()
    });
    let mv = moved(&sk, &base, &[1, 3], 0.1);
    c.check(mv.is_empty(), || format!("points {mv:?} moved"));
    c.done();
}

#[test]
fn s11_line_end_on_line_pull_away() {
    let mut part = two_lines();
    drag(&mut part, (14.0, 32.0), (13.0, 10.4));
    let base = sketch(&part);
    let ok0 = has(&base, &end_on_a(&part));
    drag(&mut part, (13.0, 10.4), (4.0, 22.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || "setup: Point on curve not stored".into());
    c.check(near(p(&sk, 4), (4.0, 22.0), 0.3), || {
        format!("P4 at {:?}", p(&sk, 4))
    });
    let mv = moved(&sk, &base, &[1, 2, 3], 0.1);
    c.check(mv.is_empty(), || format!("points {mv:?} moved"));
    let left = naming(&sk, pid(&sk, 4));
    c.check(left.is_empty(), || {
        format!("attachment still stored {left:?}")
    });
    c.done();
}

#[test]
fn s12_point_on_free_circle() {
    let mut part = start();
    circle_at(&mut part, (30.0, 12.0), 4.0);
    lines(&mut part, &[(42.0, 28.0), (45.0, 22.0)]);
    select(&mut part, (-10.0, 40.0));
    let base = sketch(&part);
    drag(&mut part, (45.0, 22.0), (33.46, 14.0));
    let sk = sketch(&part);
    let on_rim = SketchConstraint::PointOnEntity {
        point: pid(&sk, 3),
        entity: circle(&sk, 1).0,
    };
    let (end, center) = (p(&sk, 3), p(&sk, 1));
    let distance = (end.0 - center.0).hypot(end.1 - center.1);
    let mut c = Checks::default();
    c.check(has_automatic(&sk, &on_rim), || {
        format!("no automatic Point on curve, got {:?}", sk.constraints)
    });
    c.check((distance - 4.0).abs() < 0.05, || {
        format!("P3 is {distance:.2} from the center, radius 4")
    });
    let mv = moved(&sk, &base, &[1, 2], 0.1);
    c.check(mv.is_empty(), || format!("points {mv:?} moved"));
    let (radius, was) = (circle(&sk, 1).2, circle(&base, 1).2);
    c.check((radius - was).abs() < 0.01, || {
        format!("radius {radius:.3} was {was:.3}")
    });
    c.done();
}

#[test]
fn s13_pass_through_stores_nothing() {
    let mut part = start();
    square_and_circle(&mut part);
    let base = sketch(&part);
    drag(&mut part, (8.0, 25.0), (28.0, 22.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(near(p(&sk, 5), (28.0, 22.0), 0.3), || {
        format!("center at {:?}", p(&sk, 5))
    });
    let left = naming(&sk, pid(&sk, 5));
    c.check(left.is_empty(), || {
        format!("stored {left:?} for a pass through")
    });
    c.check(moved(&sk, &base, &[1, 2, 3, 4], 0.1).is_empty(), || {
        "square moved".into()
    });
    c.done();
}

#[test]
fn s14_slot_plate_circle_drag() {
    let mut part = start();
    circle_at(&mut part, (10.0, 10.0), 4.0);
    circle_at(&mut part, (30.0, 10.0), 4.0);
    lines(&mut part, &[(10.0, 14.0), (30.0, 14.0)]);
    select(&mut part, (46.0, 44.0));
    let base = sketch(&part);
    drag(&mut part, (30.0, 10.0), (32.0, 4.0));
    let sk = sketch(&part);
    let off_rim = |end: usize, n: usize| {
        let (_, center, radius) = circle(&sk, n);
        let (e, m) = (p(&sk, end), p(&sk, center));
        ((e.0 - m.0).hypot(e.1 - m.1) - radius).abs()
    };
    let mut c = Checks::default();
    c.check(near(p(&sk, 2), (32.0, 4.0), 0.3), || {
        format!("dragged center at {:?}", p(&sk, 2))
    });
    c.check(moved(&sk, &base, &[1], 0.1).is_empty(), || {
        format!("circle A center moved to {:?}", p(&sk, 1))
    });
    c.check(off_rim(3, 1) < 0.05 && off_rim(4, 2) < 0.05, || {
        format!("line ends off the rims: {:?} {:?}", p(&sk, 3), p(&sk, 4))
    });
    let radii = [circle(&sk, 1).2, circle(&sk, 2).2];
    let were = [circle(&base, 1).2, circle(&base, 2).2];
    c.check(
        (radii[0] - were[0]).abs() < 0.01 && (radii[1] - were[1]).abs() < 0.01,
        || format!("radii {radii:?} were {were:?}"),
    );
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

/// Line A (5,10)-(25,14) and line B from A's end to `end`.
fn corner_to(end: (f64, f64)) -> WorkspaceHarness {
    let mut part = start();
    lines(&mut part, &[(5.0, 10.0), (25.0, 14.0)]);
    lines(&mut part, &[(25.0, 14.0), end]);
    select(&mut part, (46.0, 44.0));
    part
}

/// Drags B's end from `from` to `to` and checks an automatic direction `is` accepts is stored and A stays.
fn direction_catch(from: (f64, f64), to: (f64, f64), is: fn(&SketchConstraint) -> bool) {
    let mut part = corner_to(from);
    let base = sketch(&part);
    drag(&mut part, from, to);
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(!stored(&sk, true, is).is_empty(), || {
        format!("no automatic direction stored, got {:?}", sk.constraints)
    });
    c.check(near(p(&sk, 3), to, 0.5), || {
        format!("P3 at {:?}", p(&sk, 3))
    });
    let mv = moved(&sk, &base, &[1, 2], 0.1);
    c.check(mv.is_empty(), || format!("line A moved: {mv:?}"));
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

/// Draws B so it stores an automatic direction `is` accepts, then pulls its end sideways to `to`.
fn direction_break(from: (f64, f64), to: (f64, f64), is: fn(&SketchConstraint) -> bool) {
    let mut part = corner_to(from);
    let base = sketch(&part);
    let ok0 = !stored(&base, true, is).is_empty();
    drag(&mut part, from, to);
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || {
        format!(
            "setup: drawing the second line stored no automatic direction, got {:?}",
            base.constraints
        )
    });
    c.check(near(p(&sk, 3), to, 0.3), || {
        format!("P3 at {:?}", p(&sk, 3))
    });
    let mv = moved(&sk, &base, &[1, 2], 0.1);
    c.check(mv.is_empty(), || {
        format!("line A moved: {mv:?}, now {:?} {:?}", p(&sk, 1), p(&sk, 2))
    });
    c.check(stored(&sk, false, is).is_empty(), || {
        "the direction is still stored after a sideways pull".into()
    });
    c.done();
}

#[test]
fn s15_perpendicular_catch() {
    direction_catch((30.0, 30.0), (22.06, 28.71), is_perpendicular);
}

#[test]
fn s16_perpendicular_break() {
    direction_break((22.06, 28.71), (18.0, 26.0), is_perpendicular);
}

#[test]
fn s17_parallel_catch() {
    direction_catch((35.0, 24.0), (40.0, 17.0), is_parallel);
}

#[test]
fn s18_parallel_break() {
    direction_break((40.0, 17.0), (40.0, 26.0), is_parallel);
}

/// The polyline (5,5) (20,5) (20,15) (30,15) and an arc from its end to (38,25) through (36.37,18.04),
/// tangent to the last line.
fn polyline_and_arc() -> WorkspaceHarness {
    let mut part = start();
    lines(
        &mut part,
        &[(5.0, 5.0), (20.0, 5.0), (20.0, 15.0), (30.0, 15.0)],
    );
    tool(
        &mut part,
        "arc",
        &[(30.0, 15.0), (38.0, 25.0), (36.37, 18.04)],
    );
    select(&mut part, (46.0, 44.0));
    part
}

#[test]
fn s19_arc_end_drag() {
    let mut part = polyline_and_arc();
    let base = sketch(&part);
    drag(&mut part, (38.0, 25.0), (41.0, 22.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(arcs(&base) == 1, || {
        format!("setup: {} arcs drawn", arcs(&base))
    });
    c.check(near(p(&sk, 6), (41.0, 22.0), 0.3), || {
        format!("arc end at {:?}", p(&sk, 6))
    });
    let mv = moved(&sk, &base, &[1, 2, 3, 4], 0.1);
    c.check(mv.is_empty(), || {
        format!("points {mv:?} moved by an arc end drag")
    });
    c.check(!stored(&sk, true, is_tangent).is_empty(), || {
        "the automatic Tangent broke on an arc end drag".into()
    });
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

#[test]
fn s20_arc_joint_drag() {
    let mut part = polyline_and_arc();
    let base = sketch(&part);
    drag(&mut part, (30.0, 15.0), (33.0, 19.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(near(p(&sk, 4), (33.0, 19.0), 0.3), || {
        format!("joint at {:?}", p(&sk, 4))
    });
    let mv = moved(&sk, &base, &[1, 2, 3, 6], 0.05);
    c.check(mv.is_empty(), || format!("points {mv:?} moved"));
    c.check(stored(&sk, false, is_tangent).is_empty(), || {
        "the automatic Tangent survived a joint pulled 17 degrees off the line".into()
    });
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

#[test]
fn s21_flick_stores_nothing() {
    let mut part = start();
    square_and_circle(&mut part);
    let base = sketch(&part);
    let mut hand = Hand::new(&mut part, (8.0, 25.0), (20.0, 19.0));
    hand.press();
    hand.walk(hand.from, hand.before_end(40.0), 0.0);
    for back in [5.0, 1.0] {
        let at = hand.before_end(back);
        hand.step(at, 30);
    }
    hand.flick_release(30);
    let sk = sketch(&part);
    let mut c = Checks::default();
    let left = naming(&sk, pid(&sk, 5));
    c.check(left.is_empty(), || format!("a flick stored {left:?}"));
    c.check(moved(&sk, &base, &[1, 2, 3, 4], 0.1).is_empty(), || {
        "square moved".into()
    });
    c.done();
}

#[test]
fn s22_rest_stores() {
    let mut part = start();
    square_and_circle(&mut part);
    let mut hand = Hand::new(&mut part, (8.0, 25.0), (20.0, 19.0));
    hand.press();
    hand.walk(hand.from, hand.to, 0.0);
    hand.dwell(3);
    hand.release();
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(has_automatic(&sk, &on_left_edge(&part, 5)), || {
        format!(
            "nothing stored after resting on the edge, got {:?}",
            sk.constraints
        )
    });
    c.check(near(p(&sk, 5), (20.0, 19.0), 0.25), || {
        format!("center at {:?}", p(&sk, 5))
    });
    // 230 ms in the zone stores, which with s21's 60 ms brackets the settle time.
    let mut quick = start();
    square_and_circle(&mut quick);
    let mut hand = Hand::new(&mut quick, (8.0, 25.0), (20.0, 19.0));
    hand.press();
    hand.walk(hand.from, hand.before_end(40.0), 0.0);
    let at = hand.before_end(5.0);
    hand.step(at, 30);
    let at = hand.before_end(1.0);
    hand.step(at, 200);
    hand.flick_release(30);
    let sk = sketch(&quick);
    c.check(has_automatic(&sk, &on_left_edge(&quick, 5)), || {
        format!(
            "nothing stored after 230 ms on the edge, got {:?}",
            sk.constraints
        )
    });
    c.done();
}

#[test]
fn s23_reentry_after_pull_past() {
    let mut part = start();
    square_and_circle(&mut part);
    let mut hand = Hand::new(&mut part, (8.0, 25.0), (20.0, 19.0));
    hand.press();
    hand.walk(hand.from, hand.to, 0.0);
    hand.walk(hand.to, hand.before_end(-14.0), 0.0);
    let outside = hand.dwell(2);
    hand.step(hand.to, 410);
    hand.dwell(3);
    hand.release();
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(outside.is_empty(), || {
        format!("setup: still snapped 14 px past the edge {outside:?}")
    });
    c.check(has_automatic(&sk, &on_left_edge(&part, 5)), || {
        format!(
            "no catch after a jump back and a 0.6 s rest, got {:?}",
            sk.constraints
        )
    });
    c.check(near(p(&sk, 5), (20.0, 19.0), 0.25), || {
        format!("center at {:?}", p(&sk, 5))
    });
    c.done();
}

#[test]
fn s24_slide_along_attachment() {
    let (mut part, ok0) = attached_at((20.0, 19.0), center_on_edge);
    let base = sketch(&part);
    drag(&mut part, (20.0, 19.0), (20.0, 26.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || "setup: Point on curve was not stored".into());
    c.check(near(p(&sk, 5), (20.0, 26.0), 0.3), || {
        format!("center at {:?}, not (20,26)", p(&sk, 5))
    });
    c.check(has(&sk, &on_left_edge(&part, 5)), || {
        format!(
            "attachment dropped by a slide along it, got {:?}",
            naming(&sk, pid(&sk, 5))
        )
    });
    c.check(moved(&sk, &base, &[1, 2, 3, 4], 0.1).is_empty(), || {
        "square moved".into()
    });
    c.done();
}

#[test]
fn s25_rect_origin_corner_pull() {
    let mut part = start();
    tool(&mut part, "rect", &[(0.0, 0.0), (30.0, 20.0)]);
    select(&mut part, (46.0, 44.0));
    let base = sketch(&part);
    let ok0 = !stored(&base, true, naming_origin).is_empty();
    drag(&mut part, (0.0, 0.0), (-5.0, -4.0));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || {
        format!(
            "setup: no automatic constraint with the origin, got {:?}",
            base.constraints
        )
    });
    c.check(near(p(&sk, 1), (-5.0, -4.0), 0.3), || {
        format!("P1 at {:?}", p(&sk, 1))
    });
    c.check(moved(&sk, &base, &[2], 0.1).is_empty(), || {
        "opposite corner moved".into()
    });
    let left = stored(&sk, false, naming_origin);
    c.check(left.is_empty(), || {
        format!("origin constraint still stored {left:?}")
    });
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

#[test]
fn x01_undo_one_step() {
    let mut part = start();
    square_and_circle(&mut part);
    let base = sketch(&part);
    drag(&mut part, (8.0, 25.0), (20.0, 19.0));
    let ok0 = !naming(&sketch(&part), pid(&base, 5)).is_empty();
    part.wait(600);
    part.msg("undo");
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(ok0, || "setup: no constraint stored by the drag".into());
    c.check(near(p(&sk, 5), p(&base, 5), 0.1), || {
        format!(
            "after one undo P5 is at {:?}, was {:?}",
            p(&sk, 5),
            p(&base, 5)
        )
    });
    let left = naming(&sk, pid(&sk, 5));
    c.check(left.is_empty(), || {
        format!("after one undo the constraint stays {left:?}")
    });
    c.done();
}

#[test]
fn x02_escape_cancels_drag() {
    let mut part = start();
    square_and_circle(&mut part);
    let base = sketch(&part);
    let mut hand = Hand::new(&mut part, (8.0, 25.0), (20.0, 19.0));
    hand.press();
    hand.walk(hand.from, hand.to, 0.0);
    let held = hand.dwell(3);
    hand.part().ui_key("Escape");
    hand.part().wait(400);
    hand.release();
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(!held.is_empty(), || {
        "setup: no snap was held before Esc".into()
    });
    c.check(near(p(&sk, 5), p(&base, 5), 0.1), || {
        format!("P5 is at {:?} after Esc", p(&sk, 5))
    });
    let left = naming(&sk, pid(&sk, 5));
    c.check(left.is_empty(), || format!("stored {left:?} despite Esc"));
    c.done();
}

#[test]
fn x03_line_end_on_line_attach() {
    let mut part = two_lines();
    let base = sketch(&part);
    drag(&mut part, (14.0, 32.0), (13.0, 10.4));
    let sk = sketch(&part);
    let mut c = Checks::default();
    c.check(has_automatic(&sk, &end_on_a(&part)), || {
        format!("no automatic Point on curve, got {:?}", sk.constraints)
    });
    c.check(near(p(&sk, 4), (13.0, 10.4), 0.25), || {
        format!("P4 at {:?}", p(&sk, 4))
    });
    let mv = moved(&sk, &base, &[1, 2, 3], 0.1);
    c.check(mv.is_empty(), || format!("points {mv:?} moved"));
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}

#[test]
fn x04_spline_point_carries_its_arm() {
    let mut part = start();
    tool(
        &mut part,
        "spline",
        &[(2.0, 5.0), (12.0, 18.0), (26.0, 7.0), (38.0, 22.0)],
    );
    part.msg("escape");
    select(&mut part, (60.0, 44.0));
    click(&mut part, (26.0, 7.0));
    let base = sketch(&part);
    let spline = base.entities[0].0;
    let (ahead, _) = base
        .arm_ends(spline, 2)
        .expect("every point of a spline has an arm");
    let pulled = (ahead.x + 1.5, ahead.y - 2.0);
    drag(&mut part, (ahead.x, ahead.y), pulled);
    let armed = sketch(&part);
    let mut c = Checks::default();
    c.check(armed.points.len() == 5, || {
        format!("{} points instead of 4 and an arm", armed.points.len())
    });
    c.check(near(p(&armed, 5), pulled, 0.25), || {
        format!("the arm ends at {:?}, not {pulled:?}", p(&armed, 5))
    });
    let mv = moved(&armed, &base, &[1, 2, 3, 4], 1e-6);
    c.check(mv.is_empty(), || format!("the arm moved points {mv:?}"));

    let reach = (p(&armed, 5).0 - 26.0, p(&armed, 5).1 - 7.0);
    drag(&mut part, (26.0, 7.0), (30.0, 3.0));
    let sk = sketch(&part);
    c.check(near(p(&sk, 3), (30.0, 3.0), 0.25), || {
        format!("dragged P3 at {:?}, not (30,3)", p(&sk, 3))
    });
    let carried = (p(&sk, 5).0 - p(&sk, 3).0, p(&sk, 5).1 - p(&sk, 3).1);
    c.check(near(carried, reach, 1e-6), || {
        format!("the arm changed from {reach:?} to {carried:?}")
    });
    let mv = moved(&sk, &armed, &[1, 2, 4], 1e-6);
    c.check(mv.is_empty(), || format!("points {mv:?} moved"));
    c.check(violations(&sk).is_empty(), || {
        format!("violations {:?}", violations(&sk))
    });
    c.done();
}
