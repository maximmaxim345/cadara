//! The dialogs of steps that picked a body whose profile had a line deleted and drawn again since.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::body::BodyId;
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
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

/// Deletes the line of Sketch 1 that names the ring and draws it again where it was.
fn redraw_the_naming_line(part: &mut WorkspaceHarness) {
    let ring = data(part).build().bodies[0].id.clone();
    let Some(NameTag::ExtrudeSide { boundary }) = ring.seed.map(|seed| seed.tag) else {
        panic!("a side face names the ring");
    };
    let line = boundary.entity;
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
