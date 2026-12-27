//! Lists of picks in a step's dialog after an earlier step changed: a new pick
//! takes the place of a lost one, Remove drops the lost ones and Undo brings
//! them back.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::chamfer::ChamferTarget;
use modeling_module::operation::extrude::{Extrude, RegionSelection};
use modeling_module::operation::fillet::FilletTarget;
use modeling_module::operation::pattern::PatternSource;
use modeling_module::operation::sketch::SketchChange;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;

type At = (f64, f64);

fn data(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.persistent.clone()
}

fn built(part: &WorkspaceHarness) -> BuiltModel {
    data(part).build()
}

/// The last step, or its draft while its dialog is open.
fn last(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.session_data.draft.as_ref().map_or_else(
        || {
            let steps = data.persistent.steps();
            steps.last().expect("the part has steps").operation.clone()
        },
        |draft| draft.item.operation.clone(),
    )
}

/// How many picks the list of the last step holds.
fn held(part: &WorkspaceHarness) -> usize {
    match last(part) {
        ModelingOperation::Fillet(f) => match f.target {
            FilletTarget::Edges(edges) => edges.len(),
            other => panic!("the fillet takes edges, not {other:?}"),
        },
        ModelingOperation::Chamfer(c) => {
            let ChamferTarget::Edges(edges) = c.target;
            edges.len()
        }
        ModelingOperation::Shell(s) => s.faces.len(),
        ModelingOperation::Extrude(e) => e.faces.len(),
        ModelingOperation::Combine(c) => c.tools.len(),
        ModelingOperation::Pattern(p) => match p.source() {
            PatternSource::Features(steps) => steps.len(),
            PatternSource::Bodies { bodies, .. } => bodies.len(),
        },
        ModelingOperation::Sweep(s) => s.path.len(),
        ModelingOperation::Loft(l) => l.sections.len(),
        ModelingOperation::Hole(h) => h.points.map_or(0, |p| p.points.len()),
        other => panic!("{other:?} holds no list"),
    }
}

/// The errors and warnings the last step built with, `None` while it built without one.
fn complaints(part: &WorkspaceHarness) -> Vec<String> {
    let step = data(part).steps().last().expect("the part has steps").id;
    let built = built(part);
    let errors = built.errors.iter().filter(|e| e.step == step);
    let warnings = built.warnings.iter().filter(|w| w.step == step);
    errors
        .map(ToString::to_string)
        .chain(warnings.map(|w| w.message.clone()))
        .collect()
}

/// The lines of the open dialog's status block, once the view drew the model of the last change.
fn status(part: &mut WorkspaceHarness) -> Vec<String> {
    part.msg("fit");
    let lines = part.dump().into_iter();
    lines
        .filter_map(|l| Some(l.strip_prefix("debug dump status: ")?.to_string()))
        .collect()
}

fn draw(part: &mut WorkspaceHarness, through: impl IntoIterator<Item = At>) {
    part.msg("tool:line");
    for (x, y) in through {
        part.click_sketch(x, y);
    }
    part.msg("escape");
}

/// Sketches the rectangle from `a` to `b` on the ground and extrudes it by `height` as a part of its own.
fn add_box(part: &mut WorkspaceHarness, a: At, b: At, height: &str) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(a.0, a.1);
    part.click_sketch(b.0, b.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// The centers of three boxes of 20 by 20 by 10 in a row, extruded by the steps 1, 3 and 5.
const BOXES: [f64; 3] = [-40.0, 0.0, 40.0];

fn three_boxes() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for x in BOXES {
        add_box(&mut part, (x - 10.0, -10.0), (x + 10.0, 10.0), "10");
    }
    part.msg("view:iso");
    part.msg("fit");
    assert_eq!(built(&part).bodies.len(), 3);
    part
}

const fn top(x: f64) -> [f64; 3] {
    [x + 3.0, 3.0, 10.0]
}

const fn front_edge(x: f64) -> [f64; 3] {
    [x, -10.0, 10.0]
}

