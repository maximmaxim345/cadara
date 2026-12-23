//! Closing loops of joints and dragging jointed parts in the Assembly workspace, driven without
//! a window.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::joint::JointChange;
use assembly_module::AssemblyModule;
use cadara_lib::harness::{Kinds, ShellHarness, WorkspaceHarness};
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
    [offset, angle_deg]: [f64; 2],
) {
    harness.msg("add:joint");
    harness.click_world(moved);
    harness.click_world(onto);
    harness.msg(&format!("jtype:{kind}"));
    harness.msg("flip");
    harness.msg(&format!("value:offset={offset}"));
    harness.msg(&format!("value:angle={angle_deg}"));
    harness.msg("accept");
}

// What `insertsrc` calls the bars, which counts the documents by name.
const LONG: usize = 1;
const SHORT: usize = 2;

/// An assembly of bars 100 or 40 mm long seen from above, 25 mm apart along Y, the first held.
/// Farther apart the view zooms out until a click can miss the upper rim of a hole.
fn bars(inserted: &[usize]) -> WorkspaceHarness {
    let mut harness = WorkspaceHarness::create(Kinds::default(), ASSEMBLY, "/Assembly");
    let assembly = harness.data();
    bar(&mut harness, "/Long", 100.0);
    bar(&mut harness, "/Short", 40.0);
    harness.show_tab_of(assembly);
    for (index, source) in inserted.iter().enumerate() {
        harness.msg(&format!("insertsrc:{source}"));
        harness.msg("value:x=0");
        harness.msg(&format!("value:y={}", 25 * index));
        harness.msg("accept");
    }
    harness.msg("view:top");
    harness.msg("fit");
    harness
}

/// A bar of 40 mm hinged on a held one at 30 degrees, and another fixed to its end 45 degrees
/// farther round.
fn door_with_handle() -> WorkspaceHarness {
    let mut harness = bars(&[LONG, SHORT, SHORT]);
    join(
        &mut harness,
        "revolute",
        [3.0, 25.0, 5.0],
        [3.0, 0.0, 5.0],
        [5.0, 30.0],
    );
    let end = [20.0 * 3f64.sqrt() + 3.0, 20.0, 10.0];
    join(&mut harness, "rigid", [3.0, 50.0, 5.0], end, [5.0, 45.0]);
    harness
}

/// Two bars of 100 mm and two of 40 mm as a parallelogram, the first held and the crank at about
/// 60 degrees. The last joint closes it from 2 mm away, where both holes show from above.
fn parallelogram() -> WorkspaceHarness {
    parallelogram_with(|_| ())
}

/// [`parallelogram`] with `edit` applied before its last joint closes it.
fn parallelogram_with(edit: impl FnOnce(&mut WorkspaceHarness)) -> WorkspaceHarness {
    let mut harness = bars(&[LONG, SHORT, LONG, SHORT]);
    let (x, y) = (20.0, 20.0 * 3f64.sqrt());
    join(
        &mut harness,
        "revolute",
        [3.0, 25.0, 5.0],
        [3.0, 0.0, 5.0],
        [5.0, 60.0],
    );
    join(
        &mut harness,
        "revolute",
        [3.0, 50.0, 5.0],
        [x + 3.0, y, 10.0],
        [5.0, -60.0],
    );
    join(
        &mut harness,
        "revolute",
        [3.0, 75.0, 5.0],
        [x + 103.0, y, 15.0],
        [-5.0, -117.0],
    );
    edit(&mut harness);
    join(
        &mut harness,
        "revolute",
        [104.476, -2.430, 10.0],
        [102.636, -1.431, 5.0],
        [5.0, 0.0],
    );
    harness
}

fn assembly(harness: &WorkspaceHarness) -> Assembly {
    let data = harness
        .view()
        .open_data_by_id::<AssemblyModule>(harness.data());
    data.expect("the assembly is open").persistent.clone()
}

fn angles(harness: &WorkspaceHarness) -> Vec<f64> {
    let assembly = assembly(harness);
    assembly.joints().iter().map(|j| j.angle_deg).collect()
}

/// The stored turn about Z of each part, in degrees.
fn turned(harness: &WorkspaceHarness) -> Vec<f64> {
    let assembly = assembly(harness);
    let parts = assembly.instances().iter();
    parts.map(|i| i.placement.rotation_deg[2]).collect()
}

/// Makes the joints as an app did that saved the assembly before all were solved together.
fn saved_before(harness: &mut WorkspaceHarness) {
    let id = assembly(harness).joints()[0].id;
    harness.change_assembly(AssemblyTransaction::EditJoint {
        id,
        change: JointChange::SetTogether(false),
    });
}

