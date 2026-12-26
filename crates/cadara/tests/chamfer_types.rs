//! A Chamfer of two distances or of a distance and an angle, driven through the debug driver's messages,
//! clicks in the view and the widgets of the page.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget, SecondSize};
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::GeometryKey;

mod common;
use common::fillets::{block, click_text, dump_line, fillet, step, BACK, FRONT};

/// The block with a Chamfer dialog on its front edge, 3 mm wide.
fn equal() -> WorkspaceHarness {
    let mut part = block();
    part.msg("add:chamfer");
    part.click_world(FRONT);
    part.msg("value:3");
    part
}

fn chamfer(part: &WorkspaceHarness) -> Chamfer {
    match step(part).operation {
        ModelingOperation::Chamfer(chamfer) => chamfer,
        other => panic!("expected a chamfer, got {other:?}"),
    }
}

fn second(part: &WorkspaceHarness) -> Option<SecondSize> {
    chamfer(part).uneven.map(|uneven| uneven.size)
}

/// The label, value and place of the handle in the view.
fn handle(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump value handle:")
}

#[test]
fn a_new_chamfer_has_one_distance() {
    let mut part = equal();
    assert_eq!(second(&part), None);
    assert_eq!(part.ui_text("Distance 2"), None);
    assert_eq!(part.ui_text("Flip"), None);
}

#[test]
fn two_starts_at_the_distance_and_typing_goes_to_the_second() {
    let mut part = equal();
    click_text(&mut part, "Two sizes");
    assert_eq!(second(&part), Some(SecondSize::Distance(3.0)));
    assert!(part.ui_text("Distance 2").is_some());
    assert!(handle(&part).contains("Distance 2=3 "), "{}", handle(&part));
}

#[test]
fn angle_starts_at_45_degrees_and_typing_goes_to_it() {
    let mut part = equal();
    click_text(&mut part, "Size + angle");
    assert_eq!(
        second(&part),
        Some(SecondSize::Angle(std::f64::consts::FRAC_PI_4))
    );
    assert!(handle(&part).contains("Angle=45 "), "{}", handle(&part));
}

#[test]
fn the_handle_is_that_of_the_number_clicked_into() {
    let mut part = equal();
    part.msg("chamfertype:two");
    part.msg("value:distance_2=5");
    for (text, label) in [("5", "Distance 2=5 "), ("3", "Distance=3 ")] {
        let fields = part.ui_fields();
        let place = part.ui_field_texts().iter().position(|t| t == text);
        part.ui_click(fields[place.expect("the dialog shows the size")].center());
        // A press elsewhere in the dialog leaves the field.
        click_text(&mut part, "Chamfer type");
        assert!(handle(&part).contains(label), "{}", handle(&part));
    }
}

#[test]
fn a_chamfer_that_fails_keeps_its_handle_only_for_the_number_it_is_of() {
    let mut part = equal();
    part.msg("chamfertype:two");
    // The wall is 20 mm high.
    part.msg("value:distance_2=25");
    assert!(
        handle(&part).contains("Distance 2=25 "),
        "{}",
        handle(&part)
    );
    let fields = part.ui_fields();
    let place = part.ui_field_texts().iter().position(|t| t == "3");
    part.msg("value:distance=4");
    part.ui_click(fields[place.expect("the dialog shows the distance")].center());
    let shown = part.dump();
    let mut handles = shown
        .iter()
        .filter(|line| line.starts_with("debug dump value handle:"));
    assert!(
        handles.all(|line| !line.contains("Distance 2=")),
        "{shown:#?}"
    );
}

#[test]
fn flip_turns_the_sides_and_undoes_in_one_step() {
    let mut part = equal();
    part.msg("chamfertype:two");
    let before = step(&part);
    click_text(&mut part, "Flip");
    assert!(chamfer(&part).uneven.expect("it has two sizes").flip);
    part.msg("undo");
    assert_eq!(step(&part), before);
}

#[test]
fn an_edge_picked_later_gets_a_side_too() {
    let mut part = equal();
    part.msg("chamfertype:two");
    part.click_world(BACK);
    let sides = |part: &WorkspaceHarness| chamfer(part).sides().len();
    assert_eq!(sides(&part), 2);
    part.click_world(BACK);
    assert_eq!(sides(&part), 1);
}

#[test]
fn a_chamfer_with_no_edge_yet_can_have_two_sizes() {
    let mut part = block();
    part.msg("add:chamfer");
    part.msg("chamfertype:angle");
    part.click_world(FRONT);
    assert_eq!(chamfer(&part).sides().len(), 1);
}

