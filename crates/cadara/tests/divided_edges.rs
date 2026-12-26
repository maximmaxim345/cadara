//! A Fillet whose picked edge a cut divides once the cut's row is above the Fillet's.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::operation::fillet::FilletTarget;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::{NameTag, TopoRef};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::overlays::{EdgeLook, Highlights, OverlayContent, OverlayInput};
use occara::shape::Shape;
use std::f64::consts::FRAC_PI_4;
use std::sync::Arc;

/// What a radius of 3 mm takes off 1 mm of a right-angled edge.
const PER_MM: f64 = 9.0 * (1.0 - FRAC_PI_4);
const FILLET_ROW: &str = "Fillet 1";

fn rectangle(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
}

/// A box 40 x 25 x 10 with its front top edge rounded, and below that Fillet a cut across the
/// middle of the edge that ends at `depth`, moved above the Fillet by dragging the Fillet's row.
fn divided(depth: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part, (0.0, 0.0), (40.0, 25.0));
    part.msg("value:10");
    part.msg("accept");
    part.msg("fit");
    part.msg("add:fillet");
    part.click_world([20.0, 0.0, 10.0]);
    part.msg("value:3");
    part.msg("accept");
    rectangle(&mut part, (15.0, -5.0), (25.0, depth));
    part.msg("emode:subtract");
    part.msg("value:20");
    part.msg("accept");
    part.msg("escape");
    part.show_side_panels();
    let fillet = part.ui_text(FILLET_ROW).expect("the Fillet's row");
    let cut = part.ui_text("Extrude 2").expect("the cut's row");
    part.ui_drag(
        Point::new(fillet.x + 10.0, fillet.center_y()),
        Point::new(cut.x + 10.0, cut.y + cut.height + 8.0),
    );
    let data = saved(&part);
    let last = data.steps().last().expect("steps").name.clone();
    assert_eq!(last, FILLET_ROW, "the Fillet is the last step");
    part
}

fn saved(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data());
    data.expect("the part is open").persistent.clone()
}

/// The part as the Fillet finds it.
fn before_the_fillet(part: &WorkspaceHarness) -> BuiltModel {
    let data = saved(part);
    let steps = data.steps();
    data.build_until(Rollback::After(steps[steps.len() - 2].id))
}

fn volume(built: &BuiltModel) -> f64 {
    built.bodies.iter().map(|b| b.shape.volume()).sum()
}

/// How many mm of the edge are rounded, and the warnings and errors of the part.
fn rounded(part: &WorkspaceHarness) -> (f64, Vec<String>) {
    let built = saved(part).build();
    let errors = built.errors.iter().map(ToString::to_string);
    let notes = errors.chain(built.warnings.iter().map(|w| w.message.clone()));
    let taken = volume(&before_the_fillet(part)) - volume(&built);
    ((taken / PER_MM * 10.0).round() / 10.0, notes.collect())
}

/// The middles in x of the edges drawn as picked.
fn lit(part: &WorkspaceHarness) -> Vec<f64> {
    let built = SharedModel(Arc::new(before_the_fillet(part)), true);
    let mesh = MeshCache::default().mesh(&built);
    let content = OverlayContent {
        state: (*part.view_state()).clone(),
        mesh: Arc::clone(&mesh),
        before_draft: Some(Arc::clone(&mesh)),
        sketch: Arc::default(),
        images: Default::default(),
        others: Default::default(),
    };
    let input = OverlayInput {
        view: &content.state.view.camera.view(),
        clip: &scene::Clip::default(),
        materials: &[],
        content: &content,
    };
    let mut middles: Vec<f64> = (Highlights::of(&input).edges.into_iter())
        .filter(|(_, look)| *look == EdgeLook::Selected)
        .map(|(index, _)| mesh.edges[index].fingerprint.centroid[0])
        .map(|x| (x * 100.0).round() / 100.0)
        .collect();
    middles.sort_by(f64::total_cmp);
    middles
}

