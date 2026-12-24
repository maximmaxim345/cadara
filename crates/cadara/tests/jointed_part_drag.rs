//! Dragging jointed parts in the Assembly workspace, driven without a window.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::{Kinds, WorkspaceHarness};
use cadara_lib::workspaces::{ASSEMBLY, PART};

/// A bar of `length` between the centers of its two holes, 5 mm thick.
fn bar(harness: &mut WorkspaceHarness, name: &str, length: f64) {
    harness.create_tab(PART, name);
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-8.0, -8.0);
    harness.click_sketch(length + 8.0, 8.0);
    for x in [0.0, length] {
        harness.msg("tool:circle");
        harness.click_sketch(x, 0.0);
        harness.click_sketch(x + 3.0, 0.0);
    }
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
}

/// Joints the hole edges at `moved` and `onto`, seen from above.
fn join(
    harness: &mut WorkspaceHarness,
    kind: &str,
    moved: [f64; 3],
    onto: [f64; 3],
    angle_deg: f64,
) {
    harness.msg("add:joint");
    harness.click_world(moved);
    harness.click_world(onto);
    harness.msg(&format!("jtype:{kind}"));
    harness.msg("flip");
    harness.msg("value:offset=5");
    harness.msg(&format!("value:angle={angle_deg}"));
    harness.msg("accept");
}

/// A bar of 40 mm hinged on a held one at 30 degrees, and another fixed to its end 45 degrees
/// farther round.
fn door_with_handle() -> WorkspaceHarness {
    let mut harness = WorkspaceHarness::create(Kinds::default(), ASSEMBLY, "/Doorway");
    let doorway = harness.data();
    bar(&mut harness, "/Long", 100.0);
    bar(&mut harness, "/Short", 40.0);
    harness.show_tab_of(doorway);
    // `insertsrc` counts the documents by name.
    for (source, y) in [(1, 0), (2, 60), (2, 120)] {
        harness.msg(&format!("insertsrc:{source}"));
        harness.msg("value:x=0");
        harness.msg(&format!("value:y={y}"));
        harness.msg("accept");
    }
    harness.msg("view:top");
    harness.msg("fit");
    join(
        &mut harness,
        "revolute",
        [3.0, 60.0, 5.0],
        [3.0, 0.0, 5.0],
        30.0,
    );
    let end = [20.0 * 3f64.sqrt() + 3.0, 20.0, 10.0];
    join(&mut harness, "rigid", [3.0, 120.0, 5.0], end, 45.0);
    harness
}

fn angles(harness: &WorkspaceHarness) -> Vec<f64> {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    let joints = data.persistent.joints();
    joints.iter().map(|j| j.angle_deg).collect()
}

/// Drags from `from` to `to` in moves of a few millimeters without releasing.
fn drag(harness: &mut WorkspaceHarness, from: [f64; 3], to: [f64; 3]) {
    let (from, to) = (harness.on_screen(from), harness.on_screen(to));
    harness.move_to(from);
    harness.press();
    for step in 1..=20_u8 {
        harness.move_to(from + (to - from) * (f32::from(step) / 20.0));
    }
}

#[test]
fn pulling_a_handle_turns_its_door_as_one_undo_step() {
    let mut harness = door_with_handle();
    assert_eq!(angles(&harness), [30.0, 45.0]);
    // The middle of the handle with the door at `door` degrees.
    let handle = |door: f64| {
        let (door, handle) = (door.to_radians(), (door + 45.0).to_radians());
        [
            40.0 * door.cos() + 20.0 * handle.cos(),
            40.0 * door.sin() + 20.0 * handle.sin(),
            15.0,
        ]
    };

    drag(&mut harness, handle(30.0), handle(60.0));
    assert_eq!(angles(&harness), [30.0, 45.0], "a drag stores on release");
    harness.release();
    let dragged = angles(&harness);
    assert!((dragged[0] - 60.0).abs() < 1.0, "{dragged:?}");
    assert_eq!(dragged[1], 45.0);

    harness.msg("undo");
    assert_eq!(angles(&harness), [30.0, 45.0]);
}
