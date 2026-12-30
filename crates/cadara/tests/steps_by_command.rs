//! The step an assistant's command makes against the one the dialog makes from the same picks and
//! numbers. A test names every field the two differ in on purpose.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/fillets.rs"]
mod fillets;

use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::part_edit::Edit;
use design_tools::inspection::{GeometryKey, Inspection, Item, Kind, Source};
use design_tools::part_edit;
use model_cache::ModelCache;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Step};
use modeling_module::tool::inputs::StepInput;
use modeling_module::topo::name::SubshapeKind;
use modeling_module::ModelingModule;
use module::DataSection;
use project::DocumentId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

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

/// Like [`both`], for a command that takes the faces or edges the first input of the dialog's step
/// holds. `command`
/// gets the selections that stand for them.
fn both_picked(
    part: &mut WorkspaceHarness,
    dialog: &[&str],
    command: impl FnOnce(Vec<Value>) -> Value,
) -> (Step, Step) {
    let before = data(part);
    let document = document_of(part);
    let opened = part.view().clone();
    let source = Source::Definition(part.data());
    let cache = ModelCache::new(modules::kinds());
    let inspection = Inspection::open(&opened, &cache, document, source).expect("the part opens");
    for message in dialog {
        part.msg(message);
    }
    part.msg("accept");
    let step = data(part).steps().last().expect("a step").clone();

    let (mut keys, mut picks) = (BTreeMap::new(), Vec::new());
    let snapshot = Uuid::new_v4();
    let input = StepInput::of(&step.operation, false)[0];
    for reference in input.held(&step.operation) {
        let kind = Kind::Topology(reference.name.kind);
        let (found, _) = inspection.page(kind, 0).expect("the part has a first page");
        let is_held = |key: &GeometryKey| {
            matches!(inspection.resolve(key, kind), Ok(Item::Subshape { reference: r, .. })
                if r.name == reference.name)
        };
        let key = found.into_iter().find(is_held);
        let id = Uuid::new_v4();
        keys.insert(id, key.expect("the pick is on the first page"));
        let kind = match reference.name.kind {
            SubshapeKind::Face => "face",
            SubshapeKind::Edge => "edge",
            SubshapeKind::Vertex => "vertex",
        };
        picks.push(
            json!({"snapshot": snapshot, "document": document.uuid(), "id": id,
            "path": [], "kind": kind}),
        );
    }
    assert!(!picks.is_empty(), "the dialog's step holds picks");
    let mut command = command(picks);
    command["name"] = json!(step.name);
    let edit: Edit = serde_json::from_value(command).expect("the command is well formed");
    let planned = part_edit::plan_selected(&opened, &cache, document.uuid(), &edit, step.id, &keys);
    let (writes, _, _) = planned.expect("the command is accepted");
    let mut commanded = before;
    for write in writes {
        commanded.apply(write);
    }
    let commanded = commanded.steps().last().expect("the command adds a step");
    (step, commanded.clone())
}

fn document_of(part: &WorkspaceHarness) -> DocumentId {
    let view = part.view();
    view.owner_of(part.data())
        .expect("the part is in a document")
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

#[test]
fn a_fillet_of_picked_edges_is_the_same() {
    let mut part = fillets::block();
    part.click_world(fillets::FRONT);
    part.click_world(fillets::RIGHT);
    let (step, commanded) = both_picked(
        &mut part,
        &["add:fillet", "value:3"],
        |edges| json!({"action": "fillet", "edges": edges, "radius_mm": 3}),
    );
    assert_eq!(step, commanded);
}

#[test]
fn a_chamfer_of_picked_edges_is_the_same() {
    let mut part = fillets::block();
    part.click_world(fillets::FRONT);
    part.click_world(fillets::RIGHT);
    let (step, commanded) = both_picked(
        &mut part,
        &["add:chamfer", "value:3"],
        |edges| json!({"action": "chamfer", "edges": edges, "distance_mm": 3}),
    );
    assert_eq!(step, commanded);
}

#[test]
fn a_shell_of_picked_faces_is_the_same() {
    let mut part = fillets::block();
    part.click_world([30.0, 20.0, 20.0]);
    let (step, commanded) = both_picked(
        &mut part,
        &["add:shell", "value:-3"],
        |faces| json!({"action": "shell", "faces": faces, "thickness_mm": 3}),
    );
    assert_eq!(step, commanded);
}
