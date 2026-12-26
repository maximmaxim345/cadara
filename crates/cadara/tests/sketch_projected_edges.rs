//! Projecting model edges into a sketch and picking them into the Offset and pattern dialogs.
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

/// A point on the plate's top face away from its edges.
const FACE: &[(f64, f64)] = &[(3.0, 2.0)];

/// The `debug dump patterns:` line, its quotes unescaped.
fn patterns(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump patterns:"))
        .expect("dump lists the patterns")
        .replace("\\\"", "\"")
}

/// Every step line of the dump that is no info.
fn step_lines(part: &WorkspaceHarness) -> Vec<String> {
    part.dump()
        .into_iter()
        .filter(|l| l.starts_with("debug dump step:") && !l.contains(" info: "))
        .collect()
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

#[test]
fn a_click_on_a_projected_edge_or_inside_its_outline_offsets_the_outline() {
    for at in [(3.0, 10.0), (3.0, 2.0)] {
        let mut part = plate(FACE);
        part.msg("spattern:offset");
        part.click_sketch(at.0, at.1);
        let dump = patterns(&part);
        assert!(
            dump.contains("Offset 1 sources=4 copies=4 ") && dump.contains("blocker=None"),
            "{at:?}: {dump}"
        );
        assert_eq!(part.notice(), None, "{at:?}");
        part.wait(1000);
        part.click_sketch(at.0, at.1);
        assert!(patterns(&part).contains("sources=0 "), "{at:?}");
    }
}

#[test]
fn projected_edges_go_into_the_curves_of_every_pattern() {
    for kind in ["mirror", "linear", "circular"] {
        let mut part = plate(FACE);
        part.click_sketch(3.0, 10.0);
        part.msg(&format!("spattern:{kind}"));
        let selected = patterns(&part);
        assert!(selected.contains(" sources=1 "), "{kind}: {selected}");
        part.msg("spfield:curves");
        part.wait(1000);
        part.click_sketch(20.0, 3.0);
        let clicked = patterns(&part);
        assert!(clicked.contains(" sources=2 "), "{kind}: {clicked}");
        part.msg("cancel");
        part.msg(&format!("spattern:{kind}"));
        part.wait(1000);
        part.click_sketch(3.0, 2.0);
        let region = patterns(&part);
        assert!(region.contains(" sources=4 "), "{kind}: {region}");
        assert_eq!(part.notice(), None, "{kind}");
    }
}

#[test]
fn a_chain_runs_through_projected_and_drawn_curves() {
    let mut part = plate(&[(-3.0, 10.0), (-20.0, 3.0), (-3.0, -10.0)]);
    part.msg("tool:line");
    part.click_sketch(20.0, 10.0);
    part.click_sketch(20.0, -10.0);
    part.msg("escape");
    part.msg("tool:select");
    part.msg("spattern:offset");
    for x in [20.0, -20.0] {
        part.wait(1000);
        part.click_sketch(x, 3.0);
        let dump = patterns(&part);
        let sources = if x > 0.0 { "sources=4 " } else { "sources=0 " };
        assert!(dump.contains(sources), "{x}: {dump}");
    }
}

/// Draws a box around the whole plate.
fn box_all(part: &mut WorkspaceHarness) {
    let from = part.sketch_on_screen(-25.0, -13.0);
    let to = part.sketch_on_screen(25.0, 13.0);
    part.msg("boxselect");
    part.move_to(from);
    part.press();
    for step in 1..=6u8 {
        part.wait(30);
        part.move_to(from + (to - from) * (f32::from(step) / 6.0));
    }
    part.wait(30);
    part.release();
}

#[test]
fn a_box_in_the_offset_dialog_takes_the_outline_without_what_branches_or_doubles_it() {
    let mut part = plate(FACE);
    for (from, to) in [((-20.0, 10.0), (20.0, 10.0)), ((20.0, 10.0), (24.0, 12.0))] {
        part.msg("tool:line");
        part.click_sketch(from.0, from.1);
        part.wait(1000);
        part.click_sketch(to.0, to.1);
        part.msg("escape");
        part.msg("tool:select");
        part.wait(1000);
    }
    part.msg("spattern:offset");
    box_all(&mut part);
    let dump = patterns(&part);
    assert!(
        dump.contains(" sources=4 copies=4 ") && dump.contains("Line 5"),
        "{dump}"
    );
    box_all(&mut part);
    assert_eq!(patterns(&part), dump, "a second box adds nothing");
}

#[test]
fn a_line_drawn_over_a_projected_edge_stands_for_it() {
    let mut part = plate(FACE);
    part.msg("tool:line");
    part.click_sketch(-20.0, 10.0);
    part.click_sketch(20.0, 10.0);
    part.msg("escape");
    part.msg("tool:select");
    for at in [(3.0, 10.0), (3.0, 2.0)] {
        part.msg("spattern:offset");
        part.wait(1000);
        part.click_sketch(at.0, at.1);
        let dump = patterns(&part);
        assert!(
            dump.contains(" sources=4 ") && dump.contains("Line 5") && !dump.contains("blocker=S"),
            "{at:?}: {dump}"
        );
        part.msg("cancel");
    }
    box_all(&mut part);
    part.msg("spattern:linear");
    let dump = patterns(&part);
    assert!(
        dump.contains(" sources=4 ") && dump.contains("Line 5"),
        "{dump}"
    );
}

#[test]
fn a_ring_around_a_projected_face_extrudes_and_follows_the_step_below() {
    for distance in [2.0, -2.0] {
        let mut part = plate(FACE);
        part.msg("spattern:offset");
        part.click_sketch(3.0, 10.0);
        part.msg(&format!("value:distance={distance}"));
        part.msg("accept");
        part.msg("finish");
        part.msg("add:extrude");
        part.click_region(
            [20.0 + distance / 2.0, 0.0, 10.0],
            Point2D::new(20.0 + distance / 2.0, 0.0),
        );
        part.msg("value:depth=5");
        part.msg("accept");
        assert_eq!(step_lines(&part), Vec::<String>::new());
        part.msg("edit:1");
        part.msg("value:depth=15");
        part.msg("accept");
        assert_eq!(step_lines(&part), Vec::<String>::new());
    }
}

#[test]
fn undo_takes_the_offset_of_projected_edges_away_and_redo_brings_it_back() {
    let mut part = plate(FACE);
    let before = patterns(&part);
    part.msg("spattern:offset");
    part.click_sketch(3.0, 10.0);
    part.msg("accept");
    let offset = patterns(&part);
    assert!(offset.contains("Offset 1 sources=4 copies=4 "), "{offset}");
    part.msg("undo");
    assert_eq!(patterns(&part), before);
    part.msg("redo");
    assert_eq!(patterns(&part), offset);
}

#[test]
fn dragging_a_copy_of_a_projected_edge_moves_nothing() {
    let mut part = plate(FACE);
    part.msg("spattern:offset");
    part.click_sketch(3.0, 10.0);
    part.msg("accept");
    part.wait(1000);
    let points = |part: &WorkspaceHarness| {
        part.dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump points:"))
            .expect("dump lists the points")
    };
    let before = (points(&part), undo_steps(&part));
    assert!(before.0.contains("(25.000, 15.000)"), "{}", before.0);
    for grab in [(25.0, 15.0), (3.0, 15.0)] {
        let from = part.sketch_on_screen(grab.0, grab.1);
        let to = part.sketch_on_screen(grab.0 + 4.0, grab.1 - 7.0);
        part.move_to(from);
        part.press();
        for step in 1..=4u8 {
            part.wait(30);
            part.move_to(from + (to - from) * (f32::from(step) / 4.0));
        }
        part.release();
        part.wait(1000);
        assert_eq!((points(&part), undo_steps(&part)), before, "{grab:?}");
    }
}

/// Where the running drag shows the point it holds, `None` while no point is dragged.
fn dragged_to(part: &WorkspaceHarness) -> Option<Point2D> {
    let dump = part.dump();
    let line = dump.iter().find(|l| l.starts_with("debug dump drag:"))?;
    let number = |name: &str| {
        let (_, rest) = line.split_once(name)?;
        rest.split([',', ' ', '}']).next()?.parse().ok()
    };
    Some(Point2D::new(number(" x: ")?, number(" y: ")?))
}

#[test]
fn dragging_a_circle_held_on_the_copy_of_one_projected_edge_moves_nothing() {
    for edge in [(3.0, 10.0), (20.0, 3.0), (3.0, -10.0), (-20.0, 3.0)] {
        let mut part = plate(FACE);
        part.click_sketch(edge.0, edge.1);
        part.msg("spattern:linear");
        part.msg("value:count=2");
        part.msg("value:spacing=50");
        part.msg("accept");
        let corner = if edge.0 > 0.0 {
            (70.0, edge.1.signum() * 10.0)
        } else {
            (30.0, 10.0)
        };
        part.frame_sketch(Point2D::new(corner.0, corner.1), 8.0);
        part.msg("tool:circle");
        part.click_sketch(corner.0, corner.1);
        part.wait(1000);
        part.click_sketch(corner.0 + 5.0, corner.1);
        part.msg("escape");
        part.msg("tool:select");
        part.wait(1000);
        let sketch = |part: &WorkspaceHarness| {
            let dump = part.dump();
            let points = dump
                .into_iter()
                .find(|line| line.starts_with("debug dump points:"))
                .expect("dump lists the points");
            (points, undo_steps(part))
        };
        let before = sketch(&part);
        let from = part.sketch_on_screen(corner.0, corner.1);
        let to = part.sketch_on_screen(corner.0 + 4.0, corner.1 - 7.0);
        part.move_to(from);
        part.press();
        for step in 1..=4u8 {
            part.wait(30);
            part.move_to(from + (to - from) * (f32::from(step) / 4.0));
            let shown = dragged_to(&part);
            assert!(
                shown.is_none_or(|at| at.distance(Point2D::new(corner.0, corner.1)) < 1e-3),
                "{edge:?}: the drag shows it at {shown:?}"
            );
        }
        part.release();
        part.wait(1000);
        assert_eq!(sketch(&part), before, "{edge:?}");
    }
}

#[test]
fn fillet_and_chamfer_name_the_offset_of_projected_edges_that_owns_a_corner() {
    let corner: &[(f64, f64)] = &[(15.0, 5.0)];
    let curves: &[(f64, f64)] = &[(15.0, 0.0), (0.0, 5.0)];
    for (kind, clicks) in [
        ("fillet", corner),
        ("fillet", curves),
        ("chamfer", corner),
        ("chamfer", curves),
    ] {
        let mut part = plate(FACE);
        part.msg("spattern:offset");
        part.wait(1000);
        part.click_sketch(20.0, 3.0);
        part.msg("value:distance=-5");
        part.msg("accept");
        part.msg(&format!("sfillet:{kind}"));
        for (x, y) in clicks {
            assert_eq!(part.notice(), None, "{kind} before {clicks:?}");
            part.wait(1000);
            part.click_sketch(*x, *y);
        }
        assert_eq!(
            part.notice().as_deref(),
            Some("Offset 1 owns this corner of projected edges. Extrude the sketch, then fillet or chamfer the edge."),
            "{kind} at {clicks:?}"
        );
    }
}

/// The plate's projected outline with its copy 4 mm inside and a line across the upper edge of both, with `tool` armed.
fn line_over_a_copy(tool: &str) -> WorkspaceHarness {
    let mut part = plate(FACE);
    part.msg("spattern:offset");
    part.click_sketch(3.0, 10.0);
    part.msg("value:distance=-4");
    part.msg("accept");
    part.msg("tool:line");
    part.click_sketch(5.0, 14.0);
    part.click_sketch(5.0, 3.0);
    part.msg("escape");
    part.msg(tool);
    part.wait(1000);
    part
}

#[test]
fn trim_and_extend_say_why_a_copy_and_a_projected_edge_stay() {
    for tool in ["tool:trim", "tool:extend"] {
        for (x, y) in [(-3.0, 10.0), (-3.0, 6.0)] {
            let mut part = line_over_a_copy(tool);
            let before = undo_steps(&part);
            assert_eq!(part.notice(), None);
            part.click_sketch(x, y);
            assert_eq!(
                part.notice().as_deref(),
                Some(
                    "Copies and projected curves stay as they are. \
                     Trim or extend the curves that meet them instead."
                ),
                "{tool} at {x}, {y}"
            );
            assert_eq!(undo_steps(&part), before, "{tool} at {x}, {y}");
        }
    }
}

#[test]
fn trim_takes_a_line_between_a_projected_edge_and_its_copy_without_a_notice() {
    let mut part = line_over_a_copy("tool:trim");
    let before = undo_steps(&part);
    part.click_sketch(5.0, 8.0);
    assert_eq!(part.notice(), None);
    assert_ne!(undo_steps(&part), before);
}