/// Deletes the extrude of the middle box.
fn delete_middle(part: &mut WorkspaceHarness) {
    part.msg("row:3");
    part.msg("delete");
    // The question names the step using it.
    part.ui_key("Enter");
    let steps = data(part).steps().len();
    assert_eq!(built(part).bodies.len(), 2, "{steps} steps are left");
}

/// Opens the dialog of the last step.
fn edit_last(part: &mut WorkspaceHarness) {
    let steps = data(part).steps().len();
    part.msg(&format!("edit:{}", steps - 1));
}

/// Makes the step `add` from what `pick` picks on the first two boxes, deletes the second and
/// opens the step.
fn with_a_lost_pick(
    add: &[&str],
    pick: impl Fn(f64) -> [f64; 3],
    accept: &[&str],
) -> WorkspaceHarness {
    let mut part = three_boxes();
    for msg in add {
        part.msg(msg);
    }
    part.click_world(pick(BOXES[0]));
    part.click_world(pick(BOXES[1]));
    for msg in accept {
        part.msg(msg);
    }
    part.msg("accept");
    assert_eq!(held(&part), 2);
    assert_eq!(complaints(&part), [""; 0]);
    delete_middle(&mut part);
    assert_eq!(held(&part), 2, "the step keeps the lost pick");
    assert_eq!(complaints(&part).len(), 1, "{:?}", complaints(&part));
    edit_last(&mut part);
    part
}

/// Presses Pick again of `field`, clicks the third box and asserts that its pick took the lost
/// one's place.
fn assert_replaced(part: &mut WorkspaceHarness, field: &str, at: [f64; 3]) {
    let before = last(part);
    part.msg(&format!("pickagain:{field}"));
    part.click_world(at);
    assert_ne!(last(part), before, "the click picks");
    assert_eq!(
        held(part),
        2,
        "the new pick takes the place of the lost one"
    );
    part.msg("accept");
    assert_eq!(complaints(part), [""; 0]);
}

/// Removes the lost pick of `field`, then brings it back with Undo and removes it again.
fn assert_removed(part: &mut WorkspaceHarness, field: &str) {
    part.msg(&format!("removelost:{field}"));
    assert_eq!(held(part), 1);
    part.msg("undo");
    assert_eq!(held(part), 2, "Undo brings the lost pick back");
    part.msg("redo");
    assert_eq!(held(part), 1);
    part.msg("accept");
    assert_eq!(complaints(part), [""; 0]);
    part.msg("undo");
    assert_eq!(held(part), 2);
    assert_eq!(complaints(part).len(), 1);
}

fn lost_edge(kind: &str) -> WorkspaceHarness {
    with_a_lost_pick(&[kind, "value:2"], front_edge, &[])
}

#[test]
fn a_new_edge_takes_the_place_of_a_lost_one() {
    for kind in ["add:fillet", "add:chamfer"] {
        let mut part = lost_edge(kind);
        assert_replaced(&mut part, "edges", front_edge(BOXES[2]));
    }
}

#[test]
fn remove_drops_only_the_lost_edge() {
    for kind in ["add:fillet", "add:chamfer"] {
        assert_removed(&mut lost_edge(kind), "edges");
    }
}

#[test]
fn undo_after_a_replaced_edge_brings_the_lost_one_and_its_warning_back() {
    let mut part = lost_edge("add:fillet");
    let before = last(&part);
    let warned = status(&mut part);
    part.click_world(front_edge(BOXES[2]));
    assert_eq!(status(&mut part), [""; 0]);
    part.msg("undo");
    assert_eq!(last(&part), before);
    assert_eq!(status(&mut part), warned);
    // The next pick finds the lost one again.
    assert_replaced(&mut part, "edges", front_edge(BOXES[2]));
}

#[test]
fn a_second_new_edge_is_added_beside_the_first() {
    let mut part = lost_edge("add:fillet");
    part.click_world(front_edge(BOXES[2]));
    part.click_world([BOXES[2] + 10.0, 0.0, 10.0]);
    assert_eq!(held(&part), 3);
}

