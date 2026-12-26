//! A hole placed by a click on a cylinder, driven like a user: what places one, what moves it and
//! what the dialog says.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::on_cylinder::{AxisEnd, OnCylinder};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;

const ROUND: &str = "Centers=Some(\"1 point on a round face\")";
const FLAT: &str = "Centers=Some(\"1 point on a face\")";
/// Toward the camera of a new part, across the axis.
const NEAR: f64 = std::f64::consts::FRAC_1_SQRT_2;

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

/// Whether the hole of the open dialog is a pocket.
fn drafts_pocket(part: &WorkspaceHarness) -> bool {
    let data = part
        .view()
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data
        .session_data
        .draft
        .as_ref()
        .expect("the dialog is open");
    matches!(&draft.item.operation, ModelingOperation::Hole(hole) if hole.is_pocket())
}

fn placed(part: &WorkspaceHarness) -> OnCylinder {
    hole(part)
        .on_cylinder()
        .cloned()
        .expect("the hole sits on a cylinder")
}

fn circle_step(part: &mut WorkspaceHarness, radius: f64, height: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(radius, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
}

/// A shaft of radius 10 up to z 40.
fn shaft() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    circle_step(&mut part, 10.0, 40.0);
    part.msg("accept");
    part
}

/// The shaft with its top edge chamfered by 4 mm.
fn chamfered() -> WorkspaceHarness {
    let mut part = shaft();
    part.msg("add:chamfer");
    part.click_world([10.0 * NEAR, -10.0 * NEAR, 40.0]);
    part.msg("value:4");
    part.msg("accept");
    part
}

/// On the side of the shaft at height `z`, toward the camera.
fn side(z: f64) -> [f64; 3] {
    [10.0 * NEAR, -10.0 * NEAR, z]
}

#[track_caller]
fn assert_place(on: &OnCylinder, end: AxisEnd, distance: f64, degrees: f64) {
    assert_eq!(on.end, end);
    assert!((on.distance - distance).abs() < 0.3, "{on:?}");
    assert!((on.angle.to_degrees() - degrees).abs() < 1.5, "{on:?}");
}

#[test]
fn a_click_on_a_shaft_places_a_hole_from_its_nearer_end() {
    let mut part = shaft();
    part.msg("add:hole");
    part.click_world(side(30.0));
    let shown = fields(&part);
    assert!(shown.contains(ROUND), "{shown}");
    assert!(!shown.contains("References"), "{shown}");
    part.msg("accept");
    let on = placed(&part);
    assert_place(&on, AxisEnd::End, 10.0, -45.0);
    // The numbers have the steps of their handles.
    assert!((on.distance * 100.0 - (on.distance * 100.0).round()).abs() < 1e-9);
    let tenths = on.angle.to_degrees() * 10.0;
    assert!((tenths - tenths.round()).abs() < 1e-6);
    let built = data(&part).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.volume() < std::f64::consts::PI * 100.0 * 40.0 - 50.0);
}

#[test]
fn a_click_inside_a_tube_places_a_hole_on_its_wall() {
    let mut part = WorkspaceHarness::part();
    circle_step(&mut part, 20.0, 20.0);
    part.msg("accept");
    circle_step(&mut part, 15.0, 20.0);
    part.msg("extent:through");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("add:hole");
    part.click_world([-15.0 * NEAR, 15.0 * NEAR, 16.0]);
    part.msg("hextent:all");
    part.msg("accept");
    let on = placed(&part);
    assert_place(&on, AxisEnd::End, 4.0, 135.0);
    let built = data(&part).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let wall = built
        .shape
        .classify_points(
            &[
                [-17.5 * NEAR, 17.5 * NEAR, 16.0],
                [17.5 * NEAR, -17.5 * NEAR, 16.0],
            ],
            1e-7,
        )
        .expect("classified");
    assert_eq!(
        wall,
        [
            occara::shape::PointState::Outside,
            occara::shape::PointState::Inside
        ],
        "only the clicked side is drilled"
    );
}

