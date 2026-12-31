//! The commands for steps with a form of their own against their dialogs: Split, Rib, Coil, Thread,
//! Gear and Lid.
use super::{both_shapes, data, fillets, near, refusal, volume};
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::coil::{CoilProfile, CoilSection};
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::gear::GearCenter;
use modeling_module::operation::split::SplitTool;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::SubshapeKind;
use serde_json::{json, Value};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

fn send(part: &mut WorkspaceHarness, messages: &[&str]) {
    messages.iter().for_each(|message| part.msg(message));
}

/// Checks that `command` makes the step the dialog makes from `messages`, and that the part then has
/// a volume in `volumes`.
fn same(
    mut part: WorkspaceHarness,
    messages: &[&str],
    command: &Value,
    volumes: std::ops::Range<f64>,
) {
    let dialog = |part: &mut WorkspaceHarness| send(part, messages);
    let (step, commanded, after) = both_shapes(&mut part, dialog, |_, _| command.clone());
    assert_eq!(step, commanded, "{messages:?}");
    let built = volume(&after);
    assert!(volumes.contains(&built), "{messages:?} gave {built}");
}

/// A rod `diameter` mm wide and `height` mm tall on the origin.
fn rod(diameter: f64, height: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xy", "tool:circle"]);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(diameter / 2.0, 0.0);
    let height = format!("value:{height}");
    send(&mut part, &["finish", "add:extrude", &height, "accept"]);
    part
}

#[test]
fn a_split_is_the_same() {
    let mut part = fillets::block();
    send(&mut part, &["add:datum", "plane:xy", "value:5", "accept"]);
    let steps = data(&part).steps().to_vec();
    let (body, datum) = (steps[1].id, steps[2].id);
    let dialog = |part: &mut WorkspaceHarness| send(part, &["add:split", "row:2"]);
    let (step, commanded, after) = both_shapes(
        &mut part,
        dialog,
        |_, _| json!({"action": "split", "body_steps": [body], "by": {"kind": "datum", "step": datum}}),
    );
    assert_eq!(step, commanded);
    let model = after.build();
    let mut volumes: Vec<_> = model
        .bodies
        .iter()
        .map(|b| b.shape.volume().round())
        .collect();
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes, [12_000.0, 36_000.0]);
}

#[test]
fn a_split_by_a_round_face_cuts_with_it() {
    let mut part = rod(20.0, 10.0);
    send(&mut part, &["view:top", "fit", "add:hole"]);
    part.click_world([0.0, 0.0, 10.0]);
    send(
        &mut part,
        &["value:diameter=8", "value:depth=5", "htip:flat"],
    );
    part.msg("accept");
    let body = data(&part).steps()[1].id;
    let wall = near(&data(&part).build(), SubshapeKind::Face, [0.0, 0.0, 7.5]);
    let dialog = |part: &mut WorkspaceHarness| {
        send(part, &["view:iso", "fit", "add:split", "field:splitter"]);
        // The far wall of the hole, which the camera sees over the near rim.
        part.click_world([-4.0 * FRAC_1_SQRT_2, 4.0 * FRAC_1_SQRT_2, 9.0]);
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Split(split) = &step.operation else {
            panic!("a Split step");
        };
        let Some(SplitTool::Face(face)) = &split.tool else {
            panic!("it cuts with a face, not {:?}", split.tool);
        };
        assert_eq!(face.name, wall.name);
        json!({"action": "split", "body_steps": [body],
            "by": {"kind": "face", "face": pick(face)}})
    });
    assert_eq!(step, commanded);
    assert_eq!(after.build().bodies.len(), 2);
}

/// An L of 80 x 80 mm walls 10 mm thick and 30 mm deep, and a sketch with two lines joined end to end
/// across its corner, seen from the top.
fn bracket() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xy", "tool:line"]);
    for (x, y) in [
        (0.0, 0.0),
        (80.0, 0.0),
        (80.0, 10.0),
        (10.0, 10.0),
        (10.0, 80.0),
        (0.0, 80.0),
        (0.0, 0.0),
    ] {
        part.click_sketch(x, y);
    }
    let messages = [
        "finish",
        "add:extrude",
        "value:30",
        "extent:symmetric",
        "accept",
        "add:sketch",
        "plane:xy",
        "tool:line",
    ];
    send(&mut part, &messages);
    part.click_sketch(15.0, 50.0);
    part.click_sketch(35.0, 35.0);
    part.click_sketch(50.0, 15.0);
    send(&mut part, &["escape", "finish", "view:top", "fit"]);
    part
}

