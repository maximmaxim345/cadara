//! The commands that change picked faces against their dialogs.
use super::{both_shapes, data, fillets, near, refusal, volume};
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::pattern::AxisRef;
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::tool::inputs::StepInput;
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use serde_json::{json, Value};

const TOP: [f64; 3] = [15.0, 12.0, 20.0];
/// On the front and the right face of the block, seen from an angle.
const FRONT: [f64; 3] = [20.0, 0.0, 10.0];
const RIGHT: [f64; 3] = [60.0, 15.0, 8.0];
/// The floor of the pocket, which [`pocketed`] shows from below.
const FLOOR: [f64; 3] = [15.0, 12.0, 4.0];
const BLOCK: f64 = 48_000.0;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-5
}

/// The block seen from an angle.
fn block() -> WorkspaceHarness {
    let mut part = fillets::block();
    part.msg("view:iso");
    part.msg("fit");
    part
}

/// The block with a 10 x 8 mm pocket 4 mm deep in its bottom, seen from below.
fn pocketed() -> WorkspaceHarness {
    let mut part = fillets::block();
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        part.msg(message);
    }
    part.click_sketch(10.0, 8.0);
    part.click_sketch(20.0, 16.0);
    for message in [
        "finish",
        "add:extrude",
        "value:4",
        "emode:subtract",
        "accept",
        "view:bottom",
        "fit",
    ] {
        part.msg(message);
    }
    part
}

fn held(step: &Step) -> &[TopoRef] {
    StepInput::of(&step.operation, false)[0].held(&step.operation)
}

/// Clicks the `clicks`, opens the dialog and fills it with `messages`, then checks that the command
/// `inputs`, with every face the step holds unless it says `faces` itself, makes the same step and
/// leaves `expected` mm³.
fn same(
    mut part: WorkspaceHarness,
    clicks: &[[f64; 3]],
    messages: &[&str],
    inputs: &Value,
    expected: f64,
) {
    let dialog = |part: &mut WorkspaceHarness| {
        clicks.iter().for_each(|at| part.click_world(*at));
        messages.iter().for_each(|message| part.msg(message));
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let mut command = inputs.clone();
        let picked = held(step).iter().take(clicks.len());
        command["faces"] = picked.map(pick).collect();
        command
    });
    assert_eq!(step, commanded, "{messages:?}");
    let left = volume(&after);
    assert!(close(left, expected), "{messages:?} left {left}");
}

#[test]
fn a_deleted_pocket_is_the_same() {
    same(
        pocketed(),
        &[FLOOR],
        &["add:deleteface"],
        &json!({"action": "delete_face", "connected": true}),
        BLOCK,
    );
}

#[test]
fn offset_faces_are_the_same() {
    for (offset, expected) in [(2.0, 52_800.0), (-5.0, 36_000.0)] {
        same(
            block(),
            &[TOP],
            &["add:offsetface", &format!("value:{offset}")],
            &json!({"action": "offset_face", "offset_mm": offset}),
            expected,
        );
    }
}

#[test]
fn thickened_faces_are_the_same() {
    for (messages, inputs, expected) in [
        (
            &["add:thicken", "value:3"][..],
            json!({"mode": "add"}),
            55_200.0,
        ),
        (
            &["add:thicken", "value:3", "side:inside", "emode:subtract"],
            json!({"mode": "subtract", "inside": true}),
            40_800.0,
        ),
        (
            &["add:thicken", "emode:newbody", "value:3"],
            json!({"mode": "new_body"}),
            55_200.0,
        ),
    ] {
        let mut inputs = inputs;
        inputs["action"] = json!("thicken");
        inputs["thickness_mm"] = json!(3);
        same(block(), &[TOP], messages, &inputs, expected);
    }
}

#[test]
fn several_faces_at_once_are_the_same() {
    same(
        block(),
        &[TOP, FRONT],
        &["add:thicken", "value:3"],
        &json!({"action": "thicken", "mode": "add", "thickness_mm": 3}),
        BLOCK + 60.0 * 40.0 * 3.0 + 60.0 * 20.0 * 3.0 + 60.0 * 9.0,
    );
    let lean = 5f64.to_radians().tan();
    same(
        block(),
        &[RIGHT, FRONT],
        &["add:draft", "plane:xy", "value:angle=5"],
        &json!({"action": "draft", "angle_deg": 5,
            "neutral": {"kind": "origin", "plane": "xy"}}),
        BLOCK - 100.0 * 200.0 * lean + lean * lean * 8000.0 / 3.0,
    );
}

