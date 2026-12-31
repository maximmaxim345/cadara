//! Patterns, mirrors, moves and joins of several bodies, and sketches on datums, against their
//! dialogs.
use super::{
    after, both, both_planned, both_shapes, complaint, data, fillets, near, refusal, volume,
};
use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::sketch_edit;
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{AxisRef, Pattern, PatternSource};
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Step};
use modeling_module::topo::name::SubshapeKind;
use module::DataSection;
use serde_json::json;
use uuid::Uuid;

fn send(part: &mut WorkspaceHarness, messages: &[&str]) {
    messages.iter().for_each(|message| part.msg(message));
}

/// A block with a feature of its own kind on top, made by `messages` after a click on `at`.
fn block_with(at: [f64; 3], messages: &[&str]) -> WorkspaceHarness {
    let mut part = fillets::block();
    part.click_world(at);
    send(&mut part, messages);
    part.msg("accept");
    part
}

#[test]
fn a_feature_pattern_takes_every_kind_the_dialog_takes() {
    let top = [15.0, 12.0, 20.0];
    // The shell warns in its dialog too. The other row merges into the first one.
    let short = Some("Some copies made no change or did not fit.");
    let merged = Some("Not every copy can be told apart in the finished Part.");
    let kinds = [
        (
            block_with(fillets::FRONT, &["add:chamfer", "value:2"]),
            None,
        ),
        (block_with(fillets::FRONT, &["add:fillet", "value:2"]), None),
        (block_with(top, &["add:hole", "value:diameter=4"]), None),
        (block_with(top, &["add:shell", "value:3"]), short),
        (
            block_with(
                [0.0; 3],
                &[
                    "add:pattern",
                    "psource:features",
                    "row:1",
                    "ptype:linear",
                    "axis:x",
                    "value:spacing=30",
                ],
            ),
            merged,
        ),
    ];
    for (mut part, refused) in kinds {
        let source = data(&part).steps()[2].clone();
        let dialog = [
            "add:pattern",
            "psource:features",
            "row:2",
            "ptype:linear",
            "axis:y",
            "value:count=2",
            "value:spacing=10",
        ];
        let dialog = |part: &mut WorkspaceHarness| send(part, &dialog);
        let (step, mut commanded, after) = both_planned(&mut part, dialog, |_, _| {
            json!({"action": "linear_pattern", "source": "feature", "step": source.id,
                "axis": "y", "count": 2, "spacing_mm": 10})
        });
        // Commands number a step above all steps, the dialog above the parts shown. The two differ
        // after a step that has a number and made no part, like the pattern here.
        if matches!(source.operation, ModelingOperation::Pattern(_)) {
            commanded.part_number = step.part_number;
        }
        let ModelingOperation::Pattern(pattern) = &step.operation else {
            panic!("a pattern");
        };
        assert_eq!(*pattern.source(), PatternSource::Features(vec![source.id]));
        assert_eq!(step, commanded, "{}", source.name);
        // The step is the same, but a batch only keeps copies it can tell apart.
        let says = complaint(&after, &commanded);
        match refused {
            Some(why) => assert!(
                says.as_deref().is_some_and(|says| says.starts_with(why)),
                "{}: {says:?}",
                source.name
            ),
            None => assert_eq!(says, None, "{}", source.name),
        }
    }
}

#[test]
fn a_feature_the_dialog_has_no_row_for_is_refused_with_what_works() {
    let mut part = fillets::block();
    send(&mut part, &["add:datum", "plane:xy", "value:30", "accept"]);
    let steps = data(&part);
    let mirror = |step: Uuid| {
        refusal(
            &part,
            |_, _| json!({"action": "mirror", "source": "feature", "step": step, "plane": "xz"}),
        )
    };
    let sketch = mirror(steps.steps()[0].id);
    assert!(sketch.starts_with("step is a sketch"), "{sketch}");
    let datum = mirror(steps.steps()[2].id);
    assert!(datum.starts_with("step is a datum"), "{datum}");
}

#[test]
fn a_step_that_only_moved_faces_of_others_is_refused_like_in_the_dialog() {
    // The moved face keeps the name the extrude gave it, so none is left of the Offset face.
    let mut part = block_with([15.0, 12.0, 20.0], &["add:offsetface", "value:3"]);
    let step = data(&part).steps()[2].id;
    let refused = refusal(
        &part,
        |_, _| json!({"action": "mirror", "source": "feature", "step": step, "plane": "xz"}),
    );
    let why = "No face of this step is left in the finished Part";
    assert!(refused.starts_with(why), "{refused}");
    send(&mut part, &["add:pattern", "psource:features", "row:2"]);
    let blocked = "Pick a face of each step to copy.";
    let dump = part.dump();
    assert!(dump.iter().any(|line| line.contains(blocked)), "{dump:#?}");
}