#[test]
fn a_rib_is_the_same() {
    let bracket_volume = (800.0 + 700.0) * 30.0;
    let filled = 43.75 * 25.0;
    for (messages, inputs, thickness) in [
        (&["add:rib"][..], json!({}), 5.0),
        (
            &["add:rib", "value:4", "ribside:one"],
            json!({"thickness_mm": 4, "side": "one"}),
            4.0,
        ),
        (
            &["add:rib", "value:4", "ribside:other", "flip", "flip"],
            json!({"thickness_mm": 4, "side": "other"}),
            4.0,
        ),
    ] {
        let mut part = bracket();
        let dialog = |part: &mut WorkspaceHarness| {
            part.click_world([25.0, 42.5, 0.0]);
            send(part, messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, _| {
            let ModelingOperation::Rib(rib) = &step.operation else {
                panic!("a Rib step");
            };
            assert_eq!(rib.curve.curves.len(), 2);
            let mut command = inputs.clone();
            command["action"] = json!("rib");
            command["sketch"] = json!(rib.curve.sketch);
            // Either line brings the other.
            command["curve"] = json!(rib.curve.curves[1]);
            command
        });
        let (a, b) = (&step.operation, &commanded.operation);
        let [a, b] = [a, b].map(|operation| match operation {
            ModelingOperation::Rib(rib) => rib.clone(),
            other => panic!("a Rib step, not {other:?}"),
        });
        assert_eq!(
            (a.flipped, a.side, a.thickness),
            (b.flipped, b.side, b.thickness)
        );
        assert_eq!(a.curve.curves, b.curve.curves);
        let added = volume(&after) - bracket_volume;
        assert!((added - thickness * filled).abs() < 1e-3, "{added}");
    }
}

#[test]
fn a_coil_is_the_same() {
    let wire = |diameter: f64, height: f64| {
        PI * 20.0f64.hypot(height / 5.0 / PI) * 5.0 * PI * diameter * diameter / 4.0
    };
    let around = |wire: f64| wire * 0.98..wire * 1.02;
    same(
        WorkspaceHarness::part(),
        &[
            "add:coil",
            "axis:z",
            "emode:newbody",
            "value:diameter=20",
            "value:section_size=2",
            "value:revolutions=5",
            "value:pitch=4",
        ],
        &json!({"action": "coil", "mode": "new_body", "axis": {"kind": "origin", "axis": "z"},
            "section": {"kind": "circle", "diameter_mm": 2, "coil_diameter_mm": 20},
            "revolutions": 5, "rise": {"kind": "pitch", "pitch_mm": 4}}),
        around(wire(2.0, 20.0)),
    );
    let square = wire(2.0, 30.0) * 4.0 / PI;
    same(
        WorkspaceHarness::part(),
        &[
            "add:coil",
            "axis:x",
            "flip",
            "emode:newbody",
            "coilsection:square",
            "value:diameter=20",
            "value:section_size=2",
            "value:revolutions=5",
            "coilsize:height",
            "value:height=30",
        ],
        &json!({"action": "coil", "mode": "new_body", "axis": {"kind": "origin", "axis": "x"},
            "section": {"kind": "square", "side_mm": 2, "coil_diameter_mm": 20},
            "revolutions": 5, "rise": {"kind": "height", "height_mm": 30}, "flip": true}),
        around(square),
    );
}

#[test]
fn a_coil_of_a_sketch_is_the_same_but_for_taking_all_regions() {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xz", "tool:rect"]);
    part.click_sketch(10.0, 0.0);
    part.click_sketch(12.0, 2.0);
    part.msg("finish");
    let sketch = data(&part).steps()[0].id;
    let dialog = |part: &mut WorkspaceHarness| {
        send(
            part,
            &["view:front", "fit", "add:coil", "coilsection:sketch"],
        );
        part.click_world([11.0, 0.0, 1.0]);
        send(
            part,
            &[
                "axis:z",
                "emode:newbody",
                "value:revolutions=3",
                "value:pitch=5",
            ],
        );
    };
    let (mut step, commanded, after) = both_shapes(&mut part, dialog, |_, _| {
        json!({"action": "coil", "mode": "new_body", "axis": {"kind": "origin", "axis": "z"},
            "section": {"kind": "sketch", "sketch": sketch},
            "revolutions": 3, "rise": {"kind": "pitch", "pitch_mm": 5}})
    });
    let ModelingOperation::Coil(coil) = &mut step.operation else {
        panic!("a Coil step");
    };
    assert_eq!(coil.section, CoilSection::Sketch);
    coil.profile = Some(CoilProfile {
        sketch_id: sketch,
        regions: RegionSelection::All,
    });
    assert_eq!(step, commanded);
    let wound = volume(&after);
    let flat = 4.0 * 2.0 * PI * 11.0 * 3.0;
    assert!((flat * 0.98..flat * 1.02).contains(&wound), "{wound}");
}

#[test]
fn a_thread_is_the_same() {
    let rod_volume = PI * 25.0 * 12.0;
    for (messages, inputs) in [
        (&[][..], json!({})),
        (
            &["tsize:m10", "value:play=0.1", "tleft", "flip"],
            json!({"form": {"kind": "screw", "size": "M10"}, "play_mm": 0.1,
                "left_handed": true, "flip": true}),
        ),
        (
            &[
                "tsize:custom",
                "value:diameter=9.8",
                "value:pitch=2",
                "tlength:distance",
                "value:length=8",
            ],
            json!({"form": {"kind": "custom", "diameter_mm": 9.8, "pitch_mm": 2},
                "run": {"kind": "distance", "length_mm": 8}}),
        ),
        (
            &["tkind:jarlid", "tlength:whole"],
            json!({"form": {"kind": "jar_lid"}, "run": {"kind": "whole_face"}}),
        ),
    ] {
        let mut part = rod(10.0, 12.0);
        let dialog = |part: &mut WorkspaceHarness| {
            part.msg("add:thread");
            part.click_world([5.0 * FRAC_1_SQRT_2, -5.0 * FRAC_1_SQRT_2, 6.0]);
            send(part, messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let ModelingOperation::Thread(thread) = &step.operation else {
                panic!("a Thread step");
            };
            let mut command = inputs.clone();
            command["action"] = json!("thread");
            command["faces"] = json!([pick(&thread.faces[0])]);
            command
        });
        assert_eq!(step, commanded, "{messages:?}");
        let threaded = volume(&after);
        assert!((threaded - rod_volume).abs() > 1.0, "{messages:?}");
    }
}

#[test]
fn a_gear_is_the_same() {
    let area = |teeth: f64, module: f64| PI * (teeth * module / 2.0).powi(2);
    same(
        WorkspaceHarness::part(),
        &[
            "add:gear",
            "value:teeth=24",
            "value:module=1.5",
            "value:width=8",
            "value:play=0.3",
            "value:turn=7.5",
        ],
        &json!({"action": "gear", "center": {"kind": "origin"}, "form": {"kind": "outside"},
            "teeth": 24, "module_mm": 1.5, "width_mm": 8, "play_mm": 0.3, "turn_deg": 7.5}),
        area(24.0, 1.5) * 8.0 * 0.9..area(24.0, 1.5) * 8.0 * 1.1,
    );
    for (kind, form) in [
        ("geartype:ring", json!({"kind": "ring", "rim_mm": 4})),
        ("geartype:rack", json!({"kind": "rack", "back_mm": 4})),
    ] {
        let mut part = WorkspaceHarness::part();
        let dialog = |part: &mut WorkspaceHarness| {
            send(
                part,
                &[
                    "add:gear",
                    kind,
                    "emode:newbody",
                    "value:teeth=40",
                    "value:module=1",
                ],
            );
            send(part, &["value:back=4", "value:width=5"]);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |_, _| {
            json!({"action": "gear", "new_body": true, "center": {"kind": "origin"},
                "form": form, "teeth": 40, "module_mm": 1, "width_mm": 5})
        });
        assert_eq!(step, commanded, "{kind}");
        assert!(volume(&after) > 1000.0);
    }
}

#[test]
fn a_gear_on_a_face_is_the_same() {
    let mut part = rod(8.0, 10.0);
    let dialog = |part: &mut WorkspaceHarness| {
        send(part, &["view:top", "fit", "add:gear", "field:center"]);
        part.click_world([1.0, 1.0, 10.0]);
        send(part, &["value:teeth=20", "value:module=1", "value:width=5"]);
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Gear(gear) = &step.operation else {
            panic!("a Gear step");
        };
        let GearCenter::Face(face) = &gear.center else {
            panic!("it sits on a face, not {:?}", gear.center);
        };
        json!({"action": "gear", "center": {"kind": "face", "face": pick(face)},
            "form": {"kind": "outside"}, "teeth": 20, "module_mm": 1, "width_mm": 5})
    });
    assert_eq!(step, commanded);
    assert_eq!(after.build().bodies.len(), 1, "it joined the rod");
}

