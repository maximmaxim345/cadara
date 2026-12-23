//! The XY, XZ and YZ buttons of the Sketch dialog, there while the sketch waits for its plane.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

const BUTTONS: [&str; 3] = ["XY", "XZ", "YZ"];

/// The plane of the open sketch.
fn plane(part: &WorkspaceHarness) -> SketchPlane {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref();
    match &draft.expect("the sketch is open").item.operation {
        ModelingOperation::Sketch(sketch) => sketch.plane.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// How many of the three buttons the dialog shows.
fn shown(part: &mut WorkspaceHarness) -> usize {
    let texts = BUTTONS.map(|name| part.ui_text(name));
    texts.iter().flatten().count()
}

fn press(part: &mut WorkspaceHarness, text: &str) {
    let bounds = part.ui_text(text);
    let bounds = bounds.unwrap_or_else(|| panic!("the dialog shows {text}"));
    part.ui_click(bounds.center());
}

/// A Part with a 40 x 25 x 10 mm box over the middle of the origin planes.
fn part_with_a_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-20.0, -12.0);
    part.click_sketch(20.0, 13.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part
}

#[test]
fn a_press_on_an_origin_plane_starts_the_sketch_on_it() {
    for (name, base) in BUTTONS.into_iter().zip([Plane::XY, Plane::XZ, Plane::YZ]) {
        for mut part in [WorkspaceHarness::part(), part_with_a_box()] {
            part.ui_msg("add:sketch");
            assert_eq!(shown(&mut part), 3, "a sketch without a plane");

            press(&mut part, name);

            assert_eq!(plane(&part), SketchPlane::World(base));
            assert_eq!(shown(&mut part), 0, "the plane is chosen");
            part.msg("tool:circle");
            part.click_sketch(0.0, 0.0);
            part.click_sketch(8.0, 0.0);
            part.msg("finish");
            assert!(!part.has_dialog(), "the sketch on {name} is finished");
        }
    }
}

#[test]
fn a_changed_plane_keeps_the_offset_like_a_click_in_the_view() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    let field = part.ui_fields()[0].center();
    part.ui_click(field);
    part.ui_key("Backspace");
    part.ui_type("7");
    part.ui_key("Enter");
    assert!((plane(&part).offset() - 7.0).abs() < 1e-9);

    press(&mut part, "XY plane");
    assert_eq!(shown(&mut part), 3, "the sketch waits for another plane");
    press(&mut part, "YZ");

    assert_eq!(plane(&part).base(), &SketchPlane::World(Plane::YZ));
    assert!((plane(&part).offset() - 7.0).abs() < 1e-9);
    assert_eq!(shown(&mut part), 0);
}