/// Takes the 60 degrees of the crank as its limit `side`.
fn limit_the_crank(harness: &mut WorkspaceHarness, side: &str) {
    harness.msg("editjoint:0");
    harness.msg(&format!("jlimit:{side}_angle"));
    harness.msg("accept");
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
    let stored = turned(&harness);
    assert!((stored[1] - dragged[0]).abs() < 1e-6, "{stored:?}");
    assert!((stored[2] - dragged[0] - 45.0).abs() < 1e-6, "{stored:?}");

    harness.msg("undo");
    assert_eq!(angles(&harness), [30.0, 45.0]);
    let stored = turned(&harness);
    assert!((stored[2] - 75.0).abs() < 1e-6, "{stored:?}");
}

fn lines(harness: &WorkspaceHarness, start: &str) -> Vec<String> {
    let dump = harness.dump();
    dump.into_iter()
        .filter(|line| line.starts_with(start))
        .collect()
}

#[test]
fn a_bar_of_a_loop_drags_with_the_others_as_one_undo_step() {
    let mut harness = parallelogram();
    let instances = lines(&harness, "debug dump instance:");
    let moving = |line: &String| line.contains("freedom=linkage");
    assert_eq!(
        instances.iter().filter(|l| moving(l)).count(),
        3,
        "{instances:#?}"
    );
    let stored = angles(&harness);
    let before = assembly(&harness);
    let entries = harness.project().log_len();
    let (x, y) = (10.0, 10.0 * 3f64.sqrt());

    // The middle of the crank, from 60 to 90 degrees.
    drag(&mut harness, [x, y, 10.0], [0.0, 20.0, 10.0]);
    assert_eq!(angles(&harness), stored, "a drag shows before it stores");
    assert_eq!(harness.project().log_len(), entries);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains(", 90.0, "), "{shown:?}");
    harness.release();

    let dragged = angles(&harness);
    assert_eq!(dragged[0], 90.0);
    assert!((dragged[1] + 90.0).abs() < 1e-6, "{dragged:?}");
    assert!((dragged[2] + 90.0).abs() < 1e-6, "{dragged:?}");
    let parts = turned(&harness);
    assert!((parts[1] - 90.0).abs() < 1e-6, "{parts:?}");
    assert_eq!(
        harness.history_names().0.as_deref(),
        Some("turning Revolute 1")
    );

    harness.msg("undo");
    assert_eq!(
        assembly(&harness),
        before,
        "one undo step brings every bar back"
    );
}

#[test]
fn escape_during_a_drag_through_a_loop_stores_nothing() {
    let mut harness = parallelogram();
    let stored = angles(&harness);
    let entries = harness.project().log_len();
    let (x, y) = (20.0, 20.0 * 3f64.sqrt());

    drag(
        &mut harness,
        [x + 50.0, y, 15.0],
        [x + 20.0, y + 10.0, 15.0],
    );
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("linkage=Some"), "{shown:?}");
    harness.msg("escape");
    harness.release();

    assert_eq!(angles(&harness), stored);
    assert_eq!(harness.project().log_len(), entries);
}

#[test]
fn a_loop_closed_beyond_a_limit_waits_and_says_why() {
    let mut harness = parallelogram_with(|harness| {
        saved_before(harness);
        // Closing the loop turns the crank below it.
        limit_the_crank(harness, "minimum");
    });
    let stored = angles(&harness);
    let (x, y) = (10.0, 10.0 * 3f64.sqrt());

    // Farther out, from 60 to 30 degrees.
    drag(&mut harness, [x, y, 10.0], [y, x, 10.0]);
    let shown = lines(&harness, "debug dump part drag:");
    let reason = "Revolute 1 is past its minimum, 60";
    assert!(shown[0].contains(reason), "{shown:?}");

    // Back in, to 90 degrees.
    let inside = harness.on_screen([0.0, 20.0, 10.0]);
    harness.move_to(inside);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(!shown[0].contains("is past"), "{shown:?}");
    harness.release();
    assert_eq!(stored[0], 60.0);
    assert_eq!(angles(&harness)[0], 90.0);
}