#[test]
fn a_lid_is_the_same() {
    for (messages, inputs) in [
        (&["add:lid"][..], json!({})),
        (
            &[
                "add:lid",
                "value:3",
                "value:lip_height=6",
                "value:lip_thickness=2",
                "value:gap=0.3",
                "snapfit",
                "value:snap_size=0.6",
            ],
            json!({"thickness_mm": 3, "lip_height_mm": 6, "lip_thickness_mm": 2, "gap_mm": 0.3,
                "snap_mm": 0.6}),
        ),
    ] {
        let mut part = fillets::block();
        part.click_world([15.0, 12.0, 20.0]);
        send(&mut part, &["add:shell", "value:5", "accept", "escape"]);
        let hollow = volume(&data(&part));
        let dialog = |part: &mut WorkspaceHarness| {
            part.click_world([30.0, 2.5, 20.0]);
            send(part, messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let ModelingOperation::Lid(lid) = &step.operation else {
                panic!("a Lid step");
            };
            let mut command = inputs.clone();
            command["action"] = json!("lid");
            command["rim"] = pick(lid.rim.as_ref().expect("it has a rim"));
            command
        });
        assert_eq!(step, commanded, "{messages:?}");
        assert_eq!(after.build().bodies.len(), 2);
        assert!(volume(&after) > hollow + 60.0 * 40.0 * 2.0 - 1.0);
    }
}

