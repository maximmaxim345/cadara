//! What the view highlights for the Parts rows the pointer rests on or that are selected,
//! driven through the widgets and the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::sketch::Plane;
use modeling_workspace::viewport::pick_list::PickCandidate;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::{PickRole, StepPicks};

/// A part with a sketch of each rectangle between the corners of `rectangles`, each extruded
/// 10 mm, with its side panels laid out.
fn extruded(rectangles: &[([f64; 2], [f64; 2])]) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for (from, to) in rectangles {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(from[0], from[1]);
        part.click_sketch(to[0], to[1]);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg("value:10");
        part.msg("accept");
    }
    part.show_side_panels();
    part
}

/// The body of the `n`-th part of the Parts panel.
fn part_body(part: &WorkspaceHarness, n: usize) -> BodyId {
    let PartId::Body(body) = part.view_state().outbox.parts[n].0.clone();
    body
}

fn row(part: &mut WorkspaceHarness, name: &str) -> Point {
    part.ui_text(name)
        .unwrap_or_else(|| panic!("the Parts panel shows {name}"))
        .center()
}

fn selected(part: &WorkspaceHarness) -> Option<BodyId> {
    part.view_state().inbox.selected_body.clone()
}

fn hovered(part: &WorkspaceHarness) -> Option<BodyId> {
    part.view_state().inbox.hovered_body.clone()
}

/// How many faces the view itself has selected.
fn view_picks(part: &WorkspaceHarness) -> usize {
    part.view_state().view.selected.iter().count()
}

/// Ground beside the 40 x 25 mm plate on the origin.
const GROUND: [f64; 3] = [70.0, -30.0, 0.0];
/// The middle of the plate's top face.
const TOP: [f64; 3] = [20.0, 12.5, 10.0];

#[test]
fn a_hovered_part_row_tints_its_body_and_a_selected_one_selects_it() {
    let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0])]);
    let body = Some(part_body(&part, 0));
    let part_row = row(&mut part, "Part 1");
    let away = Point::new(900.0, 600.0);
    assert!(selected(&part).is_none() && hovered(&part).is_none());

    let model = part.view_state().view.model.clone();
    part.ui_move(part_row);
    assert_eq!(hovered(&part), body, "the hovered row");
    assert!(selected(&part).is_none());
    assert!(
        part.view_state().view.model == model,
        "hovering keeps the model it showed"
    );
    part.ui_move(away);
    assert!(hovered(&part).is_none(), "no row under the pointer");

    part.ui_click(part_row);
    part.ui_move(away);
    assert_eq!(selected(&part), body, "the selected row");
    part.ui_key("Escape");
    assert!(selected(&part).is_none(), "Esc clears it");

    // A second click on the row would be a double click, which renames.
    part.msg("part:0");
    assert_eq!(selected(&part), body);
    part.click_world(GROUND);
    assert!(
        selected(&part).is_none(),
        "a click on empty ground clears it"
    );

    part.msg("part:0");
    part.msg("add:fillet");
    assert!(
        selected(&part).is_none(),
        "an open dialog shows its own picks"
    );
}

#[test]
fn the_body_entry_of_the_pick_list_selects_the_part_in_the_view() {
    let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0])]);
    let body = Some(part_body(&part, 0));
    let top = part.on_screen(TOP);
    part.move_to(top);
    part.msg("picklist");
    let entry = (part.view_state().tools.pick_list.as_ref())
        .expect("the pick list opened")
        .candidates
        .iter()
        .position(|c| matches!(c, PickCandidate::Body(_)))
        .expect("the list has the body");
    part.msg(&format!("pickchoose:{entry}"));
    assert_eq!(selected(&part), body);
}

#[test]
fn of_two_parts_only_the_selected_one_highlights() {
    let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0]), ([60.0, 0.0], [80.0, 25.0])]);
    let second = Some(part_body(&part, 1));
    let second_row = row(&mut part, "Part 2");
    part.ui_click(second_row);
    assert_eq!(selected(&part), second);
}

#[test]
fn a_hovered_part_row_a_dialog_took_away_leaves_no_highlight_behind() {
    let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0])]);
    let part_row = row(&mut part, "Part 1");
    part.ui_move(part_row);
    assert!(hovered(&part).is_some());
    // On a phone the dialog closes the drawer under the resting pointer, so the row never
    // hears the pointer leave.
    part.msg("add:fillet");
    part.msg("cancel");
    assert!(hovered(&part).is_none());
}

