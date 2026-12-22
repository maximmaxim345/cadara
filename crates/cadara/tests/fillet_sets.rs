//! The Fillet dialog with several sets of edges, each with its own radius, driven through the
//! debug driver's messages, clicks in the view and the widgets of the page.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::expression::Expression;
use modeling_module::number::{Input, Number};
use modeling_module::operation::fillet::Fillet;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

/// Points on the top edges of [`block`], away from their middles, where the handle sits.
const FRONT: [f64; 3] = [20.0, 0.0, 20.0];
const RIGHT: [f64; 3] = [60.0, 25.0, 20.0];
const BACK: [f64; 3] = [20.0, 40.0, 20.0];

/// A Part with a 60 x 40 x 20 mm block and the parameter r at 2 mm.
fn block() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 40.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("addparam:r=2");
    part.msg("view:top");
    part.msg("fit");
    part
}

/// The block with a Fillet dialog of two sets: the front edge at 3 mm and the right one at 5 mm.
fn two_sets() -> WorkspaceHarness {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("value:3");
    part.msg("addradius");
    part.click_world(RIGHT);
    part.msg("value:set_2_radius=5");
    part
}

fn step(part: &WorkspaceHarness) -> Step {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref().map(|d| d.item.clone());
    draft.unwrap_or_else(|| {
        let steps = data.persistent.steps();
        steps.last().expect("the part has steps").clone()
    })
}

fn fillet(part: &WorkspaceHarness) -> Fillet {
    match step(part).operation {
        ModelingOperation::Fillet(fillet) => fillet,
        other => panic!("expected a fillet, got {other:?}"),
    }
}

/// The radius and the number of edges of every set.
fn sets(part: &WorkspaceHarness) -> Vec<(f64, usize)> {
    let fillet = fillet(part);
    std::iter::once(fillet.radius)
        .chain(fillet.more_sets.iter().map(|s| s.radius))
        .enumerate()
        .map(|(place, radius)| {
            let edges = fillet.edges_of_set(place).expect("the sets hold edges");
            (radius, edges.len())
        })
        .collect()
}

/// The `dump` line starting with `start`.
fn dump_line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {:#?}", part.dump()))
}

fn blocked(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump accept:")
}

/// The value of the handle in the view.
fn handle(part: &WorkspaceHarness) -> String {
    let line = dump_line(part, "debug dump value handle:");
    let rest = &line[line.find("Radius=").expect("the handle shows a radius") + 7..];
    rest.split(' ').next().unwrap_or_default().to_owned()
}

fn click_text(part: &mut WorkspaceHarness, text: &str) {
    let bounds = part
        .ui_text(text)
        .unwrap_or_else(|| panic!("the page shows {text}"));
    part.ui_click(bounds.center());
}

#[test]
fn a_fillet_with_one_radius_shows_no_sets() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    assert_eq!(part.ui_text("Set 1"), None);
    assert!(part.ui_text("Add another radius").is_some());
}

#[test]
fn another_radius_takes_the_next_edges_and_starts_at_the_radius_before() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("value:3");
    click_text(&mut part, "Add another radius");
    part.click_world(RIGHT);
    assert_eq!(sets(&part), [(3.0, 1), (3.0, 1)]);
    assert!(part.ui_text("Set 2").is_some());
}

#[test]
fn a_fillet_waiting_for_the_edges_of_a_set_adds_no_other() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("addradius");
    part.msg("addradius");
    assert_eq!(fillet(&part).more_sets.len(), 1);
}

#[test]
fn accept_waits_for_the_edges_of_every_set() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("addradius");
    assert!(blocked(&part).contains("Pick the edges of set 2, or remove the set."));
    part.click_world(RIGHT);
    assert!(blocked(&part).ends_with("blocked=None"));
}

#[test]
fn an_accepted_fillet_keeps_its_sets() {
    let mut part = two_sets();
    part.msg("accept");
    assert_eq!(sets(&part), [(3.0, 1), (5.0, 1)]);
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    assert_eq!(model.errors, []);
}

#[test]
fn an_edge_picked_into_another_set_leaves_the_one_it_was_in() {
    let mut part = two_sets();
    part.msg("field:set1");
    part.click_world(BACK);
    part.msg("field:set2");
    part.click_world(FRONT);
    assert_eq!(sets(&part), [(3.0, 1), (5.0, 2)]);
}

