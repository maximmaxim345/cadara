//! The Hole command against its dialog.
use super::{after, both_shapes, data, fillets, near, refusal, volume};
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use serde_json::{json, Value};

const TOP: [f64; 3] = [15.0, 12.0, 20.0];

fn hole(step: &Step) -> &Hole {
    match &step.operation {
        ModelingOperation::Hole(hole) => hole,
        other => panic!("expected a hole, got {other:?}"),
    }
}

/// The input of a command that places a hole where the dialog's is.
fn place(hole: &Hole, pick: &mut dyn FnMut(&TopoRef) -> Value) -> Value {
    if let Some(points) = &hole.points {
        return json!({"kind": "points", "sketch": points.sketch, "points": points.points});
    }
    if let Some(edge) = &hole.concentric {
        return json!({"kind": "edge", "edge": pick(edge)});
    }
    let SketchPlane::Face {
        reference,
        frame_hint,
    } = &hole.plane
    else {
        panic!("the hole sits on no face: {hole:?}");
    };
    let edges = hole.references.iter();
    let edges = edges.map(|held| json!({"edge": pick(&held.edge), "distance_mm": held.distance}));
    let edges: Vec<_> = edges.collect();
    json!({"kind": "face", "face": pick(reference), "at_mm": frame_hint.origin_hint,
        "from_edges": edges})
}

/// Fills a Hole dialog after a click on the top of the block with `messages`, then checks that a
/// command with `inputs` makes the same hole and that the hole takes `removed` mm³ away.
fn same_in_the_top(messages: &[&str], inputs: &Value, removed: std::ops::Range<f64>) {
    let mut part = fillets::block();
    let before = volume(&data(&part));
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world(TOP);
        part.msg("add:hole");
        messages.iter().for_each(|message| part.msg(message));
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let mut command = inputs.clone();
        command["action"] = json!("hole");
        command["place"] = place(hole(step), pick);
        command
    });
    assert_eq!(step, commanded, "{messages:?}");
    let cut = before - volume(&after);
    assert!(removed.contains(&cut), "{messages:?} cut {cut}");
}

#[test]
fn a_blind_hole_is_the_same() {
    same_in_the_top(
        &["value:diameter=8", "value:depth=12"],
        &json!({"shape": {"kind": "round", "diameter_mm": 8},
            "end": {"kind": "blind", "depth_mm": 12}}),
        603.0..690.0,
    );
    same_in_the_top(
        &["value:diameter=8", "value:depth=12", "htip:flat"],
        &json!({"shape": {"kind": "round", "diameter_mm": 8},
            "end": {"kind": "blind", "depth_mm": 12, "flat": true}}),
        603.0..603.4,
    );
}

#[test]
fn a_hole_with_a_head_is_the_same() {
    same_in_the_top(
        &[
            "hextent:all",
            "value:diameter=6",
            "htype:counterbore",
            "value:counterbore_diameter=12",
            "value:counterbore_depth=5",
        ],
        &json!({"shape": {"kind": "round", "diameter_mm": 6},
            "head": {"kind": "counterbore", "diameter_mm": 12, "depth_mm": 5},
            "end": {"kind": "through"}}),
        989.0..990.0,
    );
    same_in_the_top(
        &["hextent:all", "value:diameter=6", "htype:countersink"],
        &json!({"shape": {"kind": "round", "diameter_mm": 6},
            "head": {"kind": "countersink"}, "end": {"kind": "through"}}),
        566.0..800.0,
    );
}

