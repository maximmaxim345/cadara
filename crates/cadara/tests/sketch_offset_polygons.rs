//! An Extrude of a region bounded by an Offset of a polygon, through side count changes of the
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