#[test]
fn accept_stores_a_loop_closed_within_a_limit_as_one_undo_step() {
    let free = angles(&parallelogram());
    assert!(
        free[0] > 60.1,
        "closing the loop turns the crank on: {free:?}"
    );

    let mut harness = parallelogram_with(|harness| limit_the_crank(harness, "maximum"));
    let joints = lines(&harness, "debug dump joint:");
    assert!(
        joints.iter().all(|l| l.contains("error=None")),
        "{joints:#?}"
    );
    // With the crank held at 60 degrees the bars are a parallelogram, so only the third turns.
    let closed = angles(&harness);
    assert_eq!(closed[0], 60.0);
    assert!((closed[1] + 60.0).abs() < 1e-6, "{closed:?}");
    assert!((closed[2] + 120.0).abs() < 1e-6, "{closed:?}");

    harness.msg("undo");
    let before = angles(&harness);
    assert_eq!(before.len(), 3, "one undo step takes the last joint back");
    assert_eq!(before, [60.0, -60.0, -117.0]);
}

#[test]
fn a_drag_in_an_old_assembly_stores_no_places() {
    let mut harness = parallelogram_with(saved_before);
    let parts = turned(&harness);
    let (x, y) = (10.0, 10.0 * 3f64.sqrt());
    drag(&mut harness, [x, y, 10.0], [0.0, 20.0, 10.0]);
    harness.release();
    assert_eq!(angles(&harness)[0], 90.0);
    assert_eq!(turned(&harness), parts);
}

#[test]
fn an_angle_the_other_joints_stop_says_where_and_is_stored_as_reached() {
    let mut harness = parallelogram();
    harness.msg("editjoint:1");
    harness.msg("jlimit:maximum_angle");
    harness.msg("value:maximum_angle=-45");
    harness.msg("accept");

    // The coupler turns back as the crank turns, so it stops that at 45 degrees.
    harness.msg("editjoint:0");
    let held = "Angle: Held at 45\u{b0} by the other joints.";
    assert!(harness.ui_text(held).is_none());
    harness.msg("value:angle=30");
    assert!(harness.ui_text(held).is_some(), "{:#?}", harness.dump());
    harness.msg("accept");
    let stored = angles(&harness);
    assert!((stored[0] - 45.0).abs() < 1e-6, "{stored:?}");
}

#[test]
fn a_joint_row_says_where_its_expression_is_held() {
    let mut harness = parallelogram();
    harness.msg("editjoint:1");
    harness.msg("jlimit:maximum_angle");
    harness.msg("value:maximum_angle=-45");
    harness.msg("accept");
    harness.msg("addparam:lean=60 deg");
    harness.msg("editjoint:0");
    harness.msg("value:angle=lean");
    harness.msg("accept");
    let warned = |harness: &WorkspaceHarness| {
        let joints = lines(harness, "debug dump joint:");
        let warning = |line: &String| line.split_once(" warning=").map(|(_, w)| w.to_owned());
        joints.iter().map(warning).collect::<Vec<_>>()
    };
    assert_eq!(warned(&harness), [None, None, None, None]);

    // The coupler turns back as the crank turns, so it stops that at 45 degrees.
    harness.msg("editparamvalue:lean");
    harness.msg("paramexpr:30 deg");
    harness.msg("paramcommit");
    let held = "\"Angle is 30\u{b0}, held at 45\u{b0} by the other joints.\"";
    assert_eq!(warned(&harness), [Some(held.into()), None, None, None]);

    harness.msg("editjoint:0");
    harness.msg("jlimit:minimum_angle");
    harness.msg("value:minimum_angle=50");
    harness.msg("accept");
    let held = "\"Angle is 30\u{b0}, held at the minimum, 50\u{b0}.\"";
    assert_eq!(warned(&harness), [Some(held.into()), None, None, None]);
}

#[test]
fn solving_an_old_assembly_together_waits_for_its_build() {
    let mut shell = ShellHarness::new();
    std::fs::remove_dir_all(shell.projects_dir().join("Examples")).unwrap();
    shell.add_project("Four bar", include_bytes!("data/baselines/four-bar.cadara"));
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.hold_builds();
    // The documents by name: Coupler, Crank, Frame, Linkage, Rocker.
    shell.msg("opendoc:3");
    shell.land_builds();
    let data = shell.tab_data().expect("a document is open");
    let joints = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a project is open");
        let assembly = view.open_data_by_id::<AssemblyModule>(data);
        assembly.expect("an assembly is open").persistent.clone()
    };
    let id = joints(&shell).joints()[0].id;
    shell.change_assembly(
        data,
        AssemblyTransaction::EditJoint {
            id,
            change: JointChange::SetAngle(50.0),
        },
    );
    shell.settle_view();

    shell.workspace_msg("jointmenu:0");
    shell.settle_view();
    assert!(
        shell.shows_text("The model is building"),
        "{:?}",
        shell.texts()
    );
    shell.workspace_msg("solvetogether");
    assert!(!joints(&shell).solves_together());

    shell.land_builds();
    shell.workspace_msg("jointmenu:0");
    shell.settle_view();
    assert!(
        !shell.shows_text("The model is building"),
        "{:?}",
        shell.texts()
    );
    shell.workspace_msg("solvetogether");
    assert!(joints(&shell).solves_together());
}

