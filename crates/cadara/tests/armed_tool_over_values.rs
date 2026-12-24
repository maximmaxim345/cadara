//! A click with a drawing tool armed draws, also where a dimension's value lies, driven through
//! the widgets over the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// A sketch on the XY plane with a 60 mm line whose length is dimensioned.
fn dimensioned_line() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 0.0);
    part.msg("done");
    part.msg("constraint:dimension");
    part.click_sketch(30.0, 0.0);
    part.click_sketch(30.0, 30.0);
    part.msg("dimval:60");
    part.msg("dimcommit");
    part.msg("escape");
    part
}

/// How many circles the open sketch holds.
fn circles(part: &WorkspaceHarness) -> usize {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref().expect("a sketch is open");
    let ModelingOperation::Sketch(sketch) = &draft.item.operation else {
        panic!("a sketch is open");
    };
    sketch
        .entities
        .iter()
        .filter(|(_, entity)| matches!(entity, SketchEntity::Circle { .. }))
        .count()
}

fn value(part: &mut WorkspaceHarness) -> iced::Point {
    part.ui_text("60 mm").expect("the value shows").center()
}

#[test]
fn a_circle_starts_and_ends_on_a_value() {
    let mut part = dimensioned_line();
    let at = value(&mut part);
    let beside = iced::Point::new(at.x, at.y - 60.0);
    for (first, second) in [(at, beside), (beside, at)] {
        let before = circles(&part);
        part.msg("tool:circle");
        part.ui_click(first);
        part.ui_click(second);
        assert!(
            part.ui_field("ruler-input").is_none(),
            "the value stays closed"
        );
        assert_eq!(circles(&part), before + 1, "from {first:?} to {second:?}");
    }
}

#[test]
fn a_value_opens_again_once_the_tool_is_put_away() {
    let mut part = dimensioned_line();
    part.msg("tool:circle");
    part.msg("escape");
    let at = value(&mut part);
    part.ui_click(at);
    assert!(part.ui_field("ruler-input").is_some(), "the value opens");
    assert_eq!(circles(&part), 0);
}
