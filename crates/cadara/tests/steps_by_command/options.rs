//! What Extrude, Revolve, Fillet and Chamfer take besides one size, against their dialogs.
use super::{both, both_shapes, data, fillets, near, picking_all, refusal, volume};
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::revolve::RevolveExtent;
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, Step};
use modeling_module::tool::chamfer;
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

fn send(part: &mut WorkspaceHarness, messages: &[&str]) {
    messages.iter().for_each(|message| part.msg(message));
}

/// A 60 x 40 x 20 mm block with a 10 x 10 mm rectangle 5 mm below it.
fn block_over_a_sketch() -> WorkspaceHarness {
    let mut part = fillets::block();
    let messages = ["add:datum", "plane:xy", "value:-5", "accept", "row:2"];
    send(&mut part, &messages);
    send(&mut part, &["add:sketch", "tool:rect"]);
    part.click_sketch(10.0, 10.0);
    part.click_sketch(20.0, 20.0);
    part.msg("finish");
    part
}

#[test]
fn an_extrude_without_a_depth_is_the_same() {
    let block = 60.0 * 40.0 * 20.0;
    for (extent, end, changed) in [
        ("extent:through", json!({"kind": "through"}), -100.0 * 20.0),
        ("extent:tonext", json!({"kind": "next"}), 100.0 * 5.0),
    ] {
        let mut part = block_over_a_sketch();
        let mode = if changed < 0.0 { "subtract" } else { "add" };
        let press = format!("emode:{mode}");
        let (step, commanded) = both(
            &mut part,
            &["add:extrude", extent, &press],
            |part| json!({"action": "extrude", "sketch": part.steps()[3].id, "mode": mode, "end": end}),
        );
        assert_eq!(picking_all(step), commanded, "{extent}");
        let built = volume(&data(&part));
        assert!((built - block - changed).abs() < 1e-3, "{built}");
    }
}

/// Raises a rectangle on XY by `height`.
fn raise(part: &mut WorkspaceHarness, min: [f64; 2], max: [f64; 2], height: f64) {
    send(part, &["add:sketch", "plane:xy", "tool:rect"]);
    part.click_sketch(min[0], min[1]);
    part.click_sketch(max[0], max[1]);
    let height = format!("value:{height}");
    let messages = ["finish", "add:extrude", "emode:add", &height, "accept"];
    send(part, &messages);
}

/// A base with a wall 40 mm high on the left and one `right` mm high on the right, and a circle
/// between them that faces the right one at a height of 25 mm.
fn between_walls(right: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    raise(&mut part, [-40.0, -20.0], [40.0, 20.0], 6.0);
    raise(&mut part, [-40.0, -20.0], [-32.0, 20.0], 40.0);
    raise(&mut part, [28.0, -20.0], [40.0, 20.0], right);
    send(&mut part, &["add:sketch", "plane:yz", "tool:circle"]);
    part.click_sketch(0.0, 25.0);
    part.click_sketch(4.0, 25.0);
    part.msg("finish");
    part
}

/// Accept of the dialog keeps the side the step landed on, and so does the command.
#[test]
fn a_cut_to_next_stays_in_its_wall_as_the_other_one_grows() {
    let base = 80.0 * 40.0 * 6.0;
    let wall = |thick: f64, height: f64| thick * 40.0 * (height - 6.0);
    let hole = |thick: f64| std::f64::consts::PI * 16.0 * thick;
    let grown = base + wall(8.0, 40.0) + wall(12.0, 40.0);
    for (right, flip, extent, left) in [
        // Only the left wall is high enough, so the cut turns to it.
        (
            15.0,
            false,
            ExtrudeExtent::UpToNextBackward,
            grown - hole(8.0),
        ),
        (40.0, false, ExtrudeExtent::UpToNext, grown - hole(12.0)),
        (
            40.0,
            true,
            ExtrudeExtent::UpToNextBackward,
            grown - hole(8.0),
        ),
    ] {
        let mut part = between_walls(right);
        let mut dialog = vec!["add:extrude", "emode:subtract", "extent:tonext"];
        dialog.extend(flip.then_some("flip"));
        let dialog = |part: &mut WorkspaceHarness| send(part, &dialog);
        let sketch = data(&part).steps()[6].id;
        let (mut step, commanded, mut after) = both_shapes(&mut part, dialog, |_, _| {
            json!({"action": "extrude", "sketch": sketch, "mode": "subtract",
                "end": {"kind": "next", "flip": flip}})
        });
        // The dialog gives the number of a part that joined another one again.
        step.part_number = commanded.part_number;
        let ModelingOperation::Extrude(extrude) = &commanded.operation else {
            panic!("an Extrude step");
        };
        assert_eq!(extrude.extent, extent);
        assert_eq!(picking_all(step), commanded);

        let wall = after.steps()[5].id;
        let depth = ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth: 40.0 });
        after.apply(ModelingTransaction::Edit {
            step_id: wall,
            change: ModelingChange::Extrude(depth),
        });
        let built = volume(&after);
        assert!((built - left).abs() < 1e-1, "{right} {flip}: {built}");
    }
}

