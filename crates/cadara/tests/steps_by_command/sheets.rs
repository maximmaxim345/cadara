//! The sheet metal commands against their dialogs.
use super::{both_shapes, near, refusal, volume};
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::topo::name::SubshapeKind;
use serde_json::{json, Value};

/// The middles of two top edges of the [`sheet`].
const FRONT: [f64; 3] = [20.0, 0.0, 2.0];
const RIGHT: [f64; 3] = [40.0, 12.5, 2.0];

fn send(part: &mut WorkspaceHarness, messages: &[&str]) {
    messages.iter().for_each(|message| part.msg(message));
}

/// A plate of 40 x 25 mm, `thickness` mm thick, seen from the front above.
fn plate(thickness: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xy", "tool:rect"]);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    let thickness = format!("value:{thickness}");
    let messages = [
        "finish",
        "add:extrude",
        &thickness,
        "accept",
        "view:iso",
        "fit",
    ];
    send(&mut part, &messages);
    part
}

/// A sheet of 40 x 25 x 2 mm.
fn sheet() -> WorkspaceHarness {
    plate(2.0)
}

/// Two lines of 30 and 50 mm joined at a corner, seen from the top.
fn bent_line() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xy", "tool:line"]);
    part.click_sketch(0.0, 30.0);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(50.0, 0.0);
    send(&mut part, &["escape", "finish", "view:top", "fit"]);
    part
}

fn contour(step: &Step) -> &ContourFlange {
    match &step.operation {
        ModelingOperation::ContourFlange(flange) => flange,
        other => panic!("a Contour flange, not {other:?}"),
    }
}