#[test]
fn a_part_that_goes_and_comes_back_under_the_pointer_stays_unhighlighted() {
    let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0]), ([60.0, 0.0], [90.0, 25.0])]);
    let second_row = row(&mut part, "Part 2");
    part.ui_move(second_row);
    assert!(hovered(&part).is_some());
    // Undo takes Part 2 and its row away under the resting pointer, which then hears no exit.
    part.msg("undo");
    part.ui_move(Point::new(900.0, 600.0));
    part.msg("redo");
    assert_eq!(
        part.view_state().outbox.parts.len(),
        2,
        "redo brought Part 2 back"
    );
    assert!(hovered(&part).is_none());
}

/// The middle of the top face of the second plate of [`TWO_PLATES`].
const SECOND_TOP: [f64; 3] = [70.0, 12.5, 10.0];
const TWO_PLATES: [([f64; 2], [f64; 2]); 2] =
    [([0.0, 0.0], [40.0, 25.0]), ([60.0, 0.0], [80.0, 25.0])];

#[test]
fn a_plain_click_on_a_face_ends_the_part_selection() {
    let mut part = extruded(&TWO_PLATES);
    part.msg("part:0");
    assert_eq!(selected(&part), Some(part_body(&part, 0)));
    part.click_world(SECOND_TOP);
    assert_eq!(view_picks(&part), 1, "the click picked the face");
    assert_eq!(selected(&part), None, "the face took the place of the part");
}

#[test]
fn a_shift_or_ctrl_click_on_a_face_adds_it_to_the_part_selection() {
    for held in [
        iced::keyboard::Modifiers::SHIFT,
        iced::keyboard::Modifiers::COMMAND,
    ] {
        let mut part = extruded(&TWO_PLATES);
        part.msg("part:0");
        part.click_world_holding(SECOND_TOP, held);
        assert_eq!(view_picks(&part), 1, "the click picked the face");
        assert_eq!(selected(&part), Some(part_body(&part, 0)), "{held:?} adds");
    }
}

#[test]
fn hiding_a_part_takes_its_faces_and_edges_out_of_the_selection() {
    let mut part = extruded(&TWO_PLATES);
    part.click_world(TOP);
    part.click_world_holding(SECOND_TOP, iced::keyboard::Modifiers::SHIFT);
    // The front edge of the second plate's top.
    part.click_world_holding([70.0, 0.0, 10.0], iced::keyboard::Modifiers::SHIFT);
    assert_eq!(view_picks(&part), 3);
    part.msg("parthide:1");
    assert_eq!(view_picks(&part), 1, "the face of the first plate stays");
    part.msg("parthide:0");
    assert_eq!(view_picks(&part), 0);
    part.msg("parthide:1");
    part.msg("add:fillet");
    assert_eq!(view_picks(&part), 0, "the Fillet starts without edges");
}

#[test]
fn isolating_a_part_takes_the_faces_of_the_others_out_of_the_selection() {
    let mut part = extruded(&TWO_PLATES);
    part.click_world(TOP);
    part.click_world_holding(SECOND_TOP, iced::keyboard::Modifiers::SHIFT);
    part.msg("partisolate:0");
    assert_eq!(view_picks(&part), 1, "the face of the first plate stays");
}

#[test]
fn hiding_a_sketch_takes_its_regions_and_curves_out_of_the_selection() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    let picks = |part: &WorkspaceHarness| {
        let state = part.view_state();
        (
            state.view.picked_regions.len(),
            state.view.picked_curves.len(),
        )
    };
    part.click_world([20.0, 12.5, 0.0]);
    part.click_world_holding([20.0, 0.0, 0.0], iced::keyboard::Modifiers::SHIFT);
    assert_eq!(picks(&part), (1, 1));
    part.msg("eye:0");
    assert_eq!(picks(&part), (0, 0));
}

#[test]
fn an_open_dialog_keeps_its_picks_on_a_part_that_is_hidden() {
    let mut part = extruded(&TWO_PLATES);
    part.click_world([70.0, 0.0, 10.0]);
    part.msg("add:fillet");
    part.msg("parthide:1");
    part.msg("accept");
    part.msg("parthide:1");
    let faces = part.built().bodies[1].shape.faces().count();
    assert_eq!(faces, 7, "the picked edge is rounded");
}

