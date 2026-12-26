//! The dialogs of steps that picked a body whose profile had a line deleted and drawn again since.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::body::{BodyId, PieceMark};
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::step_error::{CombineError, StepWarning};
use modeling_module::topo::name::NameTag;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// On the outer wall of the ring, facing the front.
const WALL: [f64; 3] = [0.0, -25.0, 15.0];

fn data(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.persistent.clone()
}

/// The bodies the open dialog holds.
fn held_bodies(part: &WorkspaceHarness) -> Vec<BodyId> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    draft.item.operation.bodies().into_iter().cloned().collect()
}

/// The bodies the open dialog of Pattern 1 holds, else those the step does.
fn copied(part: &WorkspaceHarness) -> Vec<BodyId> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref();
    let steps = data.persistent.steps();
    let operation = draft.map_or_else(|| &steps[2].operation, |draft| &draft.item.operation);
    let ModelingOperation::Pattern(Pattern::Linear { source, .. }) = operation else {
        panic!("a linear pattern, not {operation:?}");
    };
    let PatternSource::Bodies { bodies, .. } = source else {
        panic!("it copies bodies");
    };
    bodies.clone()
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
    match &data(part).steps()[0].operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("the first step is a sketch, not {other:?}"),
    }
}

/// A ring turned from a rectangle.
fn ring() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:rect");
    part.click_sketch(5.0, 0.0);
    part.click_sketch(25.0, 30.0);
    part.msg("finish");
    part.msg("add:revolve");
    part.msg("axis:z");
    part.msg("accept");
    part
}

/// The ring and a copy of it 50 mm above.
fn copied_ring() -> WorkspaceHarness {
    let mut part = ring();
    part.msg("add:pattern");
    part.msg("ptype:linear");
    part.msg("psource:bodies");
    if copied(&part).is_empty() {
        part.msg("view:front");
        part.click_world(WALL);
    }
    part.msg("axis:z");
    part.msg("value:count=2");
    part.msg("value:spacing=50");
    part.msg("accept");
    part
}

/// The line of Sketch 1 that names the ring.
fn naming_line(part: &WorkspaceHarness) -> Uuid {
    let ring = data(part).build().bodies[0].id.clone();
    let Some(NameTag::ExtrudeSide { boundary }) = ring.seed.map(|seed| seed.tag) else {
        panic!("a side face names the ring");
    };
    boundary.entity
}

fn redraw_the_naming_line(part: &mut WorkspaceHarness) {
    let line = naming_line(part);
    redraw(part, line);
}

/// Deletes `line` of Sketch 1 and draws it again where it was.
fn redraw(part: &mut WorkspaceHarness, line: Uuid) {
    let drawn = sketch(part);
    let at = |id: Uuid| {
        let (_, point) = drawn.points.iter().find(|(p, _)| *p == id).unwrap();
        (point.pos.x, point.pos.y)
    };
    let ends = drawn.entities.iter().find_map(|(id, entity)| match entity {
        SketchEntity::Line { start, end } if *id == line => Some((at(*start), at(*end))),
        _ => None,
    });
    let (start, end) = ends.expect("the line is there");
    part.msg("edit:0");
    // Off the middle, where the line may carry a mark.
    let along = |a: f64, b: f64| 0.3f64.mul_add(b - a, a);
    part.click_sketch(along(start.0, end.0), along(start.1, end.1));
    part.ui_key("Delete");
    part.msg("tool:line");
    part.click_sketch(start.0, start.1);
    part.click_sketch(end.0, end.1);
    part.msg("escape");
    part.msg("finish");
    let now = sketch(part);
    assert_eq!(now.entities.len(), drawn.entities.len());
    assert!(now.entities.iter().all(|(id, _)| *id != line));
}

fn built(part: &WorkspaceHarness) -> BuiltModel {
    let built = data(part).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    built
}

/// How many warnings Pattern 1 has.
fn warned(part: &WorkspaceHarness) -> usize {
    let step = data(part).steps()[2].id;
    let warnings = built(part).warnings;
    warnings.iter().filter(|w| w.step == step).count()
}