#[test]
fn forms_the_dialogs_refuse_are_refused_in_their_words() {
    let part = rod(10.0, 12.0);
    let wall = |command: Value| {
        refusal(&part, |model, pick| {
            let face = near(model, SubshapeKind::Face, [0.0, 0.0, 6.0]);
            let mut command = command;
            command["faces"] = json!([pick(&face)]);
            command
        })
    };
    let sizes = wall(json!({"action": "thread", "form": {"kind": "screw", "size": "M9"}}));
    assert!(sizes.contains("M8, M10"), "{sizes}");
    let flat = refusal(&part, |model, pick| {
        let top = near(model, SubshapeKind::Face, [0.0, 0.0, 12.0]);
        json!({"action": "thread", "faces": [pick(&top)]})
    });
    assert_eq!(flat, "Pick the side of a rod or the wall of a hole.");
    let gear = |teeth: u32, form: &str| {
        refusal(&part, |_, _| {
            json!({"action": "gear", "center": {"kind": "origin"}, "form": {"kind": form},
                "teeth": teeth, "module_mm": 1, "width_mm": 5})
        })
    };
    assert_eq!(
        gear(7, "outside"),
        "Enter a whole number from 8 to 200, like 20."
    );
    assert_eq!(
        gear(10, "ring"),
        "A ring takes a whole number from 20 to 200, like 40."
    );
}