fn stored_picks(part: &WorkspaceHarness) -> Vec<TopoRef> {
    let data = saved(part);
    let last = data.steps().last().expect("steps");
    let ModelingOperation::Fillet(fillet) = &last.operation else {
        panic!("the Fillet is last");
    };
    let FilletTarget::Edges(edges) = &fillet.target else {
        panic!("the Fillet takes edges");
    };
    edges.clone()
}

/// The front top edge left and right of the cut.
const LEFT: [f64; 3] = [7.5, 0.0, 10.0];
const RIGHT: [f64; 3] = [32.5, 0.0, 10.0];

#[test]
fn both_halves_of_a_divided_edge_are_rounded_and_lit() {
    let mut part = divided(12.0);
    assert_eq!(rounded(&part), (30.0, vec![]));
    part.msg("edit:4");
    assert_eq!(lit(&part), [LEFT[0], RIGHT[0]], "while the field picks");
    part.msg("escape");
    assert!(part.has_dialog(), "one Esc leaves the dialog open");
    assert_eq!(lit(&part), [LEFT[0], RIGHT[0]], "with the field idle");
}

#[test]
fn a_click_on_one_half_takes_only_it_away_and_another_brings_it_back() {
    let mut part = divided(12.0);
    part.msg("edit:4");
    part.click_world(LEFT);
    assert_eq!(lit(&part), [RIGHT[0]]);
    part.msg("accept");
    assert_eq!(rounded(&part), (15.0, vec![]));
    assert_eq!(stored_picks(&part).len(), 1);
    part.msg("escape");
    part.msg("edit:4");
    part.click_world(LEFT);
    assert_eq!(lit(&part), [LEFT[0], RIGHT[0]]);
    part.msg("accept");
    assert_eq!(rounded(&part), (30.0, vec![]));
    assert_eq!(stored_picks(&part).len(), 2);
}

#[test]
fn a_face_click_takes_away_only_the_pieces_of_its_face() {
    const LEFT_FRONT: [f64; 3] = [7.5, 0.0, 5.0];
    let mut part = divided(12.0);
    part.msg("edit:4");
    part.click_world(LEFT_FRONT);
    assert!(
        lit(&part).len() > 2,
        "the other edges of the face are added"
    );
    part.click_world(LEFT_FRONT);
    assert_eq!(lit(&part), [RIGHT[0]]);
}

/// The pieces another step rounds stay with it when the Fillet comes back above that step.
#[test]
fn pieces_a_later_step_rounds_are_not_lit() {
    let mut part = divided(12.0);
    part.msg("suppress:4");
    part.msg("add:fillet");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.msg("value:2");
    part.msg("accept");
    part.msg("unsuppress:4");
    let built = saved(&part).build();
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    let faces = built.shape.faces();
    let names = faces.filter_map(|face| built.names.name_of(&Shape::from_face(&face)));
    let round = names.filter(|name| name.tag == NameTag::FilletFace).count();
    assert_eq!(round, 2, "both halves are round");
    part.msg("edit:4");
    assert_eq!(lit(&part), [0.0; 0], "the pick has no edge left");
}

/// A cut through the whole body leaves two bodies, of which the pick finds one.
#[test]
fn a_warning_names_the_missing_half_until_it_is_picked_or_left_out() {
    let warning = "A picked edge was cut into pieces and not all of them are rounded, check it.";
    let mut picked = divided(30.0);
    assert_eq!(rounded(&picked), (15.0, vec![warning.to_owned()]));
    picked.msg("edit:4");
    let [one] = lit(&picked)[..] else {
        panic!("only the rounded half is lit: {:?}", lit(&picked));
    };
    let other = if one < 20.0 { RIGHT } else { LEFT };
    picked.click_world(other);
    assert_eq!(lit(&picked), [LEFT[0], RIGHT[0]]);
    picked.msg("accept");
    assert_eq!(rounded(&picked), (30.0, vec![]));

    let mut kept = divided(30.0);
    kept.msg("edit:4");
    kept.msg("looksright");
    kept.msg("accept");
    assert_eq!(rounded(&kept), (15.0, vec![]));
    kept.msg("undo");
    assert_eq!(rounded(&kept), (15.0, vec![warning.to_owned()]));
}
