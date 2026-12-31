//! The step an assistant's command makes against the one the dialog makes from the same picks and
//! numbers. A test names every field the two differ in on purpose.
#![cfg(not(target_arch = "wasm32"))]

#[path = "steps_by_command/copies.rs"]
mod copies;
#[path = "steps_by_command/faces.rs"]
mod faces;
#[allow(dead_code)]
#[path = "common/fillets.rs"]
mod fillets;
#[path = "steps_by_command/forms.rs"]
mod forms;
#[path = "steps_by_command/holes.rs"]
mod holes;
#[path = "steps_by_command/options.rs"]
mod options;
#[path = "steps_by_command/picks.rs"]
mod picks;
#[path = "steps_by_command/sheets.rs"]
mod sheets;

use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::part_edit::Edit;
use design_tools::inspection::{GeometryKey, Inspection, Item, Kind, Source};
use design_tools::{part_edit, PlanError};
use model_cache::ModelCache;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::tool::inputs::StepInput;
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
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
    let opened = part.view().clone();
    let shapes = Shapes::of(part);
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
    let planned = shapes.plan(&opened, &edit, step.id, &BTreeMap::new());
    let writes = planned.expect("the command is accepted");
    let [ModelingTransaction::Create(create)] = writes.as_slice() else {
        panic!("a command that adds a step writes one creation, not {writes:?}");
    };
    let mut commanded = before;
    commanded.apply(ModelingTransaction::Create(create.clone()));
    let added = commanded.steps().last().expect("the command adds a step");
    assert_eq!(complaint(&commanded, added), None);
    (step, added.clone())
}

/// Like [`both`], for a command that takes the faces or edges the first input of the dialog's step
/// holds. `command`
/// gets the selections that stand for them.
fn both_picked(
    part: &mut WorkspaceHarness,
    dialog: &[&str],
    command: impl FnOnce(Vec<Value>) -> Value,
) -> (Step, Step) {
    let messages = |part: &mut WorkspaceHarness| dialog.iter().for_each(|m| part.msg(m));
    let (step, commanded, _) = both_shapes(part, messages, |step, pick| {
        let input = StepInput::of(&step.operation, false)[0];
        let picks: Vec<_> = input.held(&step.operation).iter().map(pick).collect();
        assert!(!picks.is_empty(), "the dialog's step holds picks");
        command(picks)
    });
    (step, commanded)
}

/// The step the dialog adds that `dialog` opens and fills, the one a command adds to the same part
/// and the part with it. `command` gets the dialog's step and what turns a face or edge it holds
/// into the selection that stands for it.
fn both_shapes(
    part: &mut WorkspaceHarness,
    dialog: impl FnOnce(&mut WorkspaceHarness),
    command: impl FnOnce(&Step, &mut dyn FnMut(&TopoRef) -> Value) -> Value,
) -> (Step, Step, PersistentData) {
    let (step, added, commanded) = both_planned(part, dialog, command);
    assert_eq!(complaint(&commanded, &added), None);
    (step, added, commanded)
}

/// Like [`both_shapes`], for a step whose result a batch may refuse.
fn both_planned(
    part: &mut WorkspaceHarness,
    dialog: impl FnOnce(&mut WorkspaceHarness),
    command: impl FnOnce(&Step, &mut dyn FnMut(&TopoRef) -> Value) -> Value,
) -> (Step, Step, PersistentData) {
    let before = data(part);
    let opened = part.view().clone();
    let shapes = Shapes::of(part);
    dialog(part);
    part.msg("accept");
    let after = data(part);
    assert_eq!(after.steps().len(), before.steps().len() + 1);
    let step = after.steps().last().expect("a step").clone();

    let mut keys = BTreeMap::new();
    let mut command = command(&step, &mut |held| shapes.pick(&opened, held, &mut keys));
    command["name"] = json!(step.name);
    let edit: Edit = serde_json::from_value(command).expect("the command is well formed");
    let planned = shapes.plan(&opened, &edit, step.id, &keys);
    let mut commanded = before;
    for write in planned.expect("the command is accepted") {
        commanded.apply(write);
    }
    let last = commanded.steps().last().expect("the command adds a step");
    (step, last.clone(), commanded)
}

