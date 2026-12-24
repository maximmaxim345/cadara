//! A Fillet dialog on a block, driven through the debug driver's messages and the widgets of the page.

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::fillet::Fillet;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

/// Points on the top edges of [`block`], away from their middles, where the handle sits.
pub const FRONT: [f64; 3] = [20.0, 0.0, 20.0];
pub const RIGHT: [f64; 3] = [60.0, 25.0, 20.0];
pub const BACK: [f64; 3] = [20.0, 40.0, 20.0];

/// A Part with a 60 x 40 x 20 mm block and the parameter r at 2 mm.
pub fn block() -> WorkspaceHarness {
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

pub fn step(part: &WorkspaceHarness) -> Step {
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

pub fn fillet(part: &WorkspaceHarness) -> Fillet {
    match step(part).operation {
        ModelingOperation::Fillet(fillet) => fillet,
        other => panic!("expected a fillet, got {other:?}"),
    }
}

/// The `dump` line starting with `start`.
pub fn dump_line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {:#?}", part.dump()))
}

pub fn click_text(part: &mut WorkspaceHarness, text: &str) {
    let bounds = part
        .ui_text(text)
        .unwrap_or_else(|| panic!("the page shows {text}"));
    part.ui_click(bounds.center());
}