#[test]
fn unpicking_an_edge_leaves_the_lost_one() {
    let mut part = lost_edge("add:fillet");
    part.click_world(front_edge(BOXES[2]));
    part.msg("undo");
    part.click_world(front_edge(BOXES[0]));
    assert_eq!(held(&part), 1);
    part.msg("accept");
    assert_eq!(
        complaints(&part),
        ["The picked edges are no longer in the model. Pick the edges again."]
    );
}

#[test]
fn an_edge_on_a_suppressed_step_keeps_its_place() {
    let mut part = three_boxes();
    part.msg("add:fillet");
    part.msg("value:2");
    part.click_world(front_edge(BOXES[0]));
    part.click_world(front_edge(BOXES[1]));
    part.msg("accept");
    part.msg("suppress:3");
    edit_last(&mut part);
    part.click_world(front_edge(BOXES[2]));
    assert_eq!(held(&part), 3);
    part.msg("accept");
    part.msg("unsuppress:3");
    assert_eq!(complaints(&part), [""; 0]);
    let rounded = 3.0 * 20.0 * (4.0 - std::f64::consts::PI);
    let volume = built(&part).shape.volume();
    assert!((volume - (12000.0 - rounded)).abs() < 1e-3, "{volume}");
}

/// The open dialog of a fillet on the first two boxes, the second as tall as the parameter `tall`.
fn tall_middle_box_with_a_fillet() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:tall=10");
    for (x, height) in BOXES.into_iter().zip(["10", "tall", "10"]) {
        add_box(&mut part, (x - 10.0, -10.0), (x + 10.0, 10.0), height);
    }
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:fillet");
    part.msg("value:2");
    part.click_world(front_edge(BOXES[0]));
    part.click_world(front_edge(BOXES[1]));
    part.msg("accept");
    edit_last(&mut part);
    part
}

#[test]
fn a_click_before_the_mesh_of_the_changed_model_replaces_the_lost_edge_for_good() {
    let mut part = tall_middle_box_with_a_fillet();
    part.lag_meshes();
    part.msg("editparam:tall");
    part.msg("paramexpr:0");
    part.msg_then_click("paramcommit", front_edge(BOXES[2]));
    assert_eq!(held(&part), 2, "the click replaces the lost edge");
    part.click_world([BOXES[0] + 10.0, 0.0, 10.0]);
    assert_eq!(held(&part), 3, "the lost edge stays gone");
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}

#[test]
fn an_edge_a_parameter_takes_and_gives_back_under_the_open_dialog_stays_picked() {
    let mut part = tall_middle_box_with_a_fillet();
    set_parameter(&mut part, "tall", "0");
    assert_eq!(
        status(&mut part),
        ["warning: Edges: 1 of 2 picked edges was lost after an earlier step changed."]
    );
    assert_eq!(held(&part), 2);
    set_parameter(&mut part, "tall", "10");
    assert_eq!(status(&mut part), [""; 0]);
    part.click_world(front_edge(BOXES[2]));
    assert_eq!(held(&part), 3);
    part.click_world(front_edge(BOXES[1]));
    assert_eq!(held(&part), 2, "the view shows it as picked");
}

#[test]
fn a_new_open_face_takes_the_place_of_a_lost_one() {
    let shell = || with_a_lost_pick(&["add:shell", "value:1"], top, &[]);
    assert_replaced(&mut shell(), "faces", top(BOXES[2]));
    assert_removed(&mut shell(), "faces");
}

#[test]
fn a_new_extruded_face_takes_the_place_of_a_lost_one() {
    let extrude = || with_a_lost_pick(&["add:extrude", "value:5"], top, &[]);
    assert_replaced(&mut extrude(), "profiles", top(BOXES[2]));
    assert_removed(&mut extrude(), "profiles");
}

#[test]
fn a_new_patterned_body_takes_the_place_of_a_lost_one() {
    let pattern = || {
        with_a_lost_pick(
            &["add:pattern", "ptype:linear", "psource:bodies"],
            top,
            &["axis:y", "value:spacing=50"],
        )
    };
    assert_replaced(&mut pattern(), "bodies", top(BOXES[2]));
    assert_removed(&mut pattern(), "bodies");
}