#[test]
fn an_accepted_chamfer_builds_with_both_sizes() {
    let mut part = equal();
    part.msg("chamfertype:two");
    part.msg("value:distance_2=r * 2");
    part.msg("accept");
    assert_eq!(second(&part), Some(SecondSize::Distance(4.0)));
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    assert_eq!(model.errors, []);
}

#[test]
fn equal_again_drops_the_second_size_and_undoes_in_one_step() {
    let mut part = equal();
    part.msg("chamfertype:two");
    part.msg("value:distance_2=r * 2");
    let before = step(&part);
    click_text(&mut part, "Equal");
    assert_eq!(second(&part), None);
    assert!(step(&part)
        .expressions
        .iter()
        .all(|(input, _)| *input != Input::Number(Number::SecondDistance)));
    part.msg("undo");
    assert_eq!(step(&part), before);
}

#[test]
fn the_dialog_says_what_a_fillet_drops_and_the_fillet_takes_the_distance() {
    let drops_second = "A fillet takes the Distance as its radius and drops Distance 2.";
    let drops_angle = "A fillet takes the Distance as its radius and drops the Angle.";
    let mut part = equal();
    assert_eq!(part.ui_text(drops_second), None);
    part.msg("chamfertype:angle");
    assert!(part.ui_text(drops_angle).is_some());
    part.msg("chamfertype:two");
    assert!(part.ui_text(drops_second).is_some());
    click_text(&mut part, "Fillet");
    assert!((fillet(&part).radius - 3.0).abs() < 1e-9);
}

/// A point on the front wall of the block away from its edges, seen from the front.
const FRONT_WALL: [f64; 3] = [20.0, 0.0, 10.0];

/// The block seen from the front with a Chamfer dialog open.
fn from_the_front() -> WorkspaceHarness {
    let mut part = block();
    part.msg("view:front");
    part.msg("add:chamfer");
    part
}

/// Which way the faces the distance lies on look, one for each edge.
fn facing(part: &WorkspaceHarness) -> Vec<[f64; 3]> {
    let chamfer = chamfer(part);
    chamfer
        .sides()
        .iter()
        .map(|side| match side.face.fingerprint.geometry {
            GeometryKey::Plane { normal } => normal.map(f64::round),
            other => panic!("expected a flat face, got {other:?}"),
        })
        .collect()
}

const TO_THE_FRONT: [f64; 3] = [0.0, -1.0, 0.0];

#[test]
fn a_face_clicked_with_two_sizes_takes_the_distance_along_all_its_edges() {
    let mut part = from_the_front();
    part.msg("chamfertype:two");
    part.click_world(FRONT);
    assert_eq!(facing(&part), [[0.0, 0.0, 1.0]]);
    part.click_world(FRONT_WALL);
    assert_eq!(facing(&part), [TO_THE_FRONT; 4]);
}

#[test]
fn a_face_clicked_before_the_type_takes_the_distance_too() {
    let mut part = from_the_front();
    part.click_world(FRONT_WALL);
    part.msg("chamfertype:two");
    assert_eq!(facing(&part), [TO_THE_FRONT; 4]);
}

#[test]
fn a_face_selected_before_the_tool_takes_the_distance_too() {
    let mut part = block();
    part.msg("view:front");
    part.click_world(FRONT_WALL);
    part.msg("add:chamfer");
    part.msg("chamfertype:angle");
    assert_eq!(facing(&part), [TO_THE_FRONT; 4]);
}

#[test]
fn an_undone_face_click_leaves_no_side_behind() {
    let mut part = from_the_front();
    part.click_world(FRONT);
    part.click_world(FRONT_WALL);
    part.msg("undo");
    part.msg("chamfertype:two");
    assert_eq!(facing(&part), [[0.0, 0.0, 1.0]]);
}

#[test]
fn an_edge_picked_alone_follows_the_edges_beside_it() {
    let mut part = from_the_front();
    part.msg("chamfertype:two");
    part.click_world(FRONT);
    // The upright edge at the right of the front wall.
    part.click_world([60.0, 0.0, 5.0]);
    assert_eq!(facing(&part), [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]);
}