#[test]
fn a_hole_for_a_part_to_buy_is_the_same() {
    for (messages, shape) in [
        (
            &["hsize:m5"][..],
            json!({"standard": "metric_screw", "size": "M5"}),
        ),
        (
            &["hsize:m5", "hfit:close"],
            json!({"standard": "metric_screw", "size": "M5", "fit": "close"}),
        ),
        (
            &["hsize:m5", "hfit:loose"],
            json!({"standard": "metric_screw", "size": "M5", "fit": "loose"}),
        ),
        (
            &["hsize:m5", "hfit:tap", "hthread:on"],
            json!({"standard": "metric_screw", "size": "M5", "fit": "tapped"}),
        ),
        (
            &["hsize:m3x5.7"],
            json!({"standard": "heat_set_insert", "size": "M3 x 5.7"}),
        ),
        (
            &["hsize:4mm"],
            json!({"standard": "wood_screw", "size": "4 mm"}),
        ),
        (
            &["hsize:m3nut"],
            json!({"standard": "hex_nut", "size": "M3"}),
        ),
        (
            &["hsize:5x4.5mm"],
            json!({"standard": "d_shaft", "size": "5 x 4.5 mm"}),
        ),
    ] {
        let mut shape = shape;
        shape["kind"] = json!("sized");
        let inputs = json!({"shape": shape, "end": {"kind": "blind"}});
        same_in_the_top(messages, &inputs, 10.0..1000.0);
    }
}

#[test]
fn a_pocket_is_the_same() {
    same_in_the_top(
        &[
            "htype:hexagon",
            "hsize:custom",
            "value:across_flats=9",
            "value:depth=6",
        ],
        &json!({"shape": {"kind": "hexagon", "across_flats_mm": 9},
            "end": {"kind": "blind", "depth_mm": 6}}),
        420.0..422.0,
    );
    same_in_the_top(
        &[
            "htype:dshaft",
            "hsize:custom",
            "value:diameter=6",
            "value:across_flat=5.5",
            "value:depth=6",
        ],
        &json!({"shape": {"kind": "d_shaft", "diameter_mm": 6, "across_flat_mm": 5.5},
            "end": {"kind": "blind", "depth_mm": 6}}),
        150.0..169.7,
    );
}

#[test]
fn a_hole_from_edges_is_the_same() {
    let mut part = fillets::block();
    let dialog = |part: &mut WorkspaceHarness| {
        part.click_world(TOP);
        part.msg("add:hole");
        part.msg("field:references");
        part.click_world(fillets::FRONT);
        part.click_world(fillets::RIGHT);
        for message in ["value:from_edge_1=7", "value:from_edge_2=9", "hextent:all"] {
            part.msg(message);
        }
    };
    let (mut step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        json!({"action": "hole", "place": place(hole(step), pick),
            "shape": {"kind": "round", "diameter_mm": 5}, "end": {"kind": "through"}})
    });
    assert_eq!(hole(&step).references.len(), 2);
    // The click lies where the picture is sharp to a few nm, the point of the command exactly.
    let center = hole(&commanded).centers[0];
    if let ModelingOperation::Hole(hole) = &mut step.operation {
        let held = &mut hole.centers[0];
        assert!((held.x - center.x).hypot(held.y - center.y) < 1e-5);
        *held = center;
    }
    assert_eq!(step, commanded);
    volume(&after);
}

#[test]
fn a_hole_to_a_face_and_one_following_a_round_edge_are_the_same() {
    let mut part = fillets::block();
    part.click_world(TOP);
    for message in [
        "add:hole",
        "value:diameter=10",
        "value:depth=8",
        "htip:flat",
        "accept",
    ] {
        part.msg(message);
    }
    let dialog = |part: &mut WorkspaceHarness| {
        part.msg("add:hole");
        part.click_world([20.0, 12.0, 20.0]);
        for message in ["value:diameter=4", "hextent:toface", "view:bottom", "fit"] {
            part.msg(message);
        }
        part.click_world([40.0, 30.0, 0.0]);
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ExtrudeExtent::UpToFace(face) = &hole(step).extent else {
            panic!("the hole ends on no face: {step:?}");
        };
        json!({"action": "hole", "place": place(hole(step), pick),
            "shape": {"kind": "round", "diameter_mm": 4},
            "end": {"kind": "face", "face": pick(face)}})
    });
    assert!(hole(&step).concentric.is_some());
    assert_eq!(step, commanded);
    volume(&after);
}