#[test]
fn a_drop_before_the_build_keeps_where_another_person_moved_the_frame() {
    let mut shell = ShellHarness::new();
    std::fs::remove_dir_all(shell.projects_dir().join("Examples")).unwrap();
    shell.add_project("Four bar", include_bytes!("data/baselines/four-bar.cadara"));
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.hold_builds();
    // The documents by name: Coupler, Crank, Frame, Linkage, Rocker.
    shell.msg("opendoc:3");
    shell.workspace_msg("view:top");
    shell.land_builds();
    shell.workspace_msg("solvetogether");
    shell.land_builds();
    let data = shell.tab_data().expect("a document is open");
    let assembly = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a project is open");
        let assembly = view.open_data_by_id::<AssemblyModule>(data);
        assembly.expect("an assembly is open").persistent.clone()
    };
    let before = assembly(&shell);
    assert!(before.solves_together());
    // The top of the crank next to its hinge on the frame.
    let turn = (before.instances()[1].placement.rotation_deg[2]).to_radians();
    let on_crank = |by: f64| {
        let turn = turn + by.to_radians();
        shell.on_screen([20.0 * turn.cos(), 20.0 * turn.sin(), 10.0])
    };
    let points: Vec<_> = (0..=15_u8).map(|by| on_crank(-f64::from(by))).collect();

    let frame = &before.instances()[0];
    let mut placement = frame.placement;
    placement.translation = [0.0, 0.0, 30.0];
    shell.change_assembly(
        data,
        AssemblyTransaction::EditInstance {
            id: frame.id,
            change: InstanceChange::SetPlacement(placement),
        },
    );
    shell.settle_view();
    shell.drag_view(&points);

    let after = assembly(&shell);
    assert_ne!(after.joints()[0].angle_deg, before.joints()[0].angle_deg);
    let heights = |assembly: &Assembly| -> Vec<f64> {
        let parts = assembly.instances().iter();
        parts.map(|i| i.placement.translation[2]).collect()
    };
    for (height, before) in heights(&after).into_iter().zip(heights(&before)) {
        assert!((height - before - 30.0).abs() < 1e-6, "{height} {before}");
    }
}

#[test]
fn undo_of_a_new_joint_names_it_and_not_the_parts_it_places() {
    let mut harness = parallelogram();
    assert_eq!(
        harness.undo_notice(false).as_deref(),
        Some("Undid Revolute 4")
    );
    assert_eq!(
        harness.undo_notice(true).as_deref(),
        Some("Redid Revolute 4")
    );
    harness.msg("editjoint:0");
    harness.msg("value:angle=70");
    harness.msg("accept");
    assert_eq!(
        harness.undo_notice(false).as_deref(),
        Some("Undid the change to Revolute 1")
    );
}

#[test]
fn an_old_assembly_solves_its_joints_together_as_one_undo_step() {
    let mut harness = parallelogram_with(saved_before);
    assert!(!assembly(&harness).solves_together());
    let saved = assembly(&harness);
    let stored = angles(&harness);

    harness.msg("solvetogether");

    assert!(assembly(&harness).solves_together());
    assert_ne!(angles(&harness), stored, "the loop stays as it stands");
    assert_eq!(
        harness.history_names().0.as_deref(),
        Some("solving joints together")
    );
    harness.msg("undo");
    assert_eq!(assembly(&harness), saved);
}

#[test]
fn a_joint_that_closes_a_loop_takes_limits_where_it_stands() {
    let mut harness = parallelogram();
    harness.msg("editjoint:3");
    let before = angles(&harness);
    let stands = before[3];

    harness.msg("jlimit:maximum_angle");
    harness.msg("accept");

    let limits = assembly(&harness).joints()[3].limits;
    assert!((limits.angle.max.unwrap() - stands).abs() < 1e-6);
    let after = angles(&harness);
    for (angle, before) in after.iter().zip(before) {
        assert!(
            (angle - before).abs() < 1e-6,
            "the limit moved a joint: {after:?}"
        );
    }
    let joints = lines(&harness, "debug dump joint:");
    assert!(
        joints.iter().all(|l| l.contains("error=None")),
        "{joints:#?}"
    );
}
