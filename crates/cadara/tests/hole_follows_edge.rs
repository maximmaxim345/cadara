//! A hole placed on the center of a round edge follows the edge, driven like a user: what places
//! one, what lets go of the edge and what the dialog shows.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::ModelingModule;

const FOLLOWS: &str = "Centers=Some(\"Center of a round edge\")";
const PLACED: &str = "Centers=Some(\"1 point on a face\")";
/// On the top edge of the boss, off its center along X and Y.
const RIM: [f64; 3] = [10.0 + 7.071_067_8, 5.0 - 7.071_067_8, 20.0];

/// The `dump` line starting with `start`.
fn dumped(part: &WorkspaceHarness, start: &str) -> String {
    let lines = part.dump();
    lines
        .iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {lines:#?}"))
        .clone()
}

fn fields(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump fields:")
}

fn data(part: &WorkspaceHarness) -> PersistentData {
    part.view()
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open")
        .persistent
        .clone()
}

/// The last hole of the part.
fn hole(part: &WorkspaceHarness) -> Hole {
    data(part)
        .steps()
        .iter()
        .rev()
        .find_map(|s| match &s.operation {
            ModelingOperation::Hole(hole) => Some(hole.clone()),
            _ => None,
        })
        .expect("the part has a hole")
}

/// Where the axes of the round faces of `radius` lie, along X and Y.
fn axes(built: &BuiltModel, radius: f64) -> Vec<[f64; 2]> {
    built
        .shape
        .faces()
        .filter(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - radius).abs() < 1e-6)
        })
        .filter_map(|f| f.revolution_axis())
        .map(|axis| [axis.location().x(), axis.location().y()])
        .collect()
}

#[track_caller]
fn assert_near(found: [f64; 2], expected: [f64; 2], within: f64) {
    assert!(
        (0..2).all(|i| (found[i] - expected[i]).abs() < within),
        "{found:?}, not {expected:?}"
    );
}

/// An 80 x 60 x 8 mm plate around the origin.
fn plate() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-40.0, -30.0);
    part.click_sketch(40.0, 30.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:8");
    part.msg("accept");
    part
}

