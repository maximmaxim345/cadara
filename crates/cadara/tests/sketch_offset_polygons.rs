//! An Offset of a polygon: a click on a side takes every side, also where other curves meet its
//! corners, and an Extrude of a region bounded by the offset, through side count changes of the
//! polygon, builds as it did before Mirror, Linear and Circular copied polygons: the offset's
//! copies read as plain curves, so such a region is found again by its position.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::Point2D;

const CHANGED: &str = "debug dump step: 1 Extrude 1 warning: A picked region changed, so the shape may be wrong. Check it, or pick the regions again.";
const LOST: &str = "debug dump step: 1 Extrude 1 error: A picked region is no longer in its sketch. Pick the regions again.";

/// Every step line of the dump that is no info.
fn step_lines(part: &WorkspaceHarness) -> Vec<String> {
    part.dump()
        .into_iter()
        .filter(|l| l.starts_with("debug dump step:") && !l.contains(" info: "))
        .collect()
}

/// The step lines after a hexagon of 10 mm radius on the origin, offset by `distance`, has the
/// region at `at` extruded and then gets `sides` sides.
fn after_side_count(distance: f64, at: (f64, f64), sides: u32) -> Vec<String> {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:polygon");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(10.0, 0.0);
    part.msg("tool:select");
    part.msg("spattern:offset");
    part.click_sketch(7.5, 4.33);
    part.msg(&format!("value:distance={distance}"));
    part.msg("accept");
    part.msg("finish");
    part.msg("add:extrude");
    part.click_region([at.0, at.1, 0.0], Point2D::new(at.0, at.1));
    part.msg("accept");
    assert_eq!(step_lines(&part), Vec::<String>::new());
    part.msg("edit:0");
    part.msg("editpoly:0");
    part.msg(&format!("value:sides={sides}"));
    part.msg("accept");
    part.msg("finish");
    step_lines(&part)
}

#[test]
fn an_extruded_ring_around_a_polygon_warns_after_a_side_count_change() {
    for sides in [5, 8] {
        assert_eq!(
            after_side_count(2.0, (0.0, 9.5), sides),
            [CHANGED],
            "{sides}"
        );
    }
}

#[test]
fn an_extrude_inside_an_inward_offset_is_lost_when_sides_go_and_warns_when_they_come() {
    assert_eq!(after_side_count(-4.0, (0.0, 0.5), 5), [LOST, CHANGED]);
    assert_eq!(after_side_count(-4.0, (0.0, 0.5), 8), [CHANGED]);
}

/// A Part sketching a hexagon of 10 mm radius on the origin, in Select.
fn hexagon() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:polygon");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(10.0, 0.0);
    part.msg("tool:select");
    part
}

/// Mirrors the hexagon about its own side between its corners at 0 and 60 degrees.
fn mirror_about_own_side(part: &mut WorkspaceHarness) {
    part.msg("spattern:mirror");
    part.msg("spfield:line");
    part.click_sketch(7.5, 4.33);
    part.msg("spfield:curves");
    part.click_sketch(-4.0, 3.0);
    part.msg("accept");
}

/// The `debug dump patterns:` line.
fn patterns(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump patterns:"))
        .expect("dump lists the patterns")
}

#[test]
fn a_click_on_a_side_offsets_every_side_of_a_hexagon_mirrored_about_its_own_side() {
    let mut part = hexagon();
    mirror_about_own_side(&mut part);
    part.msg("spattern:offset");
    part.click_sketch(0.0, -8.66);
    let dump = patterns(&part);
    assert!(
        dump.contains("dialog=Offset existing=false field=Some(Curves) sources=6 "),
        "{dump}"
    );
}

#[test]
fn a_click_on_a_side_offsets_every_side_of_a_hexagon_a_line_meets_at_a_corner() {
    let mut part = hexagon();
    part.msg("tool:line");
    part.click_sketch(10.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("escape");
    part.msg("tool:select");
    part.msg("spattern:offset");
    part.click_sketch(0.0, -8.66);
    let dump = patterns(&part);
    assert!(
        dump.contains("dialog=Offset existing=false field=Some(Curves) sources=6 "),
        "{dump}"
    );
    assert_eq!(part.notice(), None);
}

/// Where every copied point of the first pattern lies, in generation order.
fn offset_copies(part: &WorkspaceHarness) -> Vec<Point2D> {
    let view = part.view();
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(part.data())
        .expect("the part is open");
    let modeling_module::operation::ModelingOperation::Sketch(sketch) = &data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open")
        .item
        .operation
    else {
        panic!("the draft is a sketch");
    };
    let offset = sketch.patterns[0].0;
    sketch
        .pattern_copies()
        .into_iter()
        .filter(|(_, copy)| copy.pattern == offset)
        .filter_map(|(id, _)| sketch.point_position(id))
        .collect()
}

#[test]
fn an_offset_of_a_hexagon_stays_where_it_was_once_the_hexagon_is_mirrored_about_its_own_side() {
    let mut part = hexagon();
    part.msg("spattern:offset");
    part.click_sketch(0.0, -8.66);
    part.msg("accept");
    let before = offset_copies(&part);
    assert_eq!(before.len(), 6, "{}", patterns(&part));
    mirror_about_own_side(&mut part);
    assert!(
        patterns(&part).contains("Mirror 1 sources=6 "),
        "{}",
        patterns(&part)
    );
    let after = offset_copies(&part);
    assert_eq!(after.len(), before.len());
    for (a, b) in before.iter().zip(&after) {
        assert!(a.distance(*b) < 1e-9, "{a:?} moved to {b:?}");
    }
}

#[test]
fn the_dialog_judges_each_distance_of_an_offset() {
    let mut part = hexagon();
    part.msg("spattern:offset");
    part.click_sketch(7.5, 4.33);
    for (distance, blocker) in [
        ("2", "blocker=None"),
        ("-20", "The distance is too large for a curve."),
        ("-3", "blocker=None"),
    ] {
        part.msg(&format!("value:distance={distance}"));
        let dump = patterns(&part);
        assert!(dump.contains(blocker), "{distance}: {dump}");
    }
}