/// The faces the distance lies on in the shape, one for each edge.
fn lies_on(part: &WorkspaceHarness) -> Vec<[f64; 3]> {
    let mut faces = facing(part);
    if chamfer(part).uneven.expect("it has two sizes").flip {
        let picked = chamfer(part);
        let ChamferTarget::Edges(edges) = &picked.target;
        for (face, edge) in faces.iter_mut().zip(edges) {
            // The other wall beside an edge of a block faces where the middle of the edge lies but this one doesn't.
            let from_center = [30.0, 20.0, 10.0];
            let middle = edge.fingerprint.centroid;
            let out: [f64; 3] = std::array::from_fn(|i| {
                (middle[i] - from_center[i]).signum()
                    * f64::from((middle[i] - from_center[i]).abs() > 1e-6)
            });
            *face = std::array::from_fn(|i| out[i] - face[i]);
        }
    }
    faces
}

const UP: [f64; 3] = [0.0, 0.0, 1.0];

/// A point on the top of the block away from its edges.
const TOP_WALL: [f64; 3] = [20.0, 20.0, 20.0];

#[test]
fn a_face_clicked_with_flip_on_takes_the_distance() {
    let mut part = from_the_front();
    part.msg("chamfertype:two");
    part.click_world(FRONT);
    part.msg("flip");
    assert_eq!(lies_on(&part), [TO_THE_FRONT]);
    part.click_world(FRONT_WALL);
    assert!(chamfer(&part).uneven.expect("it has two sizes").flip);
    assert_eq!(lies_on(&part), [TO_THE_FRONT; 4]);
    part.msg("undo");
    assert_eq!(lies_on(&part), [TO_THE_FRONT]);
}

#[test]
fn an_edge_picked_alone_follows_the_flip() {
    let mut part = from_the_front();
    part.msg("chamfertype:two");
    part.msg("flip");
    part.click_world(FRONT);
    assert_eq!(lies_on(&part), [TO_THE_FRONT]);
    part.click_world([60.0, 0.0, 5.0]);
    assert_eq!(lies_on(&part), [TO_THE_FRONT; 2]);
}

/// An accepted chamfer around the front wall with the distance on that wall, opened again.
fn reopened(flip: bool) -> WorkspaceHarness {
    let mut part = from_the_front();
    part.msg("chamfertype:two");
    if flip {
        part.msg("flip");
    }
    part.click_world(FRONT_WALL);
    part.msg("accept");
    part.msg("edit:2");
    part
}

#[test]
fn equal_and_back_keeps_the_faces_and_the_flip() {
    for flip in [false, true] {
        for back in ["chamfertype:two", "chamfertype:angle"] {
            let mut part = reopened(flip);
            let before = chamfer(&part).uneven.expect("it has two sizes");
            part.msg("chamfertype:equal");
            assert_eq!(second(&part), None);
            part.msg("value:2");
            part.msg(back);
            let after = chamfer(&part).uneven.expect("it has two sizes");
            assert_eq!(after.sides, before.sides);
            assert_eq!(after.flip, flip);
        }
    }
}

#[test]
fn a_face_clicked_while_equal_wins_over_the_faces_from_before() {
    let mut part = reopened(false);
    part.msg("chamfertype:equal");
    part.msg("view:top");
    part.click_world(TOP_WALL);
    part.msg("chamfertype:two");
    let on_top = lies_on(&part).iter().filter(|face| **face == UP).count();
    assert_eq!(on_top, 4, "{:?}", lies_on(&part));
    // The upright and the lower edges of the front wall keep it.
    let on_front = lies_on(&part)
        .iter()
        .filter(|face| **face == TO_THE_FRONT)
        .count();
    assert_eq!(on_front, 3, "{:?}", lies_on(&part));
}

#[test]
fn an_undone_click_while_equal_leaves_the_faces_clicked_before() {
    let mut part = from_the_front();
    part.click_world(FRONT_WALL);
    part.msg("view:top");
    part.click_world(TOP_WALL);
    part.msg("undo");
    // A new edit in place of the undone one.
    part.msg("value:2");
    part.msg("chamfertype:two");
    assert_eq!(lies_on(&part), [TO_THE_FRONT; 4]);
}

#[test]
fn a_click_redone_while_equal_counts_again() {
    let mut part = from_the_front();
    part.click_world(FRONT_WALL);
    part.msg("undo");
    part.msg("redo");
    part.msg("chamfertype:two");
    assert_eq!(lies_on(&part), [TO_THE_FRONT; 4]);
}

#[test]
fn an_edge_taken_out_and_picked_again_forgets_the_face_clicked_for_it() {
    let mut part = from_the_front();
    part.click_world(FRONT_WALL);
    part.msg("clear:edges");
    part.click_world(FRONT);
    part.msg("chamfertype:two");
    assert_eq!(lies_on(&part), [UP]);
}
