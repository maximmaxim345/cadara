//! The Move face dialog driven without a window: what a click picks, the direction it starts with,
//! moving and turning, and how it says that a face can't move.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::move_face::MoveFace;
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use occara::geom::{Point, Vector};
use occara::shape::{AddableToWire, Edge, Face, Wire};
use storage::files::{archive_project, serialize_project};

const TOP: [f64; 3] = [20.0, 12.0, 10.0];
const FRONT: [f64; 3] = [20.0, 0.0, 5.0];

/// A 40 x 25 x 10 mm box.
fn a_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part
}

const FLOOR: [f64; 3] = [15.0, 12.0, 4.0];

/// The box with a 10 x 8 mm pocket 4 mm deep in its bottom, seen from below.
fn pocketed_box() -> WorkspaceHarness {
    let mut part = a_box();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(10.0, 8.0);
    part.click_sketch(20.0, 16.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:4");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("view:bottom");
    part.msg("fit");
    part
}

fn draft(part: &WorkspaceHarness) -> MoveFace {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::MoveFace(moved) = &draft.item.operation else {
        panic!("a Move face dialog");
    };
    moved.clone()
}

fn shape(part: &WorkspaceHarness) -> occara::shape::Shape {
    model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds")
        .shape
        .clone()
}

fn volume(part: &WorkspaceHarness) -> f64 {
    shape(part).volume()
}

/// Whether a line of the dump holds both `one` and `other`.
fn says(part: &WorkspaceHarness, one: &str, other: &str) -> bool {
    part.dump()
        .iter()
        .any(|line| line.contains(one) && line.contains(other))
}

#[test]
fn a_selected_face_moves_out_along_its_normal() {
    let mut part = a_box();
    part.click_world(FRONT);
    part.msg("add:moveface");
    part.msg("value:4");
    part.msg("accept");
    assert!((volume(&part) - 11_600.0).abs() < 1e-6);
}

#[test]
fn a_negative_distance_moves_a_face_into_the_body() {
    let mut part = a_box();
    part.msg("add:moveface");
    part.click_world(TOP);
    part.msg("value:-2.5");
    part.msg("accept");
    assert!((volume(&part) - 7500.0).abs() < 1e-6);
}

#[test]
fn a_face_turns_around_a_picked_edge() {
    let mut part = a_box();
    part.click_world(FRONT);
    part.msg("add:moveface");
    part.msg("mtype:turn");
    assert_eq!(draft(&part).axis, None);
    part.click_world([20.0, 0.0, 10.0]);
    assert!(matches!(
        draft(&part).axis,
        Some(Axis {
            reference: AxisRef::Edge(_),
            ..
        })
    ));
    part.msg("value:10");
    part.msg("accept");
    let wedge = 40.0 * 50.0 * 10.0f64.to_radians().tan();
    assert!(((volume(&part) - 10_000.0).abs() - wedge).abs() < 1e-6);
}

#[test]
fn an_axis_the_user_chose_stays_when_the_type_changes() {
    let mut part = a_box();
    part.click_world(FRONT);
    part.msg("add:moveface");
    part.msg("axis:z");
    part.msg("mtype:turn");
    assert_eq!(draft(&part).axis, Some(Axis::world(WorldAxis::Z)));
}

#[test]
fn an_axis_the_user_chose_stays_when_the_faces_started_with_the_same() {
    let mut part = a_box();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(30.0, 12.0);
    part.click_sketch(35.0, 12.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("add:moveface");
    part.click_world([26.0, 15.0, 9.0]);
    assert_eq!(draft(&part).axis, Some(Axis::world(WorldAxis::X)));
    part.msg("mtype:turn");
    assert_eq!(draft(&part).axis, None);
    part.msg("mtype:along");
    part.msg("axis:x");
    part.msg("mtype:turn");
    assert_eq!(draft(&part).axis, Some(Axis::world(WorldAxis::X)));
}

#[test]
fn the_direction_is_of_the_first_face_still_picked() {
    let mut part = a_box();
    part.msg("add:moveface");
    part.click_world(TOP);
    let top = draft(&part).axis;
    part.click_world(TOP);
    assert_eq!(draft(&part).axis, None);
    part.click_world(FRONT);
    let front = draft(&part).axis;
    assert!(front.is_some() && front != top);
    part.click_world(TOP);
    assert_eq!(draft(&part).axis, front);
    part.click_world(FRONT);
    assert_eq!(draft(&part).axis, top);
    part.msg("clear:faces");
    assert_eq!(draft(&part).axis, None);
    part.click_world(FRONT);
    assert_eq!(draft(&part).axis, front);
    part.msg("mtype:turn");
    assert_eq!(draft(&part).axis, None);
}

#[test]
fn a_direction_the_user_chose_stays_when_the_faces_change() {
    let mut part = a_box();
    part.msg("add:moveface");
    part.click_world(TOP);
    part.msg("axis:y");
    part.click_world(TOP);
    part.click_world(FRONT);
    assert_eq!(draft(&part).axis, Some(Axis::world(WorldAxis::Y)));
}

#[test]
fn a_flipped_direction_stays_when_the_faces_change() {
    let mut part = a_box();
    part.msg("add:moveface");
    part.click_world(TOP);
    part.msg("flip");
    let flipped = draft(&part).axis;
    part.click_world(TOP);
    part.click_world(FRONT);
    assert_eq!(draft(&part).axis, flipped);
}

#[test]
fn a_move_gets_its_direction_back_after_a_look_at_turn() {
    let mut part = a_box();
    part.click_world(FRONT);
    part.msg("add:moveface");
    let before = draft(&part);
    part.msg("mtype:turn");
    part.msg("mtype:along");
    assert_eq!(draft(&part), before);
}

#[test]
fn a_click_picks_one_face_until_connected_faces_is_on() {
    let mut part = pocketed_box();
    part.msg("add:moveface");
    part.click_world(FLOOR);
    assert_eq!(draft(&part).faces.len(), 1);
    part.click_world(FLOOR);
    part.msg("connected");
    part.click_world(FLOOR);
    assert_eq!(draft(&part).faces.len(), 5);
}

/// The box imported from a STEP file, with a hole of radius 5 at (20, 12) whose wall comes as two halves.
fn halved_hole() -> WorkspaceHarness {
    let at = |x, y| Point::new(x, y, 0.0);
    let corners = [at(0.0, 0.0), at(40.0, 0.0), at(40.0, 25.0), at(0.0, 25.0)];
    let sides = [0, 1, 2, 3].map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap());
    let halves = [17.0, 7.0]
        .map(|y| Edge::arc_of_circle(&at(25.0, 12.0), &at(20.0, y), &at(15.0, 12.0)).unwrap());
    let sides = Wire::new(&sides.each_ref().map(|e| e as &dyn AddableToWire)).unwrap();
    let halves = Wire::new(&halves.each_ref().map(|e| e as &dyn AddableToWire)).unwrap();
    let solid = Face::from_wires(&sides, &[&halves])
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 10.0))
        .unwrap();
    let file = occara::step::write(&occara::step::Product {
        name: "Box".into(),
        content: occara::step::Content::Part(solid, None),
    });
    let reg = modules::registry();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let root = project::FolderPath::Root;
    let path = std::path::Path::new("box.step");
    model_io::step_import::add_document(
        &view,
        &mut cb,
        &root,
        path,
        std::sync::Arc::new(project::Attachment::new(file.unwrap())),
        modeling_module::operation::import::FileFormat::Step,
        modeling_module::expression::LengthUnit::Millimeter,
    )
    .unwrap();
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let data = view.documents().next().unwrap().data()[0];
    let held = project.attachment_ids();
    let files = held
        .iter()
        .map(|id| (*id, &***view.attachment(*id).unwrap()));
    let log = serialize_project(&project, &reg).unwrap();
    let mut part = WorkspaceHarness::import(&archive_project(&log, files).unwrap(), data);
    part.msg("view:iso");
    part.msg("fit");
    part
}