#[test]
fn looks_right_keeps_a_body_found_again() {
    let mut part = copied_ring();
    assert_eq!(warned(&part), 0);
    let old = copied(&part);
    redraw_the_naming_line(&mut part);
    assert_eq!(warned(&part), 1);
    part.msg("edit:2");
    assert_eq!(copied(&part), old);
    part.msg("looksright");
    part.msg("accept");
    assert_eq!(copied(&part), [built(&part).bodies[0].id.clone()]);
    assert_eq!(warned(&part), 0);
}

#[test]
fn a_click_on_a_body_found_again_unpicks_it() {
    let mut part = copied_ring();
    redraw_the_naming_line(&mut part);
    part.msg("edit:2");
    part.msg("field:bodies");
    part.msg("view:front");
    part.click_world(WALL);
    assert_eq!(copied(&part), []);
    part.click_world(WALL);
    assert_eq!(copied(&part), [built(&part).bodies[0].id.clone()]);
}

/// The Target and the Tools of the open Combine dialog.
fn combined(part: &WorkspaceHarness) -> (Option<BodyId>, Vec<BodyId>) {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref();
    let ModelingOperation::Combine(combine) = &draft.expect("a dialog is open").item.operation
    else {
        panic!("a Combine dialog");
    };
    (combine.target.clone(), combine.tools.clone())
}