/// What a batch would say against the new `step` of `part` once it is built.
fn complaint(part: &PersistentData, step: &Step) -> Option<String> {
    let model = part.build();
    let count = match &step.operation {
        ModelingOperation::Pattern(Pattern::Mirror { .. }) => 2,
        ModelingOperation::Pattern(
            Pattern::Linear { count, .. } | Pattern::Circular { count, .. },
        ) => *count,
        _ => return model.errors.first().map(ToString::to_string),
    };
    let checked = part_edit::check_result(&model, step.id, count);
    checked.err().map(|error| error.to_string())
}

/// Picks the faces and edges of an open part like an assistant does.
struct Shapes {
    cache: ModelCache,
    document: DocumentId,
    data: DataId,
    snapshot: Uuid,
}

impl Shapes {
    fn of(part: &WorkspaceHarness) -> Self {
        Self {
            cache: ModelCache::new(modules::kinds()),
            document: document_of(part),
            data: part.data(),
            snapshot: Uuid::new_v4(),
        }
    }

    /// The selection standing for `held`, bound to its shape in `keys`.
    fn pick(
        &self,
        view: &Arc<ProjectView>,
        held: &TopoRef,
        keys: &mut BTreeMap<Uuid, GeometryKey>,
    ) -> Value {
        let source = Source::Definition(self.data);
        let inspection = Inspection::open(view, &self.cache, self.document, source);
        let inspection = inspection.expect("the part opens");
        let kind = Kind::Topology(held.name.kind);
        let (found, _) = inspection.page(kind, 0).expect("the part has a first page");
        let is_held = |key: &GeometryKey| {
            matches!(inspection.resolve(key, kind), Ok(Item::Subshape { reference: r, .. })
                if r.name == held.name)
        };
        let key = found.into_iter().find(is_held);
        let id = Uuid::new_v4();
        keys.insert(id, key.expect("the pick is on the first page"));
        let kind = match held.name.kind {
            SubshapeKind::Face => "face",
            SubshapeKind::Edge => "edge",
            SubshapeKind::Vertex => "vertex",
        };
        json!({"snapshot": self.snapshot, "document": self.document.uuid(), "id": id,
            "path": [], "kind": kind})
    }

    fn plan(
        &self,
        view: &Arc<ProjectView>,
        edit: &Edit,
        seed: Uuid,
        keys: &BTreeMap<Uuid, GeometryKey>,
    ) -> Result<Vec<ModelingTransaction>, PlanError> {
        let document = self.document.uuid();
        let planned = part_edit::plan_in(view, &self.cache, document, edit, seed, keys);
        planned.map(|(writes, _, _)| writes)
    }
}

/// Why `command` is refused for `part`, whose name and picks it gets like in [`both_shapes`].
fn refusal(
    part: &WorkspaceHarness,
    command: impl FnOnce(&BuiltModel, &mut dyn FnMut(&TopoRef) -> Value) -> Value,
) -> String {
    let view = part.view().clone();
    let shapes = Shapes::of(part);
    let mut keys = BTreeMap::new();
    let model = data(part).build();
    let mut command = command(&model, &mut |held| shapes.pick(&view, held, &mut keys));
    command["name"] = json!("Refused");
    let edit: Edit = serde_json::from_value(command).expect("the command is well formed");
    let planned = shapes.plan(&view, &edit, Uuid::new_v4(), &keys);
    planned.expect_err("the command is refused").to_string()
}