#[test]
fn the_dialog_types_the_distance_and_the_angle() {
    let mut part = shaft();
    part.msg("add:hole");
    part.click_world(side(30.0));
    part.msg("value:from_end=12");
    part.msg("value:angle_around=30");
    part.msg("accept");
    let on = placed(&part);
    assert!((on.distance - 12.0).abs() < 1e-9);
    assert!((on.angle.to_degrees() - 30.0).abs() < 1e-9);
    // Reopened, the dialog shows the same place.
    part.msg("edit:2");
    assert!(fields(&part).contains(ROUND), "{}", fields(&part));
    part.msg("accept");
    assert_eq!(placed(&part), on);
}

#[test]
fn another_click_replaces_the_place_whatever_it_lies_on() {
    let mut part = shaft();
    part.msg("add:hole");
    part.click_world(side(30.0));
    part.msg("field:centers");
    part.click_world([2.0, 1.0, 40.0]);
    assert!(fields(&part).contains(FLAT), "{}", fields(&part));
    part.msg("field:centers");
    part.click_world(side(8.0));
    assert!(fields(&part).contains(ROUND), "{}", fields(&part));
    part.msg("accept");
    assert_place(&placed(&part), AxisEnd::Start, 8.0, -45.0);
    assert!(hole(&part).centers.is_empty());
}

#[test]
fn a_new_click_drops_what_was_typed_for_the_old_place() {
    let mut part = shaft();
    part.msg("addparam:gap=9");
    part.msg("add:hole");
    part.click_world(side(30.0));
    part.msg("value:from_end=gap");
    part.msg("field:centers");
    part.click_world(side(25.0));
    part.msg("accept");
    assert_place(&placed(&part), AxisEnd::End, 15.0, -45.0);
    let steps = data(&part);
    let step = steps.steps().last().expect("the hole is the last step");
    assert!(step.expressions.is_empty(), "{:?}", step.expressions);
}

#[test]
fn a_click_on_a_cone_says_what_takes_a_hole_and_keeps_the_place() {
    let mut part = chamfered();
    part.msg("add:hole");
    part.take_notices();
    let cone = [8.0 * NEAR, -8.0 * NEAR, 38.0];
    part.click_world(cone);
    assert_eq!(
        part.take_notices(),
        ["Hole takes flat faces and cylinders. For another face, sketch a point on a plane and pick that point."]
    );
    assert!(fields(&part).contains("Centers=None"), "{}", fields(&part));
    part.click_world(side(20.0));
    part.msg("field:centers");
    part.click_world(cone);
    assert!(fields(&part).contains(ROUND), "{}", fields(&part));
    // The refused click leaves Centers picking.
    part.click_world(side(24.0));
    part.msg("accept");
    assert_place(&placed(&part), AxisEnd::End, 12.0, -45.0);
}

#[test]
fn a_hexagon_or_d_shaft_stays_off_a_round_face() {
    let mut part = shaft();
    part.msg("add:hole");
    part.click_world(side(20.0));
    for message in ["htype:hexagon", "htype:dshaft", "hsize:m3nut"] {
        part.msg(message);
        assert!(!drafts_pocket(&part), "{message}");
    }
    // Chosen on a flat face, it stays there when a cylinder is clicked.
    part.msg("field:centers");
    part.click_world([2.0, 1.0, 40.0]);
    part.msg("htype:hexagon");
    assert!(drafts_pocket(&part));
    part.take_notices();
    part.msg("field:centers");
    part.click_world(side(20.0));
    assert_eq!(
        part.take_notices(),
        ["Hexagon and D shaft are for flat faces. Pick a flat face, or another type."]
    );
    assert!(fields(&part).contains(FLAT), "{}", fields(&part));
    // The refused click left the picking on. As another type the same click places it.
    part.msg("htype:simple");
    part.click_world(side(20.0));
    assert!(fields(&part).contains(ROUND), "{}", fields(&part));
}