#[test]
fn moved_faces_are_the_same() {
    same(
        block(),
        &[TOP],
        &["add:moveface", "value:-2.5"],
        &json!({"action": "move_face", "connected": true,
            "movement": {"kind": "along", "distance_mm": -2.5}}),
        42_000.0,
    );
    same(
        block(),
        &[RIGHT],
        &["add:moveface", "axis:x", "value:5"],
        &json!({"action": "move_face", "connected": true, "movement": {"kind": "along",
            "direction": {"kind": "origin", "axis": "x"}, "distance_mm": 5}}),
        52_000.0,
    );
}

#[test]
fn a_moved_pocket_is_the_same() {
    let mut part = pocketed();
    let dialog = |part: &mut WorkspaceHarness| {
        // The dialog takes the picked face alone until Connected faces is on.
        part.msg("add:moveface");
        part.msg("connected");
        part.click_world(FLOOR);
        part.msg("axis:x");
        part.msg("value:6");
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        json!({"action": "move_face", "faces": [pick(&held(step)[0])], "connected": true,
            "movement": {"kind": "along", "direction": {"kind": "origin", "axis": "x"},
                "distance_mm": 6}})
    });
    assert_eq!(held(&step).len(), 5);
    assert_eq!(step, commanded);
    // It moves whole and leaves the volume as it was.
    assert!(close(volume(&after), BLOCK - 320.0));
}

#[test]
fn a_face_turned_around_an_edge_is_the_same() {
    let mut part = block();
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world(FRONT);
        part.msg("add:moveface");
        part.msg("mtype:turn");
        part.click_world(fillets::FRONT);
        part.msg("value:10");
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::MoveFace(moved) = &step.operation else {
            panic!("a Move face step");
        };
        let axis = moved.axis.as_ref().map(|axis| &axis.reference);
        let Some(AxisRef::Edge(edge)) = axis else {
            panic!("it turns around an edge, not {axis:?}");
        };
        json!({"action": "move_face", "faces": [pick(&moved.faces[0])], "movement":
            {"kind": "turn", "axis": {"kind": "edge", "edge": pick(edge)}, "angle_deg": 10}})
    });
    assert_eq!(step, commanded);
    let turned = 60.0 * 200.0 * 10f64.to_radians().tan();
    let change = (volume(&after) - BLOCK).abs();
    assert!(close(change, turned), "{change}");
}

#[test]
fn drafted_faces_are_the_same() {
    let wedge = 40.0 * 200.0 * 5f64.to_radians().tan();
    let xy = json!({"kind": "origin", "plane": "xy"});
    for (messages, inputs, expected) in [
        (
            &["add:draft", "plane:xy", "value:angle=5"][..],
            json!({"angle_deg": 5}),
            BLOCK - wedge,
        ),
        (
            &["add:draft", "plane:xy", "value:angle=5", "flip"],
            json!({"angle_deg": 5, "flip": true}),
            BLOCK + wedge,
        ),
    ] {
        let mut inputs = inputs;
        inputs["action"] = json!("draft");
        inputs["neutral"] = xy.clone();
        same(block(), &[RIGHT], messages, &inputs, expected);
    }

    let mut part = block();
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world(RIGHT);
        for message in ["add:draft", "field:plane"] {
            part.msg(message);
        }
        part.click_world(TOP);
        part.msg("value:angle=5");
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Draft(draft) = &step.operation else {
            panic!("a Draft step");
        };
        let Some(SketchPlane::Face { reference, .. }) = &draft.neutral else {
            panic!("the neutral plane is a face, not {:?}", draft.neutral);
        };
        json!({"action": "draft", "faces": [pick(&draft.faces[0])], "angle_deg": 5,
            "neutral": {"kind": "face", "face": pick(reference)}})
    });
    assert_eq!(step, commanded);
    let left = volume(&after);
    assert!(close(left, BLOCK + wedge), "{left}");
}