#[test]
fn a_new_patterned_feature_takes_the_place_of_a_lost_one() {
    let pattern = || {
        with_a_lost_pick(
            &["add:pattern", "ptype:linear", "psource:features"],
            top,
            &["axis:y", "value:spacing=15"],
        )
    };
    assert_replaced(&mut pattern(), "features", top(BOXES[2]));
    assert_removed(&mut pattern(), "features");
}

#[test]
fn a_new_tool_body_takes_the_place_of_a_lost_one() {
    let mut part = three_boxes();
    add_box(&mut part, (-10.0, 30.0), (10.0, 50.0), "10");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:combine");
    part.msg("field:target");
    part.click_world(top(BOXES[0]));
    part.click_world(top(BOXES[1]));
    part.click_world(top(BOXES[2]));
    part.msg("accept");
    assert_eq!(held(&part), 2);
    part.msg("row:3");
    part.msg("delete");
    part.ui_key("Enter");
    let gone = "One of the other bodies is no longer in the model. Pick them again.";
    assert_eq!(complaints(&part), [gone]);
    edit_last(&mut part);
    part.msg("removelost:tools");
    assert_eq!(held(&part), 1);
    part.msg("undo");
    part.msg("field:tools");
    part.click_world([3.0, 43.0, 10.0]);
    assert_eq!(held(&part), 2);
    part.msg("accept");
    assert!(!complaints(&part).contains(&gone.to_string()));
}

#[test]
fn a_new_loft_section_takes_the_place_of_the_lost_one_in_the_order() {
    let mut part = WorkspaceHarness::part();
    let square = |part: &mut WorkspaceHarness, x: f64, half: f64| {
        part.msg("tool:rect");
        part.click_sketch(x - half, -half);
        part.click_sketch(x + half, half);
        part.msg("finish");
    };
    part.msg("add:sketch");
    part.msg("plane:xy");
    square(&mut part, 0.0, 20.0);
    for height in [10, 20] {
        part.msg("add:datum");
        part.msg("plane:xy");
        part.msg(&format!("value:{height}"));
        part.msg("accept");
    }
    for (datum, x, half) in [(1, 0.0, 12.0), (2, 0.0, 5.0), (1, 40.0, 10.0)] {
        part.msg(&format!("row:{datum}"));
        part.msg("add:sketch");
        square(&mut part, x, half);
    }
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:loft");
    part.click_world([-17.0, -17.0, 0.0]);
    part.click_world([10.0, -10.0, 10.0]);
    part.click_world([0.0, 0.0, 20.0]);
    part.msg("accept");
    let steps: Vec<_> = data(&part).steps().iter().map(|s| s.id).collect();
    let sections = |part: &WorkspaceHarness| match last(part) {
        ModelingOperation::Loft(l) => l.sections,
        other => panic!("a loft, not {other:?}"),
    };
    assert_eq!(sections(&part), [steps[0], steps[3], steps[4]]);
    part.msg("row:3");
    part.msg("delete");
    part.ui_key("Enter");
    edit_last(&mut part);
    part.msg("pickagain:sections");
    part.click_world([43.0, -3.0, 10.0]);
    assert_eq!(sections(&part), [steps[0], steps[5], steps[4]]);
}

#[test]
fn a_new_path_curve_takes_the_place_of_a_lost_one() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    draw(&mut part, [(0.0, 0.0), (30.0, 0.0), (60.0, 0.0)]);
    part.msg("finish");
    part.msg("add:sketch");
    part.msg("plane:yz");
    part.msg("tool:rect");
    part.click_sketch(-5.0, -5.0);
    part.click_sketch(5.0, 5.0);
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:sweep");
    part.msg("chain");
    part.msg("field:path");
    part.click_world([15.0, 0.0, 0.0]);
    part.click_world([45.0, 0.0, 0.0]);
    part.msg("accept");
    assert_eq!((held(&part), complaints(&part)), (2, vec![]));
    part.msg("edit:0");
    part.click_sketch(48.0, 0.0);
    part.ui_key("Delete");
    draw(&mut part, [(30.0, 0.0), (60.0, 0.0)]);
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    assert_eq!(complaints(&part).len(), 1);
    edit_last(&mut part);
    part.msg("field:path");
    part.click_world([45.0, 0.0, 0.0]);
    assert_eq!(held(&part), 2);
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}