/// A block of 10 by 10 by 10 beside the ring, from `x` on.
fn add_block(part: &mut WorkspaceHarness, x: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(x, 0.0);
    part.click_sketch(x + 10.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
}

#[test]
fn a_click_among_the_tools_leaves_a_target_found_again_to_its_own_warning() {
    let mut part = ring();
    add_block(&mut part, 40.0);
    add_block(&mut part, 60.0);
    let bodies = data(&part).build().bodies;
    let [ring, near, far] = [0, 1, 2].map(|body: usize| bodies[body].id.clone());
    part.msg("add:combine");
    part.msg("field:target");
    part.msg("part:0");
    part.msg("field:tools");
    part.msg("part:1");
    part.msg("accept");
    redraw_the_naming_line(&mut part);
    part.msg("edit:6");
    part.msg("field:tools");
    part.msg("part:2");
    assert_eq!(combined(&part), (Some(ring), vec![near, far]));
    part.msg("accept");
    let step = data(&part).steps()[6].id;
    let warnings = data(&part).build().warnings;
    let of_target = |w: &&StepWarning| {
        w.step == step && w.pick_again == Some(CombineError::MissingTarget.into())
    };
    assert_eq!(warnings.iter().filter(of_target).count(), 1);
}

#[test]
fn a_click_on_another_body_replaces_a_target_found_again() {
    let mut part = ring();
    add_block(&mut part, 40.0);
    let bodies = data(&part).build().bodies;
    let (ring, block) = (bodies[0].id.clone(), bodies[1].id.clone());
    part.msg("add:combine");
    part.msg("field:target");
    part.msg("part:0");
    part.msg("field:tools");
    part.msg("part:1");
    assert_eq!(combined(&part), (Some(ring), vec![block.clone()]));
    part.msg("accept");
    redraw_the_naming_line(&mut part);
    part.msg("edit:4");
    part.msg("field:target");
    part.msg("part:1");
    assert_eq!(combined(&part), (Some(block), vec![]));
}

#[test]
fn a_new_tool_replaces_the_lost_one_and_leaves_the_one_found_again() {
    let mut part = ring();
    for x in [40.0, 60.0, 80.0] {
        add_block(&mut part, x);
    }
    part.msg("add:combine");
    part.msg("field:target");
    part.msg("part:3");
    part.msg("field:tools");
    part.msg("part:0");
    part.msg("part:1");
    part.msg("accept");
    redraw_the_naming_line(&mut part);
    // Without its Extrude the first block is gone.
    part.msg("row:3");
    part.msg("delete");
    part.ui_key("Enter");
    let bodies = data(&part).build().bodies;
    let [ring, middle, target] = [0, 1, 2].map(|body: usize| bodies[body].id.clone());
    let combine = data(&part).steps().len() - 1;
    part.msg(&format!("edit:{combine}"));
    part.msg("field:tools");
    part.msg("part:1");
    assert_eq!(
        combined(&part),
        (Some(target.clone()), vec![ring, middle.clone()])
    );
    part.msg("view:front");
    part.msg("fit");
    part.click_world(WALL);
    assert_eq!(combined(&part), (Some(target), vec![middle]));
}

/// How many warnings the step at `index` has.
fn warnings_of(part: &WorkspaceHarness, index: usize) -> usize {
    let step = data(part).steps()[index].id;
    let warnings = data(part).build().warnings;
    warnings.iter().filter(|w| w.step == step).count()
}

/// Cuts the ring in a lower and an upper half.
fn cut_in_halves(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:rect");
    part.click_sketch(2.0, 10.0);
    part.click_sketch(40.0, 20.0);
    part.msg("finish");
    part.msg("add:revolve");
    part.msg("axis:z");
    part.msg("emode:subtract");
    part.msg("accept");
    assert_eq!(data(part).build().bodies.len(), 2);
}

/// The ring cut in a lower and an upper half, with Move 1 taking the lower one 100 mm along X.
fn moved_half() -> WorkspaceHarness {
    let mut part = ring_named_by_another_line();
    cut_in_halves(&mut part);
    part.msg("part:0");
    part.msg("add:move");
    part.msg("value:x=100");
    part.msg("accept");
    assert_eq!(data(&part).steps().len(), 5);
    part
}

/// The line of Sketch 1 under the ring, which only the lower half has a face of.
fn bottom_line(part: &WorkspaceHarness) -> Uuid {
    let drawn = sketch(part);
    let on_axis = |id: &Uuid| {
        let (_, point) = drawn.points.iter().find(|(p, _)| p == id).unwrap();
        point.pos.y.abs() < 1e-9
    };
    let bottom = drawn.entities.iter().find(|(_, entity)| {
        matches!(entity, SketchEntity::Line { start, end } if on_axis(start) && on_axis(end))
    });
    bottom.expect("the ring stands on the ground").0
}

/// A ring its bottom line does not name. Which line names it follows from their random ids.
fn ring_named_by_another_line() -> WorkspaceHarness {
    (0..100)
        .map(|_| ring())
        .find(|part| naming_line(part) != bottom_line(part))
        .expect("another line names three of four rings")
}

/// Draws the bottom line again, so the lower half becomes the one named last.
fn redraw_the_bottom_line(part: &mut WorkspaceHarness) {
    let bottom = bottom_line(part);
    redraw(part, bottom);
}

/// Whether the half that moved, and no other, is the lower one.
fn moved_the_lower(part: &WorkspaceHarness) -> bool {
    let built = data(part).build();
    let boxes = built.bodies.iter().map(|b| b.shape.bounding_box().unwrap());
    let moved: Vec<f64> = boxes
        .filter(|(min, _)| min[0] > 50.0)
        .map(|(min, _)| min[2])
        .collect();
    assert_eq!(moved.len(), 1);
    moved[0] < 5.0
}

/// The marks of the half in the open Move dialog, else those Move 1 stores.
fn marks(part: &WorkspaceHarness) -> Vec<PieceMark> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let steps = data.persistent.steps();
    let draft = data.session_data.draft.as_ref();
    draft
        .map_or(&steps[4], |draft| &draft.item)
        .piece_marks
        .clone()
}