/// The plate with a boss of radius 10 at (10, 5) up to z 20.
fn plate_with_boss() -> WorkspaceHarness {
    let mut part = plate();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(10.0, 5.0);
    part.click_sketch(20.0, 5.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part
}

/// The same part with a hole placed by selecting the top edge of the boss first.
fn drilled_boss() -> WorkspaceHarness {
    let mut part = plate_with_boss();
    part.click_world(RIM);
    part.msg("add:hole");
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("accept");
    part
}

/// Edits the sketch of the boss and drags its center by about 4 mm along X.
fn drag_boss(part: &mut WorkspaceHarness) {
    part.msg("edit:2");
    drag_center(part, 10.0, 5.0);
}

/// Drags the point at (`x`, `y`) of the open sketch by about 4 mm along X.
fn drag_center(part: &mut WorkspaceHarness, x: f64, y: f64) {
    let (from, to) = (
        part.sketch_on_screen(x, y),
        part.sketch_on_screen(x + 4.0, y),
    );
    part.move_to(from);
    part.press();
    for step in 1..=8u8 {
        part.move_to(from + (to - from) * (f32::from(step) / 8.0));
    }
    part.release();
    part.msg("finish");
}

#[test]
fn a_hole_at_the_center_of_a_boss_moves_with_it() {
    let mut part = drilled_boss();
    assert_near(axes(&data(&part).build(), 2.5)[0], [10.0, 5.0], 0.1);
    let volume = data(&part).shape().volume();
    drag_boss(&mut part);
    let built = data(&part).build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let boss = axes(&built, 10.0)[0];
    assert_near(boss, [14.0, 5.0], 0.5);
    assert_near(axes(&built, 2.5)[0], boss, 1e-6);
    assert!((built.shape.volume() - volume).abs() < 1.0);
}

#[test]
fn an_edited_hole_keeps_the_edge_it_follows() {
    let mut part = drilled_boss();
    drag_boss(&mut part);
    let before = hole(&part);
    part.msg("edit:4");
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("field:centers");
    part.msg("value:diameter=6");
    part.msg("accept");
    let after = hole(&part);
    assert_eq!(after.concentric, before.concentric);
    let built = data(&part).build();
    assert_near(axes(&built, 3.0)[0], axes(&built, 10.0)[0], 1e-6);
}

#[test]
fn a_click_on_a_round_edge_places_the_hole_at_its_center() {
    let mut part = plate_with_boss();
    part.msg("add:hole");
    part.click_world(RIM);
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("accept");
    let built = data(&part).build();
    assert_near(axes(&built, 2.5)[0], axes(&built, 10.0)[0], 1e-9);
}

#[test]
fn a_click_on_the_face_lets_go_of_the_edge() {
    let mut part = drilled_boss();
    part.msg("edit:4");
    part.msg("field:centers");
    part.click_world([6.0, 2.0, 20.0]);
    assert!(fields(&part).contains(PLACED), "{}", fields(&part));
    part.msg("accept");
    assert_eq!(hole(&part).concentric, None);
    drag_boss(&mut part);
    assert_near(axes(&data(&part).build(), 2.5)[0], [6.0, 2.0], 0.2);
}

#[test]
fn a_reference_edge_lets_go_and_counts_from_where_the_hole_is() {
    let mut part = drilled_boss();
    drag_boss(&mut part);
    let at = axes(&data(&part).build(), 2.5)[0];
    part.msg("edit:4");
    part.msg("field:references");
    part.click_world([40.0, 20.0, 8.0]);
    assert!(fields(&part).contains(PLACED), "{}", fields(&part));
    part.msg("accept");
    let hole = hole(&part);
    assert_eq!(hole.concentric, None);
    assert_eq!(hole.references.len(), 1);
    assert!((hole.references[0].distance - (40.0 - at[0])).abs() < 0.01);
    assert_near(axes(&data(&part).build(), 2.5)[0], at, 0.01);
}

#[test]
fn a_hole_that_lost_its_edge_can_take_another() {
    let mut part = plate();
    for x in [-20.0, 20.0] {
        part.msg("add:hole");
        part.click_world([x, 0.0, 8.0]);
        part.msg("value:diameter=10");
        part.msg("accept");
    }
    part.click_world([-15.0, 0.0, 8.0]);
    part.msg("add:hole");
    part.msg("value:diameter=12");
    part.msg("accept");
    assert_near(axes(&data(&part).build(), 6.0)[0], [-20.0, 0.0], 0.2);
    part.msg("suppress:2");
    let built = data(&part).build();
    let [warning] = built.warnings.as_slice() else {
        panic!("{:?}", built.warnings)
    };
    assert!(
        warning.message.contains("on Hole 1, which is suppressed"),
        "{}",
        warning.message
    );
    assert_near(axes(&built, 6.0)[0], [-20.0, 0.0], 0.2);
    part.msg("edit:4");
    assert!(part.ui_text("Pick again").is_some());
    assert!(part.ui_text("Looks right").is_none(), "the edge comes back");
    part.msg("field:centers");
    part.click_world([25.0, 0.0, 8.0]);
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("accept");
    let built = data(&part).build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_near(axes(&built, 6.0)[0], [20.0, 0.0], 0.2);
}

/// Clicks `beside` logical pixels below the drawn point `at`.
fn click_below(part: &mut WorkspaceHarness, at: [f64; 3], beside: f32) {
    let at = part.on_screen(at) + iced::Vector::new(0.0, beside);
    part.move_to(at);
    part.press();
    part.release();
}

#[test]
fn a_click_beside_the_foot_of_a_boss_places_the_hole_there() {
    let mut part = plate_with_boss();
    part.msg("add:hole");
    // The view looks from the front, the right and above.
    let toward = std::f64::consts::FRAC_1_SQRT_2 * 10.0;
    let foot = [10.0 + toward, 5.0 - toward, 8.0];
    click_below(&mut part, foot, 8.0);
    assert!(fields(&part).contains(PLACED), "{}", fields(&part));
    part.msg("accept");
    assert_eq!(hole(&part).concentric, None);
    let at = axes(&data(&part).build(), 2.5)[0];
    let from_boss = (at[0] - 10.0).hypot(at[1] - 5.0);
    assert!((10.0..14.0).contains(&from_boss), "{at:?}");
}

#[test]
fn a_click_beside_the_top_edge_of_a_boss_still_takes_its_center() {
    let mut part = plate_with_boss();
    part.msg("add:hole");
    click_below(&mut part, RIM, 6.0);
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
}

#[test]
fn undo_and_redo_carry_the_edge_a_hole_follows() {
    let mut part = drilled_boss();
    let following = hole(&part).concentric;
    assert!(following.is_some());
    part.msg("edit:4");
    part.msg("field:centers");
    part.click_world([6.0, 2.0, 20.0]);
    part.msg("undo");
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("redo");
    assert!(fields(&part).contains(PLACED), "{}", fields(&part));
    part.msg("accept");
    assert_eq!(hole(&part).concentric, None);
    part.msg("undo");
    assert_eq!(hole(&part).concentric, following);
    drag_boss(&mut part);
    let built = data(&part).build();
    assert_near(axes(&built, 2.5)[0], axes(&built, 10.0)[0], 1e-6);
}

#[test]
fn a_reopened_tab_keeps_the_edge_an_open_hole_follows() {
    let mut part = plate_with_boss();
    part.msg("add:hole");
    part.click_world(RIM);
    part.reopen();
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("accept");
    assert!(hole(&part).concentric.is_some());
}

/// Two holes in one place: the first 10 mm wide, the second 12 mm wide on its rim, which it cuts away.
/// Then the first is moved by about 4 mm, taking the second along.
fn moved_wider_hole() -> WorkspaceHarness {
    let mut part = plate();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(-20.0, 0.0);
    part.click_sketch(-15.0, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:subtract");
    part.msg("value:8");
    part.msg("accept");
    part.click_world([-15.0, 0.0, 8.0]);
    part.msg("add:hole");
    part.msg("value:diameter=12");
    part.msg("accept");
    assert_near(axes(&data(&part).build(), 6.0)[0], [-20.0, 0.0], 0.1);
    part.msg("edit:2");
    drag_center(&mut part, -20.0, 0.0);
    let at = axes(&data(&part).build(), 6.0)[0];
    assert_near(at, [-16.0, 0.0], 0.5);
    assert!(at[0] > -18.0, "the hole moved: {at:?}");
    part
}

#[test]
fn a_reference_edge_counts_from_a_hole_wider_than_the_rim_it_follows() {
    let mut part = moved_wider_hole();
    let at = axes(&data(&part).build(), 6.0)[0];
    part.msg("edit:4");
    part.msg("field:references");
    part.click_world([40.0, 20.0, 8.0]);
    part.msg("accept");
    let hole = hole(&part);
    assert_eq!(hole.concentric, None);
    assert_eq!(hole.references.len(), 1);
    assert!(
        (hole.references[0].distance - (40.0 - at[0])).abs() < 0.01,
        "{:?} from {at:?}",
        hole.references[0].distance
    );
    assert_near(axes(&data(&part).build(), 6.0)[0], at, 0.01);
}

#[test]
fn the_centers_field_shows_a_hole_wider_than_the_rim_it_follows_where_it_is() {
    use modeling_workspace::viewport::state::PointPick;
    let mut part = moved_wider_hole();
    let hole_at = axes(&data(&part).build(), 6.0)[0];
    part.msg("edit:4");
    part.msg("field:centers");
    let state = part.view_state();
    let [PointPick::Face { at, .. }] = state.view.picked_points.as_slice() else {
        panic!("{:?}", state.view.picked_points)
    };
    assert_near([at[0], at[1]], hole_at, 1e-6);
}

/// The plate with a sketch on its top that has a point at each of `SPOTS`.
fn plate_with_points() -> WorkspaceHarness {
    let mut part = plate();
    part.click_world([30.0, -20.0, 8.0]);
    part.msg("add:sketch");
    part.msg("tool:point");
    for x in SPOTS {
        let at = part.on_screen([x, 0.0, 8.0]);
        part.move_to(at);
        part.press();
        part.release();
    }
    part.msg("finish");
    part
}

/// The plate with three 6 mm wide holes at the points of a sketch on its top and a 9 mm wide hole
/// placed by a click on the rim of the middle one.
fn three_points_and_a_wider_hole() -> WorkspaceHarness {
    let mut part = plate_with_points();
    part.msg("add:hole");
    for x in SPOTS {
        part.click_world([x, 0.0, 8.0]);
    }
    assert!(
        fields(&part).contains("Centers=Some(\"3 points\")"),
        "{}",
        fields(&part)
    );
    part.msg("value:diameter=6");
    part.msg("accept");
    part.msg("add:hole");
    part.click_world([3.0, 0.0, 8.0]);
    assert!(
        fields(&part).contains("Centers=Some(\"1 point\")"),
        "{}",
        fields(&part)
    );
    part.msg("value:diameter=9");
    part.msg("accept");
    let wide = hole(&part);
    assert_eq!(wide.concentric, None);
    assert_eq!(wide.points.map(|p| p.points.len()), Some(1));
    assert_near(axes(&data(&part).build(), 4.5)[0], [0.0, 0.0], 0.1);
    part
}

/// Where the three sketch points lie along X.
const SPOTS: [f64; 3] = [-20.0, 0.0, 20.0];

#[test]
fn a_hole_on_the_rim_of_one_of_three_stays_when_the_first_is_taken_away() {
    let mut part = three_points_and_a_wider_hole();
    part.msg("edit:3");
    part.msg("field:centers");
    part.click_world([SPOTS[0], 0.0, 8.0]);
    assert!(
        fields(&part).contains("Centers=Some(\"2 points\")"),
        "{}",
        fields(&part)
    );
    part.msg("accept");
    let built = data(&part).build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_near(axes(&built, 4.5)[0], [0.0, 0.0], 0.1);
}

#[test]
fn a_hole_on_the_rim_of_one_of_three_stays_when_the_first_point_is_deleted() {
    let mut part = three_points_and_a_wider_hole();
    part.msg("edit:2");
    let first = part.on_screen([SPOTS[0], 0.0, 8.0]);
    part.move_to(first);
    part.press();
    part.release();
    part.ui_key("Delete");
    part.msg("finish");
    let built = data(&part).build();
    let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(messages, ["1 hole lost its sketch point."]);
    assert_near(axes(&built, 4.5)[0], [0.0, 0.0], 0.1);
}

#[test]
fn a_hole_on_a_rim_stays_when_the_hole_of_the_rim_moves_to_sketch_points() {
    use modeling_workspace::viewport::state::PointPick;
    let mut part = plate_with_points();
    part.msg("add:hole");
    part.click_world([0.0, 20.0, 8.0]);
    part.msg("value:diameter=6");
    part.msg("accept");
    part.msg("add:hole");
    part.click_world([3.0, 20.0, 8.0]);
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("value:diameter=9");
    part.msg("accept");
    let place = axes(&data(&part).build(), 4.5)[0];
    assert_near(place, [0.0, 20.0], 0.2);
    part.msg("edit:3");
    part.msg("field:centers");
    for x in SPOTS {
        part.click_world([x, 0.0, 8.0]);
    }
    part.click_world([SPOTS[0], 0.0, 8.0]);
    assert!(
        fields(&part).contains("Centers=Some(\"2 points\")"),
        "{}",
        fields(&part)
    );
    part.msg("accept");
    let built = data(&part).build();
    let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        ["The hole whose edge this one follows now drills at sketch points, so this hole stays where it was placed."]
    );
    assert_near(axes(&built, 4.5)[0], place, 1e-6);
    part.msg("edit:4");
    assert!(part.ui_text("Pick again").is_some());
    assert!(part.ui_text("Looks right").is_some());
    let held = part.view_state().inbox.held_edges.clone();
    assert!(
        held.is_empty(),
        "the rim of another point draws held: {held:?}"
    );
    part.msg("field:centers");
    let state = part.view_state();
    let [PointPick::Face { at, .. }] = state.view.picked_points.as_slice() else {
        panic!("{:?}", state.view.picked_points)
    };
    assert_near([at[0], at[1]], place, 1e-6);
}

/// The plate with the boss and, 10 mm above it, a sketch that holds only its projected top edge.
fn boss_with_projected_edge() -> WorkspaceHarness {
    let mut part = plate_with_boss();
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg("value:offset=30");
    part.msg("accept");
    part.msg("row:4");
    part.msg("add:sketch");
    part.msg("tool:project");
    part.click_world(RIM);
    part.msg("finish");
    part
}

#[test]
fn a_hole_takes_the_center_of_a_projected_circle_and_follows_it() {
    let mut part = boss_with_projected_edge();
    part.msg("add:hole");
    part.click_world([10.0, 5.0, 30.0]);
    part.msg("value:diameter=6");
    part.msg("hextent:all");
    part.msg("accept");
    assert_near(axes(&data(&part).build(), 3.0)[0], [10.0, 5.0], 1e-6);
    drag_boss(&mut part);
    let moved = axes(&data(&part).build(), 3.0)[0];
    assert!(moved[0] > 12.0, "{moved:?}");
    part.msg("edit:6");
    assert!(
        fields(&part).contains("Centers=Some(\"1 point\")"),
        "{}",
        fields(&part)
    );
}

#[test]
fn a_selected_projected_circle_places_a_hole_at_its_center() {
    let mut part = boss_with_projected_edge();
    part.click_world([RIM[0], RIM[1], 30.0]);
    part.msg("add:hole");
    assert!(
        fields(&part).contains("Centers=Some(\"1 point\")"),
        "{}",
        fields(&part)
    );
}

#[test]
fn a_hole_follows_a_round_edge_a_wall_cuts_in_two() {
    let mut part = plate();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(21.0, -25.0);
    part.click_sketch(22.5, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(10.0, 5.0);
    part.click_sketch(20.0, 5.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.click_world([2.928_932_2, -2.071_067_8, 20.0]);
    part.msg("add:hole");
    assert!(fields(&part).contains(FOLLOWS), "{}", fields(&part));
    part.msg("accept");
    part.msg("edit:4");
    drag_center(&mut part, 10.0, 5.0);
    let built = data(&part).build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let moved = axes(&built, 2.5)[0];
    assert!(moved[0] > 12.0, "{moved:?}");
}