#[test]
fn face_commands_take_datums_and_sketch_lines() {
    let mut part = fillets::block();
    for message in ["add:datum", "plane:xy", "value:10", "accept"] {
        part.msg(message);
    }
    for message in ["add:sketch", "plane:xy", "tool:line"] {
        part.msg(message);
    }
    part.click_sketch(0.0, -10.0);
    part.click_sketch(30.0, -10.0);
    part.msg("finish");
    let steps = data(&part).steps().to_vec();
    let [_, _, datum, sketch] = steps.as_slice() else {
        panic!("a block, a datum and a sketch");
    };
    let ModelingOperation::Sketch(drawn) = &sketch.operation else {
        panic!("a sketch");
    };
    let line = drawn.entities[0].0;
    let model = data(&part).build();
    let (view, shapes) = (part.view().clone(), super::Shapes::of(&part));
    for (at, input, expected) in [
        (
            [60.0, 20.0, 10.0],
            json!({"action": "draft", "angle_deg": 5,
                "neutral": {"kind": "datum", "step": datum.id}}),
            BLOCK,
        ),
        (
            [60.0, 20.0, 10.0],
            json!({"action": "move_face", "movement": {"kind": "along", "distance_mm": 5,
                "direction": {"kind": "line", "sketch": sketch.id, "line": line}}}),
            52_000.0,
        ),
        (
            [30.0, 20.0, 20.0],
            json!({"action": "move_face", "movement": {"kind": "along", "distance_mm": 5,
                "direction": {"kind": "datum", "step": datum.id}}}),
            60_000.0,
        ),
    ] {
        let mut keys = std::collections::BTreeMap::new();
        let mut command = input;
        let face = near(&model, SubshapeKind::Face, at);
        command["name"] = json!("Step");
        command["faces"] = json!([shapes.pick(&view, &face, &mut keys)]);
        let edit = serde_json::from_value(command).expect("the command is well formed");
        let planned = shapes.plan(&view, &edit, uuid::Uuid::new_v4(), &keys);
        let mut changed = data(&part);
        for write in planned.expect("the command is accepted") {
            module::DataSection::apply(&mut changed, write);
        }
        let left = volume(&changed);
        assert!(close(left, expected), "{edit:?} left {left}");
    }
}

#[test]
fn a_face_step_the_dialog_refuses_is_refused_in_its_words() {
    let mut part = block();
    part.msg("view:top");
    part.click_world(TOP);
    for message in ["add:hole", "value:diameter=10", "hextent:all", "accept"] {
        part.msg(message);
    }
    let right = |model: &_| near(model, SubshapeKind::Face, [60.0, 20.0, 10.0]);
    let of = |command: Value| {
        refusal(&part, |model, pick| {
            let mut command = command;
            command["faces"] = json!([pick(&right(model))]);
            command
        })
    };
    for angle in [0.0, 0.005] {
        assert_eq!(
            of(json!({"action": "draft", "angle_deg": angle,
                "neutral": {"kind": "origin", "plane": "xy"}})),
            "Enter 0.01 to 89 deg in either direction, like 3 deg or -5 deg."
        );
    }
    assert!(modeling_module::number::Number::DraftAngle.accepts(0.01));
    let wall = |model: &_| near(model, SubshapeKind::Face, [15.0, 12.0, 10.0]);
    let round = refusal(&part, |model, pick| {
        json!({"action": "draft", "angle_deg": 5, "faces": [pick(&right(model))],
            "neutral": {"kind": "face", "face": pick(&wall(model))}})
    });
    assert_eq!(round, "Pick the neutral plane.");
    let twice = refusal(&part, |model, pick| {
        let face = right(model);
        json!({"action": "delete_face", "faces": [pick(&face), pick(&face)]})
    });
    let why = "The same face or edge is picked twice";
    assert!(twice.starts_with(why), "{twice}");
    // The dialog has no Connected faces for more than one pick.
    let connected = refusal(&part, |model, pick| {
        let faces = json!([pick(&wall(model)), pick(&right(model))]);
        json!({"action": "delete_face", "faces": faces, "connected": true})
    });
    assert_eq!(
        connected,
        "Pick one face with connected, or every face without it."
    );
}