/// `part` with the step `command` adds, which takes no picks.
fn after(part: &WorkspaceHarness, command: &Value) -> PersistentData {
    let mut after = data(part);
    let edit: Edit = serde_json::from_value(command.clone()).expect("the command is well formed");
    let planned = part_edit::plan(&after, &after.build(), &edit, Uuid::new_v4());
    let (writes, _, _) = planned.expect("the command is accepted");
    for write in writes {
        after.apply(write);
    }
    after
}

/// The face or edge of `model` whose middle lies nearest to `at`.
fn near(model: &BuiltModel, kind: SubshapeKind, at: [f64; 3]) -> TopoRef {
    let shapes: Vec<Shape> = match kind {
        SubshapeKind::Face => model.shape.faces().map(|f| Shape::from_face(&f)).collect(),
        _ => model.shape.edges().map(|e| Shape::from_edge(&e)).collect(),
    };
    let around = model.neighbors();
    let named = shapes.iter().filter_map(|shape| around.reference(shape));
    let apart = |reference: &TopoRef| {
        let middle = reference.fingerprint.centroid;
        (0..3).map(|i| (middle[i] - at[i]).powi(2)).sum::<f64>()
    };
    let nearest = named.min_by(|a, b| apart(a).total_cmp(&apart(b)));
    nearest.expect("the model has shapes")
}

/// The volume of `part`, whose steps all build.
fn volume(part: &PersistentData) -> f64 {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let solids = model.bodies.iter().map(|body| {
        assert!(body.shape.is_valid() && body.shape.is_closed_solid());
        body.shape.volume()
    });
    solids.sum()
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
    part.click_world([15.0, 12.0, 20.0]);
    let (step, commanded) = both_picked(
        &mut part,
        &["add:shell", "value:3"],
        |faces| json!({"action": "shell", "faces": faces, "thickness_mm": 3}),
    );
    assert_eq!(step, commanded);
}

/// Two plates 10 mm thick, 20 mm apart along X.
fn two_plates() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for x in [0.0, 40.0] {
        for message in ["add:sketch", "plane:xy", "tool:rect"] {
            part.msg(message);
        }
        part.click_sketch(x, 0.0);
        part.click_sketch(x + 20.0, 10.0);
        for message in [
            "finish",
            "add:extrude",
            "emode:newbody",
            "value:10",
            "accept",
        ] {
            part.msg(message);
        }
    }
    part
}

/// A 60 x 40 x 20 mm block with a 10 x 10 mm rectangle under it on XY.
fn block_over_a_sketch() -> WorkspaceHarness {
    let mut part = fillets::block();
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        part.msg(message);
    }
    part.click_sketch(10.0, 10.0);
    part.click_sketch(20.0, 20.0);
    part.msg("finish");
    part
}

#[test]
fn an_extrude_is_the_same_in_every_mode() {
    for (mode, wire) in [
        ("emode:add", "add"),
        ("emode:subtract", "subtract"),
        ("emode:newbody", "new_body"),
    ] {
        let mut part = block_over_a_sketch();
        let dialog = ["add:extrude", mode, "value:30", "value:taper_angle=4"];
        let (step, commanded) = both(&mut part, &dialog, |part| {
            json!({"action": "extrude", "sketch": part.steps()[2].id, "mode": wire,
                "depth_mm": 30, "taper_deg": 4})
        });
        assert_eq!(picking_all(step), commanded, "{mode}");
    }
}

/// The dialog drills into the face that was clicked, a command from a plane of the origin to both
/// sides, so it needs no drill tip.
#[test]
fn a_through_hole_is_the_same_but_for_where_it_sits() {
    let mut part = fillets::block();
    part.click_world([15.0, 12.0, 20.0]);
    let dialog = ["add:hole", "hextent:all", "value:diameter=8"];
    let (mut step, commanded) = both(&mut part, &dialog, |_| {
        json!({"action": "through_hole", "plane": "xy", "centers_mm": [[15, 12], [30, 12]],
            "diameter_mm": 8})
    });
    let (ModelingOperation::Hole(hole), ModelingOperation::Hole(command)) =
        (&mut step.operation, &commanded.operation)
    else {
        panic!("two holes");
    };
    assert!(matches!(hole.plane, SketchPlane::Face { .. }));
    assert!(hole.drill.is_some() && command.drill.is_none());
    assert_eq!((hole.centers.len(), command.centers.len()), (1, 2));
    hole.plane = SketchPlane::World(Plane::XY);
    hole.drill = None;
    hole.centers.clone_from(&command.centers);
    assert_eq!(step, commanded);
}