#[test]
fn a_hole_at_sketch_points_drills_to_a_datum() {
    let mut part = fillets::block();
    for message in ["add:datum", "plane:xy", "value:10", "accept"] {
        part.msg(message);
    }
    for message in ["add:sketch", "plane:xy", "tool:point"] {
        part.msg(message);
    }
    part.click_sketch(15.0, 12.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    let datum = data(&part).steps()[2].id;
    let sketch = data(&part).steps()[3].clone();
    let ModelingOperation::Sketch(drawn) = &sketch.operation else {
        panic!("a sketch");
    };
    let points: Vec<_> = drawn.points.iter().map(|(id, _)| *id).collect();
    assert_eq!(points.len(), 2);
    let sketch = sketch.id;
    let before = volume(&data(&part));
    let command = json!({"action": "hole", "name": "Hole",
        "place": {"kind": "points", "sketch": sketch, "points": points},
        "shape": {"kind": "round", "diameter_mm": 5}, "end": {"kind": "datum", "step": datum},
        "flip": true});
    let drilled = after(&part, &command);
    let on: Vec<_> = drilled.steps().iter().collect();
    let hole = hole(on[4]);
    assert_eq!(hole.extent, ExtrudeExtent::UpToDatum(datum));
    assert_eq!(hole.points.as_ref().map(|p| p.points.len()), Some(2));
    let cut = before - volume(&drilled);
    assert!((392.0..393.0).contains(&cut), "{cut}");
}

#[test]
fn a_hole_the_dialog_refuses_is_refused_in_its_words() {
    let part = fillets::block();
    let top = |model: &BuiltModel| near(model, SubshapeKind::Face, [30.0, 20.0, 20.0]);
    let command = |place: Value, shape: Value| json!({"action": "hole", "place": place, "shape": shape, "end": {"kind": "blind"}});
    let round = |diameter: f64| json!({"kind": "round", "diameter_mm": diameter});
    let on_top = |at: [f64; 3], shape: Value| {
        refusal(&part, |model, pick| {
            let place = json!({"kind": "face", "face": pick(&top(model)), "at_mm": at});
            command(place, shape)
        })
    };
    assert_eq!(
        on_top(TOP, round(0.0)),
        "Enter a length above 0, like 2 or 0.5 mm."
    );
    let beside = "The point does not lie on the face. Read the face and its edges again.";
    assert_eq!(on_top([15.0, 12.0, 19.0], round(5.0)), beside);
    assert_eq!(on_top([-15.0, 12.0, 20.0], round(5.0)), beside);
    let sized = json!({"kind": "sized", "standard": "metric_screw", "size": "M9"});
    let sizes = on_top(TOP, sized);
    assert!(sizes.contains("M8, M10"), "{sizes}");

    let straight = refusal(&part, |model, pick| {
        let edge = near(model, SubshapeKind::Edge, fillets::FRONT);
        command(json!({"kind": "edge", "edge": pick(&edge)}), round(5.0))
    });
    assert_eq!(
        straight,
        "Pick a flat face, a cylinder or sketch points for the hole."
    );
}

#[test]
fn a_hole_on_a_cylinder_is_the_same() {
    let mut part = WorkspaceHarness::part();
    for message in ["add:sketch", "plane:xy", "tool:circle"] {
        part.msg(message);
    }
    part.click_sketch(0.0, 0.0);
    part.click_sketch(10.0, 0.0);
    for message in ["finish", "add:extrude", "value:40", "accept"] {
        part.msg(message);
    }
    let near = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    let dialog = |part: &mut WorkspaceHarness| {
        part.msg("add:hole");
        part.click_world([near, -near, 30.0]);
        part.msg("hextent:all");
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let on = hole(step).on_cylinder().expect("it sits on a cylinder");
        let (angle, height) = (on.angle, 40.0 - on.distance);
        json!({"action": "hole", "shape": {"kind": "round", "diameter_mm": 5},
            "place": {"kind": "face", "face": pick(&on.face),
                "at_mm": [10.0 * angle.cos(), 10.0 * angle.sin(), height]},
            "end": {"kind": "through"}})
    });
    let (dialog, command) = (hole(&step), hole(&commanded));
    let [a, b] = [dialog, command].map(|h| h.on_cylinder().expect("it sits on a cylinder"));
    assert!((a.angle - b.angle).abs() < 1e-9 && (a.distance - b.distance).abs() < 1e-9);
    let mut same = command.clone();
    same.cylinder.clone_from(&dialog.cylinder);
    assert_eq!(dialog, &same);
    volume(&after);
}
