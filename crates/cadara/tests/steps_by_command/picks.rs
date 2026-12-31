//! The commands with an axis, a center or a rim that takes more than one kind of pick, against
//! their dialogs.
use super::{both_shapes, data, fillets, picking_all, volume};
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::gear::GearCenter;
use modeling_module::operation::pattern::AxisRef;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use serde_json::{json, Value};
use std::f64::consts::PI;

fn send(part: &mut WorkspaceHarness, messages: &[&str]) {
    messages.iter().for_each(|message| part.msg(message));
}

/// A rod 20 mm wide and 30 mm tall on the origin, seen from an angle.
fn rod() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    send(&mut part, &["add:sketch", "plane:xy", "tool:circle"]);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(10.0, 0.0);
    let messages = ["finish", "add:extrude", "value:30", "accept"];
    send(&mut part, &messages);
    send(&mut part, &["view:iso", "fit"]);
    part
}

const ROD: f64 = PI * 100.0 * 30.0;
/// On the side of the [`rod`] and on its upper rim, where the camera sees them beside the Z axis.
const SIDE: [f64; 3] = [8.0, -6.0, 15.0];
const RIM: [f64; 3] = [8.0, -6.0, 30.0];

/// What a command says for the axis of `step`, a coil or a revolve.
fn axis(step: &Step, pick: &mut dyn FnMut(&TopoRef) -> Value) -> Value {
    let axis = match &step.operation {
        ModelingOperation::Coil(coil) => coil.axis.as_ref(),
        ModelingOperation::Revolve(revolve) => revolve.axis.as_ref(),
        other => panic!("a step with an axis, not {other:?}"),
    };
    match &axis.expect("it has an axis").reference {
        AxisRef::Edge(edge) => json!({"kind": "edge", "edge": pick(edge)}),
        AxisRef::Face(face) => json!({"kind": "face", "face": pick(face)}),
        AxisRef::DatumAxis(step) => json!({"kind": "datum", "step": step}),
        other => panic!("it goes around a pick, not {other:?}"),
    }
}

#[test]
fn a_coil_around_a_pick_takes_its_diameter() {
    let wire = 3.0 * (20.0 * PI).hypot(5.0) * PI;
    for (at, kind, mode) in [
        (SIDE, "face", "add"),
        (SIDE, "face", "subtract"),
        (RIM, "edge", "new_body"),
    ] {
        let mut part = rod();
        let press = format!("emode:{}", mode.replace('_', ""));
        let dialog = |part: &mut WorkspaceHarness| {
            part.click_world(at);
            part.msg("add:coil");
            send(
                part,
                &[
                    &press,
                    "value:section_size=2",
                    "value:revolutions=3",
                    "value:pitch=5",
                ],
            );
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let axis = axis(step, pick);
            assert_eq!(axis["kind"], kind);
            json!({"action": "coil", "mode": mode, "axis": axis,
                "section": {"kind": "circle", "diameter_mm": 2},
                "revolutions": 3, "rise": {"kind": "pitch", "pitch_mm": 5}})
        });
        assert_eq!(step, commanded, "{kind} {mode}");
        // About half of the wire lies inside the rod.
        let changed = (volume(&after) - ROD) / wire;
        let expected = match mode {
            "add" => 0.4..0.7,
            "subtract" => -0.7..-0.3,
            _ => 0.95..1.05,
        };
        assert!(expected.contains(&changed), "{kind} {mode}: {changed}");
    }
}

#[test]
fn a_revolve_around_a_pick_is_the_same() {
    let ring = 2.0 * PI * 22.5 * 5.0 * 5.0;
    for (at, kind) in [(Some(SIDE), "face"), (Some(RIM), "edge"), (None, "datum")] {
        let mut part = rod();
        send(&mut part, &["add:datum", "dtype:axis"]);
        part.click_world(SIDE);
        send(
            &mut part,
            &["accept", "add:sketch", "plane:xz", "tool:rect"],
        );
        part.click_sketch(20.0, 0.0);
        part.click_sketch(25.0, 5.0);
        send(&mut part, &["finish", "view:iso", "fit"]);
        let [datum, sketch] = [2, 3].map(|at| data(&part).steps()[at].id);
        let dialog = |part: &mut WorkspaceHarness| {
            part.click_world([22.5, 0.0, 2.5]);
            send(part, &["add:revolve", "field:axis"]);
            match at {
                Some(at) => part.click_world(at),
                None => part.msg("row:2"),
            }
            send(part, &["emode:newbody", "value:angle=360"]);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let around = axis(step, pick);
            assert_eq!(around["kind"], kind);
            assert!(kind != "datum" || around["step"] == json!(datum));
            json!({"action": "revolve", "sketch": sketch, "mode": "new_body",
                "angle_deg": 360, "around": around})
        });
        assert_eq!(picking_all(step), commanded, "{kind}");
        let built = volume(&after) - ROD;
        assert!((built - ring).abs() < 1e-3, "{kind}: {built}");
    }
}

#[test]
fn a_gear_at_a_round_edge_or_a_sketch_point_is_the_same() {
    for at in [[RIM[0], RIM[1], 30.0], [40.0, 0.0, 0.0]] {
        let mut part = rod();
        send(&mut part, &["add:sketch", "plane:xy", "tool:point"]);
        part.click_sketch(40.0, 0.0);
        send(&mut part, &["finish", "view:top", "fit"]);
        let dialog = |part: &mut WorkspaceHarness| {
            send(part, &["add:gear", "field:center"]);
            part.click_world(at);
            let messages = [
                "emode:newbody",
                "value:teeth=20",
                "value:module=1",
                "value:width=5",
            ];
            send(part, &messages);
        };
        let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
            let ModelingOperation::Gear(gear) = &step.operation else {
                panic!("a Gear step");
            };
            let center = match &gear.center {
                GearCenter::Edge(edge) if at[2] > 0.0 => {
                    json!({"kind": "edge", "edge": pick(edge)})
                }
                GearCenter::Point { sketch, point } if at[2] == 0.0 => {
                    json!({"kind": "point", "sketch": sketch, "point": point})
                }
                other => panic!("another pick than the click at {at:?}: {other:?}"),
            };
            json!({"action": "gear", "center": center, "new_body": true,
                "form": {"kind": "outside"}, "teeth": 20, "module_mm": 1, "width_mm": 5})
        });
        assert_eq!(step, commanded, "{at:?}");
        let gear = (volume(&after) - ROD) / (PI * 100.0 * 5.0);
        assert!((0.9..1.1).contains(&gear), "{at:?}: {gear}");
    }
}

#[test]
fn a_lid_of_an_edge_is_the_same() {
    let mut part = fillets::block();
    part.click_world([15.0, 12.0, 20.0]);
    send(&mut part, &["add:shell", "value:5", "accept", "escape"]);
    let dialog = |part: &mut WorkspaceHarness| {
        send(part, &["add:lid", "field:rim"]);
        part.click_world(fillets::FRONT);
    };
    let (step, commanded, after) = both_shapes(&mut part, dialog, |step, pick| {
        let ModelingOperation::Lid(lid) = &step.operation else {
            panic!("a Lid step");
        };
        let rim = lid.rim.as_ref().expect("it has a rim");
        assert_eq!(rim.name.kind, SubshapeKind::Edge);
        json!({"action": "lid", "rim": pick(rim)})
    });
    assert_eq!(step, commanded);
    volume(&after);
    assert_eq!(after.build().bodies.len(), 2);
}