#[test]
fn a_contour_flange_is_the_same() {
    for (messages, inputs) in [
        (&["value:width=20"][..], json!({"width_mm": 20})),
        (
            &[
                "value:width=30",
                "value:thickness=1.5",
                "value:inside_radius=3",
                "widthside:symmetric",
                "flip",
                "emode:newbody",
            ],
            json!({"width_mm": 30, "thickness_mm": 1.5, "bend_radius_mm": 3,
                "side": "symmetric", "flip": true, "mode": "new_body"}),
        ),
        (
            &["value:width=20", "widthside:other"],
            json!({"width_mm": 20, "side": "other"}),
        ),
    ] {
        let mut part = bent_line();
        let dialog = |part: &mut WorkspaceHarness| {
            part.click_world([30.0, 0.0, 0.0]);
            part.msg("add:contourflange");
            send(part, messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, _| {
            let curve = &contour(step).curve;
            assert_eq!(curve.curves.len(), 2);
            let mut command = json!({"action": "contour_flange", "mode": "add",
                "sketch": curve.sketch, "curve": curve.curves[0]});
            for (name, value) in inputs.as_object().expect("an object") {
                command[name] = value.clone();
            }
            command
        });
        assert_eq!(contour(&step), contour(&commanded), "{messages:?}");
        assert!(volume(&after) > 1000.0);
    }
}

#[test]
fn a_flange_is_the_same() {
    for (clicks, messages, inputs) in [
        (
            &[FRONT][..],
            &["value:length=20"][..],
            json!({"length_mm": 20}),
        ),
        (
            &[FRONT],
            &[
                "value:length=12",
                "value:angle=60",
                "value:inside_radius=1",
                "position:flush",
                "value:start_inset=5",
                "value:end_inset=4",
                "relief:round",
                "value:relief_width=3",
                "value:relief_depth=2.5",
            ],
            json!({"length_mm": 12, "angle_deg": 60, "bend_radius_mm": 1, "position": "flush",
                "start_inset_mm": 5, "end_inset_mm": 4,
                "relief": {"kind": "round", "width_mm": 3, "depth_mm": 2.5}}),
        ),
        (
            &[FRONT, RIGHT],
            &["value:length=15", "value:corner_gap=0.8"],
            json!({"length_mm": 15, "corner_gap_mm": 0.8}),
        ),
    ] {
        let mut part = sheet();
        let dialog = |part: &mut WorkspaceHarness| {
            part.msg("add:flange");
            clicks.iter().for_each(|at| part.click_world(*at));
            send(part, messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let ModelingOperation::Flange(flange) = &step.operation else {
                panic!("a Flange step");
            };
            assert_eq!(flange.edges.len(), clicks.len());
            let mut command = inputs.clone();
            command["action"] = json!("flange");
            command["edges"] = flange.edges.iter().map(pick).collect();
            command
        });
        assert_eq!(step, commanded, "{messages:?}");
        assert!(volume(&after) > 2300.0, "{messages:?}");
    }
}

/// A box of 40 x 25 x 10 mm with walls 0.5 mm thick, open at the top and seen from the front above.
fn hollow_box() -> WorkspaceHarness {
    let mut part = plate(10.0);
    part.click_world([10.0, 5.0, 10.0]);
    send(
        &mut part,
        &["add:shell", "value:0.5", "accept", "view:iso", "fit"],
    );
    part
}

#[test]
fn a_box_made_into_a_sheet_is_the_same() {
    for (messages, inputs) in [
        (&[][..], json!({})),
        (
            &[
                "value:inside_radius=1",
                "value:corner_gap=0.2",
                "value:relief=0.8",
            ],
            json!({"bend_radius_mm": 1, "corner_gap_mm": 0.2, "relief_mm": 0.8}),
        ),
    ] {
        for all_edges in [false, true] {
            let mut part = hollow_box();
            let dialog = |part: &mut WorkspaceHarness| {
                part.msg("add:converttosheet");
                part.click_world([20.0, 0.0, 5.0]);
                send(part, messages);
            };
            let (step, mut commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
                let ModelingOperation::ConvertToSheet(convert) = &step.operation else {
                    panic!("a Convert to sheet step");
                };
                assert_eq!(convert.bends.len(), 4);
                let mut command = inputs.clone();
                command["action"] = json!("convert_to_sheet");
                command["face"] = pick(convert.face.as_ref().expect("a face"));
                if all_edges {
                    command["bends"] = convert.bends.iter().map(pick).collect();
                }
                command
            });
            if let (
                true,
                ModelingOperation::ConvertToSheet(held),
                ModelingOperation::ConvertToSheet(command),
            ) = (all_edges, &step.operation, &mut commanded.operation)
            {
                // Picked edges also hold where they lie, those the dialog proposes don't.
                for (held, picked) in held.bends.iter().zip(&mut command.bends) {
                    assert_eq!(held.name, picked.name);
                    picked.selector = held.selector.clone();
                }
            }
            assert_eq!(step, commanded, "{messages:?} {all_edges}");
            volume(&after);
        }
    }
}

#[test]
fn sheet_steps_with_picks_or_sizes_that_do_not_fit_are_refused() {
    let part = sheet();
    let flange = |inputs: Value| {
        refusal(&part, |model, pick| {
            let mut command = inputs;
            command["action"] = json!("flange");
            command["length_mm"] = json!(10);
            command["edges"] = json!([pick(&near(model, SubshapeKind::Edge, FRONT))]);
            command
        })
    };
    let no_gap = "With these inputs the step has no Corner gap.";
    assert_eq!(flange(json!({"corner_gap_mm": 1})), no_gap);
    let no_relief = "With these inputs the step has no Relief width.";
    let relief = json!({"kind": "square", "width_mm": 1});
    assert_eq!(flange(json!({"relief": relief})), no_relief);
    let angle = flange(json!({"angle_deg": 175}));
    assert!(angle.contains("170"), "{angle}");

    let boxed = hollow_box();
    let rim = refusal(&boxed, |model, pick| {
        let wall = near(model, SubshapeKind::Face, [20.0, 0.0, 5.0]);
        let rim = near(model, SubshapeKind::Edge, [20.0, 0.0, 10.0]);
        json!({"action": "convert_to_sheet", "face": pick(&wall), "bends": [pick(&rim)]})
    });
    let asked = "Pick the edges to bend, the others are ripped open.";
    assert_eq!(rim, asked);
}