#[test]
fn a_move_keeps_to_the_half_picked_until_looks_right() {
    let mut part = moved_half();
    assert_eq!(warnings_of(&part, 4), 0);
    let picked = marks(&part);
    assert_eq!(picked.len(), 1);
    assert!(moved_the_lower(&part));

    redraw_the_bottom_line(&mut part);
    assert_eq!(warnings_of(&part, 1), 1);
    assert_eq!(warnings_of(&part, 4), 1);
    assert!(moved_the_lower(&part));

    // The region picked again leaves the Move's own warning.
    part.msg("edit:1");
    part.msg("field:profiles");
    part.msg("view:front");
    part.msg("clear:profiles");
    part.click_world([15.0, 0.0, 5.0]);
    part.msg("accept");
    assert_eq!(warnings_of(&part, 1), 0);
    assert_eq!(warnings_of(&part, 4), 1);
    assert!(moved_the_lower(&part));

    part.msg("edit:4");
    part.msg("looksright");
    let kept = marks(&part);
    assert_ne!(kept, picked);
    part.msg("undo");
    assert_eq!(marks(&part), picked, "Looks right is one undo step");
    part.msg("redo");
    assert_eq!(marks(&part), kept);
    part.msg("accept");
    assert_eq!(marks(&part), kept);
    assert_eq!(warnings_of(&part, 4), 0);
    assert!(moved_the_lower(&part));
}

#[test]
fn picking_the_half_again_stores_it_as_it_is_now() {
    for lower in [true, false] {
        let mut part = moved_half();
        redraw_the_bottom_line(&mut part);
        part.msg("edit:4");
        part.msg("field:body");
        part.msg("view:front");
        // The halves lie where they were while the field picks.
        part.click_world([0.0, -25.0, if lower { 5.0 } else { 25.0 }]);
        part.msg("accept");
        assert_eq!(warnings_of(&part, 4), 0, "lower {lower}");
        assert_eq!(moved_the_lower(&part), lower);
    }
}

#[test]
fn a_click_after_pick_again_confirms_the_held_half() {
    const LOWER_HALF: [f64; 3] = [0.0, -25.0, 5.0];
    let mut part = ring_named_by_another_line();
    cut_in_halves(&mut part);
    part.msg("part:0");
    part.msg("add:pattern");
    part.msg("ptype:linear");
    part.msg("axis:x");
    part.msg("value:count=2");
    part.msg("value:spacing=100");
    part.msg("accept");
    let halves_moved = |part: &WorkspaceHarness| {
        let built = data(part).build();
        let boxes = built.bodies.iter().map(|b| b.shape.bounding_box().unwrap());
        let copies: Vec<f64> = boxes
            .filter(|(min, _)| min[0] > 50.0)
            .map(|(min, _)| min[2])
            .collect();
        copies
    };
    assert_eq!(halves_moved(&part), [0.0]);
    redraw_the_bottom_line(&mut part);
    assert_eq!(warnings_of(&part, 4), 1);

    // Without Pick again a click on a held body takes it out.
    part.msg("edit:4");
    part.msg("view:front");
    part.msg("field:bodies");
    part.click_world(LOWER_HALF);
    assert_eq!(held_bodies(&part).len(), 0);
    part.msg("cancel");

    part.msg("edit:4");
    part.msg("view:front");
    part.msg("pickagain:bodies");
    part.click_world(LOWER_HALF);
    assert_eq!(held_bodies(&part).len(), 1);
    // The next click finds it marked as it is now, so it takes it out.
    part.click_world(LOWER_HALF);
    assert_eq!(held_bodies(&part).len(), 0);
    part.msg("undo");
    part.msg("accept");
    assert_eq!(warnings_of(&part, 4), 0);
    assert_eq!(halves_moved(&part), [0.0]);
}

/// The lower half of the ring in the dialog `open` starts from its Parts row.
fn half_in(open: &str) -> WorkspaceHarness {
    let mut part = ring_named_by_another_line();
    cut_in_halves(&mut part);
    part.msg("part:0");
    part.msg(open);
    assert_eq!(held_bodies(&part).len(), 1);
    part
}

/// The lower and upper end of each body of the part, from the lowest up.
fn heights(part: &WorkspaceHarness) -> Vec<(f64, f64)> {
    let built = data(part).build();
    let boxes = built.bodies.iter().map(|b| b.shape.bounding_box().unwrap());
    let mut heights: Vec<(f64, f64)> = boxes
        .map(|(min, max)| (min[2].round(), max[2].round()))
        .collect();
    heights.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    heights
}