/// A small block inside two squares one above the other, 20 mm apart.
fn block_between_squares() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    let square = |part: &mut WorkspaceHarness, half: f64| {
        part.msg("tool:rect");
        part.click_sketch(-half, -half);
        part.click_sketch(half, half);
        part.msg("finish");
    };
    part.msg("add:sketch");
    part.msg("plane:xy");
    square(&mut part, 5.0);
    for message in ["add:extrude", "value:10", "accept"] {
        part.msg(message);
    }
    part.msg("add:sketch");
    part.msg("plane:xy");
    square(&mut part, 20.0);
    for message in ["add:datum", "plane:xy", "value:20", "accept", "row:3"] {
        part.msg(message);
    }
    part.msg("add:sketch");
    square(&mut part, 19.0);
    for message in ["view:iso", "fit", "escape"] {
        part.msg(message);
    }
    part
}

#[test]
fn a_loft_is_the_same_in_every_mode() {
    for (mode, wire) in [
        ("emode:add", "add"),
        ("emode:subtract", "subtract"),
        ("emode:newbody", "new_body"),
    ] {
        let mut part = block_between_squares();
        part.msg("add:loft");
        part.click_world([19.5, 0.0, 0.0]);
        part.click_world([18.5, 0.0, 20.0]);
        let [below, above] = [2, 4].map(|at| data(&part).steps()[at].id);
        let dialog = |part: &mut WorkspaceHarness| part.msg(mode);
        let (step, commanded, after) = both_planned(
            &mut part,
            dialog,
            |_, _| json!({"action": "loft", "sections": [below, above], "mode": wire}),
        );
        assert_eq!(step, commanded, "{mode}");
        // The loft holds the whole block, so a cut leaves nothing.
        assert_eq!(complaint(&after, &commanded).is_some(), wire == "subtract");
    }
}

#[test]
fn an_extrude_is_the_same_but_for_its_regions() {
    for (extent, symmetric) in [("extent:blind", false), ("extent:symmetric", true)] {
        let mut part = beside_the_axis();
        let dialog = ["add:extrude", extent, "emode:newbody", "value:12"];
        let (step, commanded) = both(&mut part, &dialog, |part| {
            json!({"action": "extrude", "sketch": part.steps()[0].id, "mode": "new_body",
                "depth_mm": 12, "symmetric": symmetric})
        });
        assert_eq!(picking_all(step), commanded, "{extent}");
    }
}

/// The copies of a body stay bodies of their own in a command, always so, while the dialog joins them
/// until New body is on.
#[test]
fn a_pattern_of_a_body_is_the_same_but_for_a_command_making_new_bodies() {
    let cases = [
        (
            vec![
                "ptype:linear",
                "axis:y",
                "value:count=4",
                "value:spacing=30",
            ],
            json!({"action": "linear_pattern", "axis": "y", "count": 4, "spacing_mm": 30}),
        ),
        (
            vec![
                "ptype:circular",
                "axis:z",
                "value:count=3",
                "value:angle=180",
            ],
            json!({"action": "circular_pattern", "axis": "z", "count": 3, "angle_deg": 180}),
        ),
        (
            vec!["ptype:mirror", "plane:xz"],
            json!({"action": "mirror", "plane": "xz"}),
        ),
    ];
    for (messages, mut command) in cases {
        let mut part = fillets::block();
        let mut dialog = vec!["add:pattern", "psource:bodies", "part:0"];
        dialog.extend(messages);
        let (mut step, commanded) = both(&mut part, &dialog, |part| {
            command["source"] = json!("body");
            command["step"] = json!(part.steps()[1].id);
            command
        });
        let ModelingOperation::Pattern(pattern) = &mut step.operation else {
            panic!("a pattern");
        };
        let PatternSource::Bodies { new_body, .. } = pattern.source_mut() else {
            panic!("a pattern of bodies");
        };
        assert!(!std::mem::replace(new_body, true));
        assert_eq!(step, commanded);
    }
}

