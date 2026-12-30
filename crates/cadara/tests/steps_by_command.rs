//! The step an assistant's command makes against the one the dialog makes from the same picks and
//! numbers. A test names every field the two differ in on purpose.
#![cfg(not(target_arch = "wasm32"))]

use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::part_edit::Edit;
use design_tools::part_edit;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Step};
use modeling_module::ModelingModule;
use module::DataSection;
use serde_json::{json, Value};

fn data(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data());
    data.expect("the part is open").persistent.clone()
}

/// The step a dialog driven by `dialog` adds, and the one `command` adds to the same part. The
/// command gets the name of the dialog's step.
fn both(
    part: &mut WorkspaceHarness,
    dialog: &[&str],
    command: impl FnOnce(&PersistentData) -> Value,
) -> (Step, Step) {
    let before = data(part);
    for message in dialog {
        part.msg(message);
    }
    part.msg("accept");
    let after = data(part);
    assert_eq!(after.steps().len(), before.steps().len() + 1);
    let step = after
        .steps()
        .last()
        .expect("the dialog adds a step")
        .clone();

    let mut command = command(&before);
    command["name"] = json!(step.name);
    let edit: Edit = serde_json::from_value(command).expect("the command is well formed");
    let planned = part_edit::plan(&before, &before.build(), &edit, step.id);
    let (writes, _, _) = planned.expect("the command is accepted");
    let [ModelingTransaction::Create(create)] = writes.as_slice() else {
        panic!("a command that adds a step writes one creation, not {writes:?}");
    };
    let mut commanded = before;
    commanded.apply(ModelingTransaction::Create(create.clone()));
    let commanded = commanded.steps().last().expect("the command adds a step");
    (step, commanded.clone())
}

/// A part with a 20 x 10 mm rectangle on XY, 10 mm beside the Y axis.
fn beside_the_axis() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        part.msg(message);
    }
    part.click_sketch(10.0, 0.0);
    part.click_sketch(30.0, 10.0);
    part.msg("finish");
    part
}

/// `step` picking every region, as a command without regions does, after it held the only one.
fn picking_all(mut step: Step) -> Step {
    let regions = step.operation.regions_mut().expect("it has profiles");
    assert!(matches!(regions, RegionSelection::Regions(list) if list.len() == 1));
    *regions = RegionSelection::All;
    step
}

#[test]
fn a_revolve_is_the_same_but_for_a_command_taking_all_regions() {
    for (extent, symmetric) in [("rextent:oneside", false), ("rextent:symmetric", true)] {
        for (mode, wire) in [("emode:add", "add"), ("emode:newbody", "new_body")] {
            let mut part = beside_the_axis();
            let dialog = ["add:revolve", "axis:y", extent, mode, "value:90"];
            let (step, commanded) = both(&mut part, &dialog, |part| {
                json!({"action": "revolve", "sketch": part.steps()[0].id, "mode": wire,
                    "axis": "y", "angle_deg": 90, "symmetric": symmetric})
            });
            assert!(matches!(step.operation, ModelingOperation::Revolve(_)));
            assert_eq!(picking_all(step), commanded, "{extent} {mode}");
        }
    }
}