#[test]
fn an_extrude_to_a_datum_is_the_same() {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:datum", "plane:xy", "value:25", "accept"]);
    send(&mut part, &["add:sketch", "plane:xy", "tool:rect"]);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(10.0, 10.0);
    part.msg("finish");
    let dialog = ["add:extrude", "extent:toface", "row:0", "emode:newbody"];
    let (step, commanded) = both(&mut part, &dialog, |part| {
        let [datum, sketch] = [0, 1].map(|at| part.steps()[at].id);
        json!({"action": "extrude", "sketch": sketch, "mode": "new_body",
            "end": {"kind": "datum", "step": datum}})
    });
    let ModelingOperation::Extrude(extrude) = &commanded.operation else {
        panic!("an Extrude step");
    };
    assert!(matches!(extrude.extent, ExtrudeExtent::UpToDatum(_)));
    assert_eq!(picking_all(step), commanded);
    let built = volume(&data(&part));
    assert!((built - 2500.0).abs() < 1e-6, "{built}");
}

#[test]
fn an_extrude_to_a_face_is_the_same() {
    let mut part = fillets::block();
    send(&mut part, &["add:sketch", "plane:xy", "tool:rect"]);
    part.click_sketch(70.0, 10.0);
    part.click_sketch(80.0, 20.0);
    send(&mut part, &["finish", "view:top", "fit"]);
    let sketch = data(&part).steps()[2].id;
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world([75.0, 15.0, 0.0]);
        send(part, &["add:extrude", "extent:toface"]);
        part.click_world([15.0, 12.0, 20.0]);
        part.msg("emode:newbody");
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Extrude(extrude) = &step.operation else {
            panic!("an Extrude step");
        };
        let ExtrudeExtent::UpToFace(face) = &extrude.extent else {
            panic!("it ends on a face, not {:?}", extrude.extent);
        };
        json!({"action": "extrude", "sketch": sketch, "mode": "new_body",
            "end": {"kind": "face", "face": pick(face)}})
    });
    assert_eq!(picking_all(step), commanded);
    let built = volume(&after);
    assert!((built - 48_000.0 - 2000.0).abs() < 1e-3, "{built}");
}

/// A 20 x 10 mm rectangle and a line 10 mm beside it.
fn beside_a_line() -> (WorkspaceHarness, [Uuid; 2]) {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xy", "tool:line"]);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(0.0, 30.0);
    send(&mut part, &["escape", "tool:rect"]);
    part.click_sketch(10.0, 0.0);
    part.click_sketch(30.0, 10.0);
    send(&mut part, &["finish", "view:top", "fit"]);
    let sketch = data(&part).steps()[0].clone();
    let ModelingOperation::Sketch(drawn) = &sketch.operation else {
        panic!("a sketch");
    };
    let line = drawn.entities.iter();
    let mut line = line.filter(|(_, e)| matches!(e, SketchEntity::Line { .. }));
    let first = line.next().expect("the axis was drawn first").0;
    (part, [sketch.id, first])
}

#[test]
fn a_revolve_around_a_line_to_two_sides_is_the_same() {
    let (mut part, [sketch, line]) = beside_a_line();
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world([20.0, 5.0, 0.0]);
        send(part, &["add:revolve", "field:axis"]);
        part.click_world([0.0, 20.0, 0.0]);
        let messages = [
            "emode:newbody",
            "value:angle=90",
            "rextent:twosides",
            "value:second_angle=45",
        ];
        send(part, &messages);
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |_, _| {
        json!({"action": "revolve", "sketch": sketch, "mode": "new_body", "angle_deg": 90,
            "second_angle_deg": 45, "around": {"kind": "line", "sketch": sketch, "line": line}})
    });
    let ModelingOperation::Revolve(revolve) = &commanded.operation else {
        panic!("a Revolve step");
    };
    assert!(matches!(revolve.extent, RevolveExtent::TwoSides { .. }));
    assert_eq!(picking_all(step), commanded);
    let turned = 200.0 * 135f64.to_radians() * 20.0;
    let built = volume(&after);
    assert!((built - turned).abs() < 1e-3, "{built}");
}