#[test]
fn remove_drops_the_lost_points_of_a_hole() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (-30.0, -20.0), (30.0, 20.0), "10");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:point");
    part.click_sketch(-15.0, 0.0);
    part.click_sketch(15.0, 0.0);
    part.msg("finish");
    part.msg("view:bottom");
    part.msg("fit");
    part.msg("add:hole");
    part.msg("clear:centers");
    part.click_world([-15.0, 0.0, 0.0]);
    part.click_world([15.0, 0.0, 0.0]);
    part.msg("accept");
    assert_eq!(held(&part), 2);
    part.msg("edit:2");
    part.click_sketch(15.0, 0.0);
    part.ui_key("Delete");
    part.msg("finish");
    let lost = "1 hole lost its sketch point.";
    assert!(complaints(&part).contains(&lost.to_string()));
    edit_last(&mut part);
    part.msg("removelost:centers");
    assert_eq!(held(&part), 1);
    part.msg("undo");
    assert_eq!(held(&part), 2);
    part.msg("redo");
    part.msg("accept");
    assert!(!complaints(&part).contains(&lost.to_string()));
}

/// The buttons beside the line of the lost edge.
fn buttons(part: &mut WorkspaceHarness) -> [bool; 2] {
    ["Pick again", "Remove"].map(|label| part.ui_text(label).is_some())
}

#[test]
fn pick_again_and_remove_stand_beside_the_warning_until_nothing_is_lost() {
    let mut part = lost_edge("add:fillet");
    assert_eq!(buttons(&mut part), [true; 2], "while the field picks");
    let again = part.ui_text("Pick again").expect("the button shows");
    part.ui_click(again.center());
    part.click_world([BOXES[0] + 10.0, 0.0, 10.0]);
    assert_eq!(held(&part), 2, "Pick again keeps the field picking");
    assert_eq!(buttons(&mut part), [false; 2]);
    part.msg("undo");
    part.msg("field:edges");
    assert_eq!(buttons(&mut part), [true; 2], "while no field picks");
    let remove = part.ui_text("Remove").expect("the button shows");
    part.ui_click(remove.center());
    assert_eq!(held(&part), 1);
    assert_eq!(buttons(&mut part), [false; 2]);
}

#[test]
fn a_step_with_only_lost_picks_offers_no_remove() {
    let mut part = lost_edge("add:fillet");
    part.click_world(front_edge(BOXES[0]));
    assert_eq!(held(&part), 1);
    assert_eq!(buttons(&mut part), [true, false]);
}

#[test]
fn a_pick_found_again_by_its_place_stays_when_a_parameter_changes() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    let corners = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 20.0),
        (0.0, 20.0),
        (0.0, 0.0),
    ];
    draw(&mut part, corners);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:fillet");
    part.msg("value:2");
    part.click_world([20.0, 0.0, 10.0]);
    part.click_world([40.0, 10.0, 10.0]);
    part.msg("accept");
    part.msg("edit:0");
    part.click_sketch(20.0, 0.0);
    part.ui_key("Delete");
    draw(&mut part, [(0.0, 0.0), (40.0, 0.0)]);
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    let repaired = "A pick was repaired from its position, check it.";
    assert_eq!(complaints(&part), [repaired]);
    edit_last(&mut part);
    let before = last(&part);
    part.msg("addparam:width=5");
    assert_eq!(last(&part), before, "after a parameter was added");
    part.click_world([0.0, 0.0, 5.0]);
    part.msg("undo");
    assert_eq!(last(&part), before, "after Undo");
}