#[test]
fn a_ring_around_an_edge_or_a_datum_is_the_same() {
    // Two bodies 180 degrees apart about the upper front edge.
    let mut part = fillets::block();
    let dialog = |part: &mut WorkspaceHarness| {
        send(
            part,
            &[
                "add:pattern",
                "psource:bodies",
                "part:0",
                "ptype:circular",
                "field:axis",
            ],
        );
        part.click_world(fillets::FRONT);
        send(part, &["pnewbody", "value:count=2", "value:angle=180"]);
    };
    let source = data(&part).steps()[1].id;
    let (step, commanded, made) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Pattern(Pattern::Circular { axis, .. }) = &step.operation else {
            panic!("a circular pattern, not {:?}", step.operation);
        };
        let AxisRef::Edge(edge) = &axis.reference else {
            panic!("it turns around the picked edge, not {axis:?}");
        };
        json!({"action": "circular_pattern", "source": "body", "step": source, "count": 2,
            "angle_deg": 180, "around": {"kind": "edge", "edge": pick(edge)}})
    });
    assert_eq!(step, commanded);
    assert_eq!(made.build().bodies.len(), 2);
    assert!((volume(&made) - 96_000.0).abs() < 1e-3);

    let mut part = fillets::block();
    send(&mut part, &["add:datum", "dtype:axis"]);
    part.click_world(fillets::FRONT);
    part.msg("accept");
    let dialog = [
        "add:pattern",
        "psource:bodies",
        "part:0",
        "ptype:circular",
        "field:axis",
        "row:2",
        "pnewbody",
        "value:count=2",
        "value:angle=180",
    ];
    let (step, commanded) = both(&mut part, &dialog, |part| {
        let [body, datum] = [1, 2].map(|at| part.steps()[at].id);
        json!({"action": "circular_pattern", "source": "body", "step": body, "count": 2,
            "angle_deg": 180, "around": {"kind": "datum", "step": datum}})
    });
    assert_eq!(step, commanded);
}

#[test]
fn a_mirror_across_a_face_or_a_datum_is_the_same() {
    let mut part = fillets::block();
    let source = data(&part).steps()[1].id;
    let dialog = |part: &mut WorkspaceHarness| {
        send(
            part,
            &[
                "add:pattern",
                "psource:bodies",
                "part:0",
                "ptype:mirror",
                "field:plane",
            ],
        );
        part.click_world([15.0, 12.0, 20.0]);
        part.msg("pnewbody");
    };
    let model = data(&part).build();
    let (step, commanded, made) = both_shapes(&mut part, dialog, |_, pick| {
        let face = near(&model, SubshapeKind::Face, [30.0, 20.0, 20.0]);
        json!({"action": "mirror", "source": "body", "step": source,
            "across": {"kind": "face", "face": pick(&face)}})
    });
    assert_eq!(step, commanded);
    assert!((volume(&made) - 96_000.0).abs() < 1e-3);

    let mut part = fillets::block();
    send(&mut part, &["add:datum", "plane:yz", "value:80", "accept"]);
    let dialog = [
        "add:pattern",
        "psource:bodies",
        "part:0",
        "ptype:mirror",
        "field:plane",
        "row:2",
        "pnewbody",
    ];
    let (step, commanded) = both(&mut part, &dialog, |part| {
        let [body, datum] = [1, 2].map(|at| part.steps()[at].id);
        json!({"action": "mirror", "source": "body", "step": body,
            "across": {"kind": "datum", "step": datum}})
    });
    assert_eq!(step, commanded);
}

fn moved(step: &Step) -> &MoveBody {
    let ModelingOperation::Move(moved) = &step.operation else {
        panic!("a Move step, not {:?}", step.operation);
    };
    moved
}

#[test]
fn a_turned_body_is_the_same_and_takes_another_pivot() {
    let mut part = fillets::block();
    let dialog = [
        "add:move",
        "value:x=5",
        "value:rotate_x=10",
        "value:rotate_z=90",
    ];
    let command = |part: &PersistentData| {
        json!({"action": "move", "body_step": part.steps()[1].id, "translation_mm": [5, 0, 0],
            "rotation_deg": [10, 0, 90]})
    };
    let before = data(&part);
    let (step, commanded) = both(&mut part, &dialog, command);
    assert_eq!(step, commanded);
    assert_eq!(moved(&step).pivot, [30.0, 20.0, 10.0]);

    for (pivot, at) in [
        (json!({"kind": "origin"}), [0.0; 3]),
        (
            json!({"kind": "point", "at_mm": [60, 40, 0]}),
            [60.0, 40.0, 0.0],
        ),
    ] {
        let mut about = command(&before);
        about["pivot"] = pivot;
        let commanded = both(&mut fillets::block(), &dialog, |part| {
            about["body_step"] = json!(part.steps()[1].id);
            about
        });
        let mut there = commanded.0;
        let ModelingOperation::Move(held) = &mut there.operation else {
            panic!("a Move step");
        };
        held.pivot = at;
        assert_eq!(there, commanded.1, "a dialog's step but for its pivot");
    }
}