#[test]
fn a_fillet_with_two_radii_is_the_same_but_for_the_id_of_its_set() {
    let mut part = fillets::block();
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world(fillets::FRONT);
        send(part, &["add:fillet", "value:3", "addradius"]);
        part.click_world(fillets::BACK);
        part.msg("value:set_2_radius=5");
    };
    let (mut step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Fillet(fillet) = &step.operation else {
            panic!("a Fillet step");
        };
        let mut edges = |place| -> Value {
            let held = fillet.edges_of_set(place).expect("the set is there");
            assert_eq!(held.len(), 1);
            held.iter().map(&mut *pick).collect()
        };
        let [first, second] = [0, 1].map(&mut edges);
        json!({"action": "fillet", "edges": first, "radius_mm": 3,
            "more_sets": [{"edges": second, "radius_mm": 5}]})
    });
    let (ModelingOperation::Fillet(held), ModelingOperation::Fillet(command)) =
        (&mut step.operation, &commanded.operation)
    else {
        panic!("two Fillet steps");
    };
    held.more_sets[0].id = command.more_sets[0].id;
    assert_eq!(step, commanded);
    let corner = 1.0 - std::f64::consts::FRAC_PI_4;
    let cut = 60.0 * corner * (9.0 + 25.0);
    assert!((volume(&after) - 48_000.0 + cut).abs() < 1e-3);
}

#[test]
fn an_uneven_chamfer_is_the_same() {
    for (messages, second, flip) in [
        (
            &["chamfertype:two", "value:distance_2=5"][..],
            json!({"kind": "distance", "distance_mm": 5}),
            false,
        ),
        (
            &["chamfertype:angle", "value:angle=30", "flip"],
            json!({"kind": "angle", "angle_deg": 30}),
            true,
        ),
    ] {
        let mut part = fillets::block();
        part.click_world(fillets::FRONT);
        let dialog = |part: &mut WorkspaceHarness| {
            send(part, &["add:chamfer", "value:3"]);
            send(part, messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let ModelingOperation::Chamfer(held) = &step.operation else {
                panic!("a Chamfer step");
            };
            let edges = chamfer::edges(held);
            json!({"action": "chamfer", "edges": edges.iter().map(pick).collect::<Vec<_>>(),
                "distance_mm": 3, "second": second, "flip": flip})
        });
        let sides = |step: &Step| match &step.operation {
            ModelingOperation::Chamfer(chamfer) => chamfer.uneven.clone().expect("it is uneven"),
            other => panic!("a Chamfer step, not {other:?}"),
        };
        let (dialog, command) = (sides(&step), sides(&commanded));
        assert_eq!((dialog.size, dialog.flip), (command.size, command.flip));
        assert_eq!(command.sides.len(), 1);
        assert_eq!(step, commanded, "{messages:?}");
        assert!(volume(&after) < 48_000.0);
    }
}

#[test]
fn ends_and_axes_the_dialogs_do_not_take_are_refused() {
    let (part, [sketch, _]) = beside_a_line();
    let gone = refusal(&part, |_, _| {
        json!({"action": "extrude", "sketch": sketch, "mode": "new_body",
            "end": {"kind": "datum", "step": sketch}})
    });
    assert_eq!(gone, "Use a datum plane step of this Part.");
    for (input, value) in [("symmetric", json!(true)), ("taper_deg", json!(5))] {
        let both = refusal(&part, |_, _| {
            let mut command = json!({"action": "extrude", "sketch": sketch, "mode": "new_body",
                "end": {"kind": "through"}});
            command[input] = value;
            command
        });
        assert!(
            both.starts_with("An Extrude with an end goes one way"),
            "{both}"
        );
    }

    let block = fillets::block();
    let edges = refusal(&block, |model, pick| {
        let edge = |at| pick_edge(model, at);
        let [first, second] = [fillets::FRONT, fillets::BACK].map(edge);
        json!({"action": "fillet", "edges": [pick(&first)], "radius_mm": 3,
            "more_sets": [{"edges": [pick(&second)], "radius_mm": 0}]})
    });
    assert_eq!(edges, "This feature has an out of range input.");
}

/// The top edge along X with the point `at`.
fn pick_edge(model: &BuiltModel, at: [f64; 3]) -> TopoRef {
    near(model, SubshapeKind::Edge, [30.0, at[1], at[2]])
}