#[test]
fn a_combine_highlights_the_bodies_of_both_fields_while_either_picks() {
    let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0]), ([60.0, 0.0], [80.0, 25.0])]);
    let (first, second) = (part_body(&part, 0), part_body(&part, 1));
    let held = |part: &WorkspaceHarness| part.view_state().inbox.step_bodies.clone();
    let kept = (first, PickRole::Kept);
    let other = (second, PickRole::Picked);
    part.msg("add:combine");
    assert!(held(&part).is_empty(), "both fields are empty");

    part.click_world(TOP);
    assert_eq!(view_picks(&part), 0, "picking moved on to the other bodies");
    assert_eq!(
        held(&part),
        std::slice::from_ref(&kept),
        "the picked body to keep"
    );

    part.click_world([70.0, 12.5, 10.0]);
    assert_eq!(
        view_picks(&part),
        6,
        "Other bodies holds every face of its body"
    );
    assert_eq!(held(&part), [kept.clone(), other.clone()]);
    part.msg("field:target");
    assert_eq!(
        view_picks(&part),
        6,
        "Body to keep holds every face of its body"
    );
    assert_eq!(
        held(&part),
        [kept, other],
        "the same while Body to keep picks"
    );

    part.msg("cancel");
    assert!(held(&part).is_empty(), "a closed dialog holds nothing");
}

#[test]
fn move_split_scale_and_pattern_light_the_whole_body_they_pick() {
    for tool in ["move", "split", "scale", "pattern"] {
        let mut part = extruded(&[([0.0, 0.0], [40.0, 25.0]), ([60.0, 0.0], [80.0, 25.0])]);
        let body = part_body(&part, 0);
        part.msg("part:0");
        part.msg(&format!("add:{tool}"));
        let field = if tool == "move" { "body" } else { "bodies" };
        part.msg(&format!("field:{field}"));
        assert_eq!(
            part.view_state().inbox.step_bodies,
            [(body, PickRole::Picked)],
            "{tool}"
        );
    }
}

/// Two plates, 60 by 40 by 10 mm and 25 by 25 by 10 mm, side by side.
const PAIR: [([f64; 2], [f64; 2]); 2] = [([0.0, 0.0], [60.0, 40.0]), ([80.0, 5.0], [105.0, 30.0])];

/// What each face or edge the open step holds is to it.
fn roles(part: &WorkspaceHarness) -> Vec<PickRole> {
    let picks = part.view_state().inbox.step_picks.on_model.clone();
    picks.into_iter().map(|(_, role)| role).collect()
}

#[test]
fn a_split_tells_its_body_from_the_cutter_whichever_field_picks() {
    let mut part = extruded(&PAIR);
    part.msg("fit");
    let body = part_body(&part, 0);
    part.msg("add:split");
    part.msg("field:bodies");
    part.click_world([30.0, 20.0, 10.0]);
    part.msg("field:splitter");
    part.click_world([92.0, 17.0, 10.0]);
    assert!(roles(&part).is_empty(), "the preview shows without a field");
    for field in ["bodies", "splitter"] {
        part.msg(&format!("field:{field}"));
        assert_eq!(roles(&part), [PickRole::Kept], "{field}");
        assert_eq!(
            part.view_state().inbox.step_bodies,
            [(body.clone(), PickRole::Picked)],
            "{field}"
        );
    }
    part.msg("plane:yz");
    part.msg("field:bodies");
    let picks = part.view_state().inbox.step_picks.clone();
    assert_eq!(picks.plane, Some(PlaneCandidate::World(Plane::YZ)));
    assert!(picks.on_model.is_empty());
    part.msg("cancel");
    assert_eq!(part.view_state().inbox.step_picks, StepPicks::default());
}

#[test]
fn an_align_tells_what_moves_from_where_it_goes_whichever_field_picks() {
    let mut part = extruded(&PAIR);
    part.msg("fit");
    let body = part_body(&part, 1);
    part.msg("add:align");
    part.msg("field:from");
    part.click_world([92.5, 17.5, 10.0]);
    assert_eq!(roles(&part), [PickRole::Picked]);
    part.click_world([30.0, 20.0, 10.0]);
    for field in ["body", "from", "to"] {
        part.msg(&format!("field:{field}"));
        assert_eq!(roles(&part), [PickRole::Kept, PickRole::Picked], "{field}");
        let inbox = part.view_state().inbox.clone();
        assert_eq!(inbox.held_points.len(), 2, "{field}");
        assert_eq!(
            inbox.step_bodies,
            [(body.clone(), PickRole::Picked)],
            "{field}"
        );
    }
}
