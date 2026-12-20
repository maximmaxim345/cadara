//! The Dimension tool upgrading the dimension that waits for its placement with a click on
//! another entity, also when the sketch already defines the upgraded dimension.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Sketch, SketchConstraint};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

fn drafted(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    match &data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open")
        .item
        .operation
    {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// A sketch on the XY plane with a line from (10, 5) to (40, 5), which draws as horizontal.
fn horizontal_line() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(10.0, 5.0);
    part.click_sketch(40.0, 5.0);
    part.msg("done");
    assert!(
        drafted(&part)
            .constraints
            .iter()
            .any(|(_, c)| matches!(c, SketchConstraint::Horizontal { .. })),
        "the line is held horizontal"
    );
    part
}

#[test]
fn a_click_on_an_axis_upgrades_to_the_angle_the_sketch_defines_and_adds_it_driven() {
    let mut part = horizontal_line();
    let count = drafted(&part).constraints.len();
    part.msg("constraint:dimension");
    part.click_sketch(25.0, 5.0);

    part.click_sketch(0.0, 20.0);
    part.click_sketch(20.0, 30.0);

    assert_eq!(
        part.notice().as_deref(),
        Some("Driven dimension: the sketch already defines this")
    );
    let sketch = drafted(&part);
    assert_eq!(
        sketch.constraints.len(),
        count + 1,
        "only the angle is added"
    );
    let (id, angle) = sketch.constraints.last().expect("the angle was added");
    assert!(
        matches!(angle, SketchConstraint::Angle { .. }),
        "the axis click upgraded the length to an angle, got {angle:?}"
    );
    assert!(sketch.is_driven(*id));
}