/// An Extrude of two regions of one sketch.
fn two_regions() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    for x in [-20.0, 20.0] {
        part.msg("tool:rect");
        part.click_sketch(x - 10.0, -10.0);
        part.click_sketch(x + 10.0, 10.0);
    }
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:extrude");
    part.msg("clear:profiles");
    part.click_world([-20.0, 0.0, 0.0]);
    part.click_world([20.0, 0.0, 0.0]);
    part.msg("accept");
    assert_eq!((regions(&part), complaints(&part)), (2, vec![]));
    part
}

/// The open dialog of an Extrude of two regions, the second gone from its sketch.
fn lost_region() -> WorkspaceHarness {
    let mut part = two_regions();
    part.msg("edit:0");
    part.click_sketch(30.0, 3.0);
    part.ui_key("Delete");
    part.msg("finish");
    assert_eq!(complaints(&part).len(), 1);
    edit_last(&mut part);
    part
}

fn regions(part: &WorkspaceHarness) -> usize {
    match last(part) {
        ModelingOperation::Extrude(Extrude {
            regions: RegionSelection::Regions(regions),
            ..
        }) => regions.len(),
        other => panic!("an extrude of regions, not {other:?}"),
    }
}

#[test]
fn a_lost_region_offers_remove_and_no_pick_again() {
    let mut part = lost_region();
    assert_eq!(buttons(&mut part), [false, true], "while the field picks");
    part.msg("field:profiles");
    assert_eq!(buttons(&mut part), [false, true], "while no field picks");
    part.msg("removelost:profiles");
    assert_eq!(regions(&part), 1);
    part.msg("undo");
    assert_eq!(regions(&part), 2);
    part.msg("redo");
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}

/// Sketches the lines through `through` on `plane`.
fn add_lines(part: &mut WorkspaceHarness, plane: &str, through: &[At]) {
    part.msg("add:sketch");
    part.msg(plane);
    draw(part, through.iter().copied());
    part.msg("finish");
}

/// Deletes the curve at `at` in the sketch `step` and draws lines through `through` instead.
fn redraw(part: &mut WorkspaceHarness, step: usize, at: At, through: &[At]) {
    part.msg(&format!("edit:{step}"));
    part.click_sketch(at.0, at.1);
    part.ui_key("Delete");
    draw(part, through.iter().copied());
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
}

#[test]
fn a_new_guide_rail_curve_takes_the_place_of_a_lost_one() {
    let mut part = WorkspaceHarness::part();
    add_lines(&mut part, "plane:xy", &[(0.0, 0.0), (60.0, 0.0)]);
    let rail = [(0.0, 15.0), (30.0, 15.0), (60.0, 15.0)];
    add_lines(&mut part, "plane:xy", &rail);
    part.msg("add:sketch");
    part.msg("plane:yz");
    part.msg("tool:rect");
    part.click_sketch(-5.0, -5.0);
    part.click_sketch(5.0, 5.0);
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:sweep");
    part.msg("chain");
    part.msg("field:path");
    part.click_world([20.0, 0.0, 0.0]);
    part.msg("sweeptype:guide");
    part.click_world([15.0, 15.0, 0.0]);
    part.click_world([45.0, 15.0, 0.0]);
    part.msg("accept");
    let curves = |part: &WorkspaceHarness| match last(part) {
        ModelingOperation::Sweep(s) => s.guide.expect("the sweep has a guide rail").rail.curves,
        other => panic!("a sweep, not {other:?}"),
    };
    let before = curves(&part);
    assert_eq!((before.len(), complaints(&part)), (2, vec![]));
    redraw(&mut part, 1, (48.0, 15.0), &rail[1..]);
    assert_eq!(complaints(&part).len(), 1);
    edit_last(&mut part);
    part.msg("removelost:guide");
    assert_eq!(curves(&part), before[..1]);
    part.msg("undo");
    assert_eq!(curves(&part), before);
    part.msg("pickagain:guide");
    part.click_world([45.0, 15.0, 0.0]);
    let now = curves(&part);
    assert_eq!((now.len(), now[0]), (2, before[0]));
    assert_ne!(now[1], before[1]);
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}