#[test]
fn a_click_takes_both_halves_of_a_hole() {
    let mut part = halved_hole();
    let before = volume(&part);
    let halves = [[16.464, 15.536, 9.0], [15.302, 10.29, 9.0]];
    part.msg("add:moveface");
    part.click_world(halves[0]);
    assert_eq!(draft(&part).faces.len(), 2);
    part.click_world(halves[1]);
    assert_eq!(draft(&part).faces.len(), 0);
    part.msg("connected");
    part.click_world(halves[1]);
    assert_eq!(draft(&part).faces.len(), 2);
    part.msg("cancel");

    part.click_world(halves[1]);
    part.msg("add:moveface");
    assert_eq!(draft(&part).faces.len(), 2);
    part.msg("value:4");
    part.msg("accept");
    assert!((volume(&part) - before).abs() < 1e-6);
    let shape = shape(&part);
    let walls = shape.faces().filter(|f| f.cylinder_radius().is_some());
    let middles: Vec<f64> = walls.map(|f| f.centroid().unwrap().x()).collect();
    assert!(middles.len() == 2 && middles.iter().all(|x| (x - 24.0).abs() < 1e-6));
}

#[test]
fn a_whole_pocket_moves_in_one_step() {
    let mut part = pocketed_box();
    let before = volume(&part);
    part.msg("add:moveface");
    part.msg("connected");
    part.click_world(FLOOR);
    part.msg("axis:x");
    part.msg("value:8");
    part.msg("accept");
    assert!((volume(&part) - before).abs() < 1e-6);
    assert!(shape(&part).faces().any(|face| {
        let middle = face.centroid().unwrap();
        (middle.x() - 23.0).abs() < 1e-6 && (middle.z() - 4.0).abs() < 1e-6
    }));
}

#[test]
fn the_dialog_shows_the_number_of_its_type_with_its_handle() {
    let mut part = a_box();
    part.click_world(FRONT);
    part.msg("add:moveface");
    assert!(
        says(&part, "value handle:", "Distance="),
        "{:?}",
        part.dump()
    );
    part.msg("axis:x");
    part.msg("mtype:turn");
    assert!(says(&part, "value handle:", "Angle="), "{:?}", part.dump());
}

#[test]
fn a_move_through_the_body_says_that_it_is_too_far() {
    let mut part = a_box();
    part.click_world(TOP);
    part.msg("add:moveface");
    part.msg("value:-10");
    assert!(
        says(&part, "error: ", "can't move that far"),
        "{:?}",
        part.dump()
    );
}