/// The corners of the box around each body of `part`.
fn boxes(part: &PersistentData) -> Vec<([f64; 3], [f64; 3])> {
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let boxes = model.bodies.iter();
    let boxes = boxes.map(|body| body.shape.bounding_box().expect("a body has a size"));
    boxes.collect()
}

#[test]
fn bodies_moved_together_turn_about_their_common_middle() {
    let part = super::two_plates();
    let before = data(&part);
    let [first, second] = [1, 3].map(|at| before.steps()[at].id);
    let together = after(
        &part,
        &json!({"action": "move", "name": "Turn", "body_step": first, "more_body_steps": [second],
            "rotation_deg": [0, 0, 180]}),
    );
    let added = &together.steps()[before.steps().len()..];
    let names: Vec<&str> = added.iter().map(|step| step.name.as_str()).collect();
    assert_eq!(names, ["Turn", "Turn 2"]);
    // The plates reach from 0 to 20 and from 40 to 60 along X, and 10 along Y and Z.
    assert!(added
        .iter()
        .all(|step| moved(step).pivot == [30.0, 5.0, 5.0]));
    // Each takes the place of the other.
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let [(low, _), (other, _)] = boxes(&together)[..] else {
        panic!("two bodies");
    };
    assert!(
        near(low[0], 40.0) && near(other[0], 0.0),
        "{low:?} {other:?}"
    );
    assert!(near(low[1], 0.0) && near(other[1], 0.0));
}

#[test]
fn a_combine_takes_all_copies_of_a_pattern() {
    let block = [
        "add:pattern",
        "psource:bodies",
        "part:1",
        "ptype:linear",
        "axis:y",
        "pnewbody",
    ];
    let mut part = super::two_plates();
    send(&mut part, &block);
    send(&mut part, &["value:count=3", "value:spacing=30", "accept"]);
    assert_eq!(data(&part).build().bodies.len(), 4);
    let dialog = [
        "add:combine",
        "part:0",
        "part:1",
        "part:2",
        "part:3",
        "cmode:join",
    ];
    let (step, commanded) = both(&mut part, &dialog, |part| {
        let [target, plate, copies] = [1, 3, 4].map(|at| part.steps()[at].id);
        json!({"action": "combine", "target_step": target, "tool_steps": [plate, copies],
            "mode": "add", "keep_tools": false})
    });
    let ModelingOperation::Combine(combine) = &commanded.operation else {
        panic!("a Combine step");
    };
    assert_eq!(combine.tools.len(), 3);
    assert_eq!(step, commanded);
}

#[test]
fn a_sketch_on_a_datum_lies_where_the_dialog_puts_it() {
    let mut part = fillets::block();
    send(&mut part, &["add:datum", "plane:xy", "value:30", "accept"]);
    let before = data(&part);
    let datum = before.steps()[2].id;
    send(&mut part, &["row:2", "add:sketch", "tool:rect"]);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(5.0, 5.0);
    part.msg("finish");
    let drawn = data(&part);
    let plane = |step: &Step| match &step.operation {
        ModelingOperation::Sketch(sketch) => sketch.plane.clone(),
        other => panic!("a sketch, not {other:?}"),
    };
    let dialog = plane(drawn.steps().last().expect("a step"));
    assert!(matches!(dialog, SketchPlane::Datum(id) if id == datum));

    let create: sketch_edit::Edit =
        serde_json::from_value(json!({"action": "create", "name": "Above", "datum": datum}))
            .expect("the command is well formed");
    let planned =
        design_tools::sketch_edit::plan(&before, &before.build(), &create, Uuid::new_v4());
    let (writes, _, _) = planned.expect("the command is accepted");
    let [ModelingTransaction::Create(_)] = writes.as_slice() else {
        panic!("one creation, not {writes:?}");
    };
    let mut commanded = before;
    commanded.apply(writes[0].clone());
    assert_eq!(plane(commanded.steps().last().expect("a step")), dialog);

    // A datum axis or a step without a plane is no place to draw.
    let extrude = commanded.steps()[1].id;
    let wrong = json!({"action": "create", "name": "Above", "datum": extrude});
    let wrong: sketch_edit::Edit = serde_json::from_value(wrong).expect("well formed");
    let refused =
        design_tools::sketch_edit::plan(&commanded, &commanded.build(), &wrong, Uuid::new_v4());
    let refused = refused.expect_err("it is no datum").to_string();
    assert_eq!(refused, "Use a datum plane step of this Part.");
}