/// Draws the bottom line of the ring again and asserts step 4, which picked the lower half and
/// left the bodies at `heights_now`, warns and stays on it, also after Looks right.
fn assert_keeps_the_lower_half(mut part: WorkspaceHarness, heights_now: &[(f64, f64)]) {
    assert_eq!(heights(&part), heights_now);
    assert_eq!(warnings_of(&part, 4), 0);
    let picked = marks(&part);
    assert_eq!(picked.len(), 1);

    redraw_the_bottom_line(&mut part);
    assert_eq!(warnings_of(&part, 4), 1);
    assert_eq!(heights(&part), heights_now);

    part.msg("edit:4");
    part.msg("looksright");
    part.msg("accept");
    assert_ne!(marks(&part), picked);
    assert_eq!(warnings_of(&part, 4), 0);
    assert_eq!(heights(&part), heights_now);
}

#[test]
fn a_split_keeps_to_the_half_picked() {
    let mut part = half_in("add:split");
    part.msg("plane:yz");
    part.msg("accept");
    assert_keeps_the_lower_half(part, &[(0.0, 10.0), (0.0, 10.0), (20.0, 30.0)]);
}

/// Scale 1 making the lower half three times as large about the origin.
fn scaled_half() -> WorkspaceHarness {
    let mut part = half_in("add:scale");
    part.msg("scaleabout:origin");
    part.msg("value:3");
    part.msg("accept");
    part
}

#[test]
fn a_scale_keeps_to_the_half_picked() {
    assert_keeps_the_lower_half(scaled_half(), &[(0.0, 30.0), (20.0, 30.0)]);
}

#[test]
fn a_click_after_pick_again_marks_the_half_as_it_was_before_the_scale() {
    // The lower half as the preview shows it.
    const SCALED: [f64; 3] = [0.0, -75.0, 5.0];
    let mut part = scaled_half();
    redraw_the_bottom_line(&mut part);
    let cut = data(&part).steps()[3].id;
    let halves = data(&part).build_until(Rollback::After(cut));
    let lower = halves.bodies.iter().find(|body| {
        let (min, _) = body.shape.bounding_box().unwrap();
        min[2] < 5.0
    });
    let mark = halves.piece_mark(&lower.expect("the lower half is there").id);

    part.msg("edit:4");
    part.msg("view:front");
    part.msg("fit");
    part.msg("pickagain:bodies");
    part.click_world(SCALED);
    assert_eq!(held_bodies(&part).len(), 1);
    assert_eq!(marks(&part), Vec::from_iter(mark));
    // The next click finds it marked as it is now, so it takes it out.
    part.click_world(SCALED);
    assert_eq!(held_bodies(&part).len(), 0);
}

#[test]
fn a_click_after_pick_again_keeps_the_part_whose_split_is_suppressed() {
    let mut part = ring();
    part.msg("add:split");
    part.msg("plane:yz");
    part.msg("accept");
    part.msg("part:0");
    part.msg("add:scale");
    part.msg("scaleabout:origin");
    part.msg("value:2");
    part.msg("accept");
    assert_eq!(warnings_of(&part, 3), 0);
    let marks = |part: &WorkspaceHarness| data(part).steps()[3].piece_marks.len();
    assert_eq!(marks(&part), 1);

    part.msg("suppress:2");
    assert_eq!(data(&part).build().bodies.len(), 1);
    assert_eq!(warnings_of(&part, 3), 1);

    part.msg("edit:3");
    part.msg("view:front");
    part.msg("fit");
    part.msg("pickagain:bodies");
    part.click_world([0.0, -50.0, 30.0]);
    assert_eq!(held_bodies(&part).len(), 1);
    part.msg("accept");
    assert_eq!(marks(&part), 0);
    assert_eq!(warnings_of(&part, 3), 0);
}