#[test]
fn a_combine_is_the_same() {
    for (mode, wire) in [("cmode:join", "add"), ("cmode:intersect", "intersect")] {
        let mut part = two_plates();
        let [target, tool] = [1, 3].map(|at| data(&part).steps()[at].id);
        let dialog = |part: &mut WorkspaceHarness| {
            let dialog = ["add:combine", "part:0", "part:1", mode, "keeptools"];
            dialog.iter().for_each(|message| part.msg(message));
        };
        let (step, commanded, after) = both_planned(&mut part, dialog, |_, _| {
            json!({"action": "combine", "target_step": target, "tool_steps": [tool],
                "mode": wire, "keep_tools": true})
        });
        assert_eq!(step, commanded, "{mode}");
        // The plates lie apart, so they share nothing.
        assert_eq!(complaint(&after, &commanded).is_some(), wire == "intersect");
    }
}

#[test]
fn a_move_and_a_scale_of_a_body_are_the_same() {
    let mut part = fillets::block();
    let dialog = ["add:move", "value:x=5", "value:z=-3"];
    let (step, commanded) = both(
        &mut part,
        &dialog,
        |part| json!({"action": "move", "body_step": part.steps()[1].id, "translation_mm": [5, 0, -3]}),
    );
    assert_eq!(step, commanded);

    for (about, center) in [
        ("scaleabout:bodies", "bodies"),
        ("scaleabout:origin", "origin"),
    ] {
        let mut part = fillets::block();
        let dialog = ["add:scale", about, "value:2"];
        let (step, commanded) = both(&mut part, &dialog, |part| {
            json!({"action": "scale", "body_steps": [part.steps()[1].id], "center": center,
                "factor": 2})
        });
        assert_eq!(step, commanded, "{about}");
    }
}

#[test]
fn a_round_sweep_is_the_same_but_for_what_the_dialog_keeps_for_a_sketched_profile() {
    let mut part = WorkspaceHarness::part();
    for message in ["add:sketch", "plane:xz", "tool:line"] {
        part.msg(message);
    }
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 0.0);
    for message in ["escape", "finish", "view:front", "fit", "add:pipe"] {
        part.msg(message);
    }
    part.click_world([20.0, 0.0, 0.0]);
    let before = data(&part);
    let sketch = before.steps()[0].clone();
    let ModelingOperation::Sketch(drawn) = &sketch.operation else {
        panic!("a sketch");
    };
    let line = drawn.entities[0].0;
    let dialog = ["value:diameter=8", "emode:newbody"];
    let (step, mut commanded) = both(&mut part, &dialog, |_| {
        json!({"action": "sweep", "mode": "new_body", "path_sketch": sketch.id, "path": [line],
            "profile": {"kind": "round", "diameter_mm": 8}})
    });
    let ModelingOperation::Sweep(command) = &mut commanded.operation else {
        panic!("a sweep");
    };
    assert_eq!(
        (command.chain, command.profile_sketch),
        (false, Uuid::nil())
    );
    assert_eq!(command.regions, RegionSelection::All);
    command.chain = true;
    command.profile_sketch = sketch.id;
    command.regions = RegionSelection::Regions(Vec::new());
    assert_eq!(step, commanded);
}