#[test]
fn a_new_centerline_curve_replaces_the_chain_with_the_lost_one() {
    let mut part = WorkspaceHarness::part();
    let square = |part: &mut WorkspaceHarness, half: f64| {
        part.msg("tool:rect");
        part.click_sketch(-half, -half);
        part.click_sketch(half, half);
        part.msg("finish");
    };
    part.msg("add:sketch");
    part.msg("plane:xy");
    square(&mut part, 20.0);
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg("value:20");
    part.msg("accept");
    part.msg("row:1");
    part.msg("add:sketch");
    square(&mut part, 10.0);
    let line = [(0.0, 0.0), (0.0, 10.0), (0.0, 20.0)];
    add_lines(&mut part, "plane:xz", &line);
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:loft");
    part.click_world([-17.0, -17.0, 0.0]);
    part.click_world([8.0, 8.0, 20.0]);
    part.msg("field:centerline");
    part.click_world([0.0, 0.0, 5.0]);
    part.msg("accept");
    let curves = |part: &WorkspaceHarness| match last(part) {
        ModelingOperation::Loft(l) => l.centerline.curves,
        other => panic!("a loft, not {other:?}"),
    };
    let before = curves(&part);
    assert_eq!((before.len(), complaints(&part)), (2, vec![]));
    redraw(&mut part, 3, (0.0, 17.0), &line[1..]);
    assert_eq!(complaints(&part).len(), 1);
    edit_last(&mut part);
    part.msg("removelost:centerline");
    assert_eq!(curves(&part), before[..1]);
    part.msg("undo");
    assert_eq!(curves(&part), before);
    part.msg("pickagain:centerline");
    part.click_world([0.0, 0.0, 16.0]);
    let now = curves(&part);
    assert_eq!(now.len(), 2, "the whole chain");
    assert!(now.contains(&before[0]) && !now.contains(&before[1]));
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}

#[test]
fn a_new_reference_edge_of_a_hole_replaces_the_lost_one() {
    let mut part = three_boxes();
    let side_edge = |x: f64| [x + 10.0, 0.0, 10.0];
    part.msg("add:hole");
    part.click_world(top(BOXES[0]));
    part.msg("field:references");
    part.click_world(front_edge(BOXES[0]));
    part.click_world(side_edge(BOXES[1]));
    part.msg("accept");
    let references = |part: &WorkspaceHarness| match last(part) {
        ModelingOperation::Hole(h) => h.references,
        other => panic!("a hole, not {other:?}"),
    };
    let before = references(&part);
    assert_eq!((before.len(), complaints(&part)), (2, vec![]));
    delete_middle(&mut part);
    assert_eq!(complaints(&part).len(), 1);
    edit_last(&mut part);
    part.msg("removelost:references");
    assert_eq!(references(&part), before[..1]);
    assert_eq!(status(&mut part), [""; 0]);
    part.msg("undo");
    assert_eq!(references(&part), before);
    part.msg("pickagain:references");
    part.click_world(side_edge(BOXES[2]));
    let now = references(&part);
    assert_eq!(now.len(), 2);
    assert_eq!(
        now[0], before[0],
        "the edge that is left keeps its distance"
    );
    assert_ne!(now[1].edge, before[1].edge);
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}

/// Sets the parameter `name` of the part.
fn set_parameter(part: &mut WorkspaceHarness, name: &str, value: &str) {
    part.msg(&format!("editparam:{name}"));
    part.msg(&format!("paramexpr:{value}"));
    part.msg("paramcommit");
}