#[test]
fn an_edge_picked_into_another_set_takes_its_chain_along() {
    let mut part = block();
    part.msg("add:fillet");
    part.msg("view:iso");
    part.msg("fit");
    part.click_world([60.0, 0.0, 8.0]);
    part.msg("value:4");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("addradius");
    // The rounded corner makes the front and right edges one chain.
    part.click_world(RIGHT);
    assert_eq!(sets(&part).iter().map(|s| s.1).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn a_second_click_on_an_edge_takes_it_out_of_its_set() {
    let mut part = two_sets();
    part.click_world(BACK);
    assert_eq!(sets(&part)[1].1, 2);
    part.click_world(BACK);
    assert_eq!(sets(&part), [(3.0, 1), (5.0, 1)]);
}

#[test]
fn the_handle_shows_the_radius_of_the_set_that_picks() {
    let mut part = two_sets();
    part.msg("accept");
    part.msg("edit:2");
    assert_eq!(handle(&part), "3");
    part.msg("field:set2");
    assert_eq!(handle(&part), "5");
}

#[test]
fn picking_into_another_set_ends_typing_into_the_radius_of_the_last() {
    let mut part = two_sets();
    assert_eq!(handle(&part), "5");
    part.msg("field:set1");
    assert_eq!(handle(&part), "3");
    assert_eq!(sets(&part), [(3.0, 1), (5.0, 1)]);
}

#[test]
fn a_set_without_edges_shows_no_handle() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("addradius");
    assert!(
        !part
            .dump()
            .iter()
            .any(|line| line.starts_with("debug dump value handle: Step")),
        "{:#?}",
        part.dump()
    );
}

#[test]
fn focusing_a_radius_picks_into_its_set() {
    let mut part = two_sets();
    let fields = part.ui_fields();
    let texts = part.ui_field_texts();
    let first = texts
        .iter()
        .position(|text| text == "3")
        .expect("the dialog shows the first radius");
    part.ui_click(fields[first].center());
    part.click_world(BACK);
    assert_eq!(sets(&part), [(3.0, 2), (5.0, 1)]);
}

#[test]
fn removing_the_first_set_puts_the_second_in_its_place_with_its_expression() {
    let mut part = two_sets();
    part.msg("value:set_2_radius=r * 2");
    part.msg("removeradius:1");
    let step = step(&part);
    let typed: Vec<(Input, &str)> = step
        .expressions
        .iter()
        .map(|(input, e): &(Input, Expression)| (*input, e.text.as_str()))
        .collect();
    assert_eq!(typed, [(Input::Number(Number::Radius), "r * 2")]);
    assert_eq!(fillet(&part).more_sets, []);
    assert_eq!(
        dump_line(&part, "debug dump numbers:"),
        "debug dump numbers: Radius=\"r * 2\""
    );
}

#[test]
fn one_undo_brings_a_removed_set_back_with_its_expression() {
    let mut part = two_sets();
    part.msg("value:set_2_radius=r * 2");
    let before = step(&part);
    part.msg("removeradius:1");
    part.msg("undo");
    assert_eq!(step(&part), before);
}

#[test]
fn undoing_another_radius_picks_into_the_first_set_again() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("addradius");
    part.msg("undo");
    assert_eq!(fillet(&part).more_sets, []);
    part.click_world(BACK);
    assert_eq!(sets(&part).iter().map(|s| s.1).collect::<Vec<_>>(), [2]);
}

#[test]
fn a_fillet_with_several_radii_stays_a_fillet() {
    let mut part = two_sets();
    let before = step(&part);
    part.msg("edgekind:chamfer");
    assert_eq!(step(&part), before);
}

#[test]
fn a_set_too_large_for_its_edge_is_named_and_picks_again() {
    let mut part = two_sets();
    part.msg("value:set_2_radius=50");
    part.msg("field:set1");
    let status = dump_line(&part, "debug dump status:");
    assert!(
        status
            .contains("Edges: In set 2, the fillet is larger than the face beside Edge 1 allows."),
        "{status}"
    );
    click_text(&mut part, "Pick again");
    part.click_world(BACK);
    assert_eq!(sets(&part).iter().map(|s| s.1).collect::<Vec<_>>(), [1, 2]);
}