/// Two boxes 10 high, each with a pocket in its top, the first as deep as the parameter `deep`.
fn two_pockets(deep: &str) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg(&format!("addparam:deep={deep}"));
    for x in POCKETS {
        add_box(&mut part, (x - 20.0, -20.0), (x + 20.0, 20.0), "10");
    }
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg("value:10");
    part.msg("accept");
    for (x, depth) in POCKETS.into_iter().zip(["-deep", "-3"]) {
        part.msg("row:4");
        part.msg("add:sketch");
        part.msg("tool:rect");
        part.click_sketch(x - 10.0, -10.0);
        part.click_sketch(x + 10.0, 10.0);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg("emode:subtract");
        part.msg(&format!("value:{depth}"));
        part.msg("accept");
    }
    part.msg("view:iso");
    part.msg("fit");
    let built = built(&part);
    assert_eq!((built.errors.len(), built.bodies.len()), (0, 2));
    part
}

/// The centers of the boxes with the pockets.
const POCKETS: [f64; 2] = [-30.0, 30.0];

const fn floor(x: f64) -> [f64; 3] {
    [x, 0.0, 7.0]
}

/// Opens a new Pattern of `source` along y, clear of both boxes, with the pick at `at`.
fn pattern(part: &mut WorkspaceHarness, source: &str, at: [f64; 3]) {
    part.msg("add:pattern");
    part.msg("ptype:linear");
    part.msg(&format!("psource:{source}"));
    part.msg("axis:y");
    part.msg("value:spacing=60");
    part.msg(&format!("field:{source}"));
    part.click_world(at);
    assert_eq!(held(part), 1);
}

#[test]
fn a_patterned_pocket_picked_by_its_floor_stays_once_it_cuts_through() {
    let mut part = two_pockets("3");
    pattern(&mut part, "features", floor(POCKETS[0]));
    let before = last(&part);
    set_parameter(&mut part, "deep", "15");
    assert_eq!(last(&part), before);
    part.click_world(floor(POCKETS[1]));
    assert_eq!(held(&part), 2, "the pocket is added to the first");
    part.msg("undo");
    assert_eq!(last(&part), before);
}

#[test]
fn a_picked_body_stays_when_it_gets_another_face() {
    let mut part = two_pockets("15");
    pattern(&mut part, "bodies", [POCKETS[0] - 15.0, 15.0, 10.0]);
    let before = last(&part);
    set_parameter(&mut part, "deep", "3");
    assert_eq!(last(&part), before);
    part.click_world([POCKETS[1] + 15.0, 15.0, 10.0]);
    assert_eq!(held(&part), 2, "the body is added to the first");
    part.click_world(floor(POCKETS[0]));
    assert_eq!(held(&part), 1, "the new face shows the body as picked");
}

#[test]
fn a_region_another_person_deletes_under_the_open_dialog_stays_until_it_is_removed() {
    let mut part = two_regions();
    edit_last(&mut part);
    part.msg("pickagain:profiles");
    let sketch = data(&part).steps()[0].clone();
    let ModelingOperation::Sketch(squares) = &sketch.operation else {
        panic!("a sketch, not {:?}", sketch.operation);
    };
    let (id, _) = *squares.entities.iter().last().expect("two squares");
    part.change_part(ModelingTransaction::Edit {
        step_id: sketch.id,
        change: ModelingChange::Sketch(SketchChange::DeleteEntity { id }),
    });
    // A changed parameter checks the picks of the open dialog.
    part.msg("addparam:other=5");
    assert_eq!(regions(&part), 2);
    assert_eq!(buttons(&mut part), [false, true]);
    part.msg("removelost:profiles");
    assert_eq!(regions(&part), 1);
}

#[test]
fn the_first_suggestion_repairs_the_failed_step() {
    let mut part = three_boxes();
    part.msg("add:fillet");
    part.msg("value:2");
    part.click_world(front_edge(BOXES[1]));
    part.msg("accept");
    delete_middle(&mut part);
    part.msg("fit");
    assert_eq!(built(&part).errors.len(), 1);
    let last = data(&part).steps().len() - 1;
    part.msg(&format!("row:{last}"));
    let bar = part
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .unwrap();
    assert!(bar.contains(r#"["Pick again", "Edit""#), "{bar}");
    part.msg("suggest:1");
    part.click_world(front_edge(BOXES[2]));
    assert_eq!(held(&part), 1);
    part.msg("accept");
    assert_eq!(complaints(&part), [""; 0]);
}
