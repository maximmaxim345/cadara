//! Closing loops of joints and dragging jointed parts in the Assembly workspace, driven without
//! a window.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::flexible::{PlacedValue, Position};
use assembly_module::joint::{JointChange, JointKind};
use assembly_module::number::Number;
use assembly_module::AssemblyModule;
use cadara_lib::harness::{Kinds, ShellHarness, WorkspaceHarness};
use cadara_lib::workspaces::{ASSEMBLY, PART};
use model_cache::ModelCache;
use nalgebra::Isometry3;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::export::{assembly_product, write, Choices, Progress};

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

/// Two bars of 100 mm and three of 40 mm in a loop with two free motions, the first held.
fn five_bars() -> WorkspaceHarness {
    let mut harness = bars(&[LONG, SHORT, LONG, SHORT, SHORT]);
    // The hole each next bar hangs on and how far it turns there.
    let hung = [
        ([0.0, 0.0, 5.0], [5.0, 60.0]),
        ([20.0, 34.641, 10.0], [5.0, -40.0]),
        ([113.969, 68.843, 15.0], [5.0, -92.9]),
        ([125.731, 30.612, 20.0], [-10.0, -54.2]),
    ];
    let mut y = 0.0;
    for ([x, up, top], values) in hung {
        y += 25.0;
        let onto = [x + 3.0, up, top];
        join(&mut harness, "revolute", [3.0, y, 5.0], onto, values);
    }
    let closed = [102.335, -1.880, 5.0];
    join(
        &mut harness,
        "revolute",
        [103.937, -3.173, 10.0],
        closed,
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
    angles_of(&assembly(harness))
}

fn angles_of(assembly: &Assembly) -> Vec<f64> {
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

/// The box of the number on the row that starts with `label`.
fn number_box(harness: &mut WorkspaceHarness, label: &str) -> iced::Point {
    let row = harness.ui_text(label).expect("the row shows").center_y();
    let boxes = harness.ui_fields().into_iter();
    boxes
        .map(|bounds| bounds.center())
        .find(|center| (center.y - row).abs() < 6.0)
        .expect("a number on the row")
}

#[test]
fn a_press_on_a_greyed_limit_checks_it_and_types_into_it() {
    for finger in [false, true] {
        let mut harness = door();
        harness.msg("editjoint:0");
        harness.msg("limits");
        let before = assembly(&harness).joints()[0].clone();
        let greyed = number_box(&mut harness, "Minimum angle");

        if finger {
            harness.ui_tap(greyed);
        } else {
            harness.ui_click(greyed);
        }
        harness.ui_type("-30");
        harness.ui_key("Tab");
        harness.msg("accept");

        let joint = assembly(&harness).joints()[0].clone();
        assert_eq!(joint.limits.angle.min, Some(-30.0), "finger: {finger}");
        assert_eq!(joint.limits.angle.max, None);
        assert_eq!(joint.offset, before.offset);
        assert_eq!(joint.angle_deg, before.angle_deg);
    }
}

#[test]
fn typing_a_minimum_tab_and_a_maximum_checks_both_limits() {
    let mut harness = door();
    harness.msg("editjoint:0");
    harness.msg("limits");
    let before = assembly(&harness).joints()[0].clone();
    let greyed = number_box(&mut harness, "Minimum angle");

    harness.ui_click(greyed);
    for text in ["-30", "90"] {
        for key in text.split("").filter(|key| !key.is_empty()) {
            harness.ui_key(key);
        }
        harness.ui_key("Tab");
    }
    harness.msg("accept");

    let joint = assembly(&harness).joints()[0].clone();
    assert_eq!(joint.limits.angle.min, Some(-30.0));
    assert_eq!(joint.limits.angle.max, Some(90.0));
    assert_eq!(joint.offset, before.offset);
    assert_eq!(joint.angle_deg, before.angle_deg);
}

#[test]
fn typing_after_a_press_on_a_greyed_angle_changes_no_other_number() {
    let mut harness = parallelogram();
    harness.msg("editjoint:3");
    harness.msg("jlimit:maximum_angle");
    let before = harness.ui_field_texts();
    let angle = number_box(&mut harness, "Angle");

    harness.ui_click(angle);
    harness.ui_type("5");
    assert_eq!(harness.ui_field_texts(), before);

    let limit = number_box(&mut harness, "Maximum angle");
    harness.ui_click(limit);
    harness.ui_type("175");
    harness.msg("accept");
    let limits = assembly(&harness).joints()[3].limits;
    assert_eq!(limits.angle.max, Some(175.0));
}

fn offsets(harness: &WorkspaceHarness) -> Vec<[f64; 3]> {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    let joints = data.persistent.joints();
    joints.iter().map(|j| j.offset).collect()
}

/// A bar of 40 mm lying on a held one by a Planar joint.
fn sliding_bar() -> WorkspaceHarness {
    let mut harness = bars(&[LONG, SHORT]);
    join(
        &mut harness,
        "planar",
        [3.0, 25.0, 5.0],
        [3.0, 0.0, 5.0],
        [5.0, 0.0],
    );
    harness
}

#[test]
fn a_planar_part_slides_on_its_plane_as_one_undo_step() {
    let mut harness = sliding_bar();
    let instances = lines(&harness, "debug dump instance:");
    assert!(
        instances[1].contains("freedom=turns+slides across"),
        "{instances:#?}"
    );
    let [stored] = offsets(&harness)[..] else {
        panic!("there is one joint");
    };

    drag(&mut harness, [20.0, 0.0, 10.0], [50.0, 15.0, 10.0]);
    harness.release();

    let [slid] = offsets(&harness)[..] else {
        panic!("there is one joint");
    };
    let moved: Vec<f64> = (slid.iter().zip(stored))
        .map(|(a, b)| (a - b).abs())
        .collect();
    assert_eq!(moved, [30.0, 15.0, 0.0], "{stored:?} {slid:?}");
    assert_eq!(angles(&harness), [0.0]);

    harness.msg("undo");
    assert_eq!(offsets(&harness), [stored]);
}

#[test]
fn the_dialog_of_a_planar_joint_sets_and_limits_its_offsets() {
    let mut harness = sliding_bar();
    harness.msg("editjoint:0");
    harness.msg("value:x_offset=12");
    harness.msg("value:y_offset=-7");
    harness.msg("jlimit:maximum_x_offset");
    harness.msg("value:maximum_x_offset=10");
    assert_eq!(offsets_of_draft(&harness), "offset=[10.0, -7.0, 5.0]");

    harness.msg("jaxis:x");
    let axis = offsets_of_draft(&harness);
    assert_eq!(axis, "offset=[5.0, 10.0, -7.0]");
    harness.msg("jaxis:z");
    harness.msg("jtype:slider");
    assert_eq!(offsets_of_draft(&harness), "offset=[0.0, 0.0, 5.0]");
}

#[test]
fn a_motion_switched_there_and_back_forgets_the_typed_offset() {
    let mut harness = sliding_bar();
    harness.msg("editjoint:0");
    harness.msg("value:x_offset=12");
    harness.msg("jtype:slider");
    harness.msg("jtype:planar");
    assert_eq!(offsets_of_draft(&harness), "offset=[0.0, 0.0, 5.0]");
    assert_eq!(
        harness.ui_text("X offset: Held at the maximum, 0 mm."),
        None
    );
    harness.ui_key("Tab");
    assert_eq!(offsets_of_draft(&harness), "offset=[0.0, 0.0, 5.0]");
    harness.msg("accept");
    assert_eq!(offsets(&harness), [[0.0, 0.0, 5.0]]);
}

#[test]
fn a_planar_part_slid_along_x_keeps_the_expression_of_y() {
    let mut harness = sliding_bar();
    harness.msg("editjoint:0");
    harness.msg("value:y_offset=10+2.3");
    harness.msg("accept");
    let bound = |harness: &WorkspaceHarness| {
        let view = harness.view();
        let data = view
            .open_data_by_id::<AssemblyModule>(harness.data())
            .expect("the assembly is open");
        data.persistent.joints()[0].expressions.clone()
    };
    let expression = bound(&harness);
    let [before] = offsets(&harness)[..] else {
        panic!("there is one joint");
    };

    drag(&mut harness, [20.0, 10.0, 10.0], [50.0, 10.0, 10.0]);
    harness.release();

    let [slid] = offsets(&harness)[..] else {
        panic!("there is one joint");
    };
    assert_eq!((slid[0] - before[0]).abs(), 30.0);
    assert_eq!(slid[1], before[1]);
    assert_eq!(bound(&harness), expression);
}

/// A bar of 40 mm held at the center of a hole by a Ball joint.
fn hanging_bar() -> WorkspaceHarness {
    let mut harness = bars(&[LONG, SHORT]);
    join(
        &mut harness,
        "ball",
        [3.0, 25.0, 5.0],
        [3.0, 0.0, 5.0],
        [5.0, 0.0],
    );
    harness
}

/// The angle, tilt and direction of the first joint.
fn ball_turn(harness: &WorkspaceHarness) -> [f64; 3] {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    let joint = &data.persistent.joints()[0];
    let swing = joint.swing;
    [joint.angle_deg, swing.tilt_deg, swing.direction_deg]
}

#[test]
fn a_ball_part_rolls_about_its_center_as_one_undo_step() {
    let mut harness = hanging_bar();
    let instances = lines(&harness, "debug dump instance:");
    assert!(
        instances[1].contains("freedom=turns every way"),
        "{instances:#?}"
    );
    assert_eq!(ball_turn(&harness), [0.0; 3]);
    let stored = offsets(&harness);

    // Halfway toward its center on screen the end of the bar stands 60 degrees up.
    drag(&mut harness, [30.0, 0.0, 10.0], [15.0, 0.0, 10.0]);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("Tilt 60"), "{shown:?}");
    harness.release();

    let [angle, tilt, direction] = ball_turn(&harness);
    assert_eq!((angle, tilt), (0.0, 60.0));
    assert!((direction.abs() - 180.0).abs() < 1.0, "{direction}");
    assert_eq!(offsets(&harness), stored);

    harness.msg("undo");
    assert_eq!(ball_turn(&harness), [0.0; 3]);
}

#[test]
fn a_ball_part_stops_at_its_maximum_tilt() {
    let mut harness = hanging_bar();
    harness.msg("editjoint:0");
    harness.msg("jlimit:maximum_tilt");
    harness.msg("value:maximum_tilt=25");
    harness.msg("accept");

    drag(&mut harness, [30.0, 0.0, 10.0], [15.0, 0.0, 10.0]);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("(maximum)"), "{shown:?}");
    harness.release();

    assert_eq!(ball_turn(&harness)[1], 25.0);
}

#[test]
fn the_dialog_of_a_ball_joint_sets_and_limits_its_tilt() {
    let mut harness = hanging_bar();
    harness.msg("editjoint:0");
    harness.msg("value:tilt=30");
    harness.msg("value:direction=45");
    harness.msg("value:angle=400");
    harness.msg("jlimit:maximum_tilt");
    harness.msg("value:maximum_tilt=20");
    harness.msg("value:maximum_tilt=200");
    let joints = lines(&harness, "debug dump joint:");
    assert!(
        joints[0].contains("angle=400 tilt=30 direction=45"),
        "a refused limit gives the tilt back: {joints:?}"
    );
    harness.msg("value:maximum_tilt=20");
    let joints = lines(&harness, "debug dump joint:");
    assert!(
        joints[0].contains("angle=400 tilt=20 direction=45"),
        "{joints:?}"
    );
    harness.msg("accept");
    assert_eq!(ball_turn(&harness), [400.0, 20.0, 45.0]);

    harness.msg("editjoint:0");
    harness.msg("jtype:revolute");
    harness.msg("accept");
    assert_eq!(ball_turn(&harness), [400.0, 0.0, 0.0]);
}

#[test]
fn a_ball_switched_to_another_motion_and_back_forgets_the_typed_tilt() {
    let mut harness = hanging_bar();
    harness.msg("editjoint:0");
    harness.msg("value:tilt=30");
    harness.msg("value:direction=45");
    harness.msg("jtype:revolute");
    harness.msg("jtype:ball");
    harness.ui_key("Tab");
    assert_eq!(harness.ui_text("Tilt: Held at the maximum, 0°."), None);
    harness.msg("accept");
    assert_eq!(ball_turn(&harness), [0.0; 3]);
}

#[test]
fn the_offset_arrow_of_a_tilted_ball_stays_on_the_joint_axis() {
    let mut harness = hanging_bar();
    harness.msg("editjoint:0");
    let arrow = |harness: &WorkspaceHarness| {
        lines(harness, "debug dump offset arrow:")[0]
            .split("grab=")
            .nth(1)
            .expect("the line names where to grab the arrow")
            .to_owned()
    };
    harness.msg("view:front");
    let upright = arrow(&harness);
    assert!(upright.starts_with("Some"), "{upright}");
    harness.msg("value:tilt=60");
    assert_eq!(arrow(&harness), upright);
}

/// What the dump says the open joint's offsets are.
fn offsets_of_draft(harness: &WorkspaceHarness) -> String {
    let joints = lines(harness, "debug dump joint:");
    let line = &joints[0];
    let start = line.find("offset=").expect("the line names the offsets");
    let end = line[start..].find(']').expect("the offsets end") + start;
    line[start..=end].to_owned()
}

/// A bar of 40 mm hinged at 30 degrees on a held one.
fn door() -> WorkspaceHarness {
    let mut harness = bars(&[LONG, SHORT]);
    join(
        &mut harness,
        "revolute",
        [3.0, 25.0, 5.0],
        [3.0, 0.0, 5.0],
        [5.0, 30.0],
    );
    harness
}

/// How far below the first the second instance of [`cabinet`] is placed.
const BELOW: f64 = -60.0;

/// An assembly seen from above that places `placed` twice, the first held and the second free.
fn cabinet(mut placed: WorkspaceHarness) -> WorkspaceHarness {
    placed.create_tab(ASSEMBLY, "/Cabinet");
    for y in [0.0, BELOW] {
        placed.msg("insertsrc:0");
        placed.msg("value:x=0");
        placed.msg(&format!("value:y={y}"));
        placed.msg("accept");
    }
    placed.msg("view:top");
    placed.msg("fit");
    placed
}

/// The middle of the leaf of the door [`BELOW`], open by `angle` degrees.
fn leaf(angle: f64) -> [f64; 3] {
    let angle = angle.to_radians();
    [
        20.0 * angle.cos(),
        20.0f64.mul_add(angle.sin(), BELOW),
        10.0,
    ]
}

/// The angles and offsets instance `index` has for itself.
fn positions(harness: &WorkspaceHarness, index: usize) -> Option<Vec<[Option<f64>; 2]>> {
    let assembly = assembly(harness);
    let flexible = assembly.instances()[index].flexible.as_ref()?;
    Some(
        flexible
            .iter()
            .map(|at| [at.angle_deg, at.offset])
            .collect(),
    )
}

/// The assembly instance `index` places.
fn assembly_inside(harness: &WorkspaceHarness, index: usize) -> Assembly {
    let source = assembly(harness).instances()[index].source;
    let view = harness.view();
    let inside = view.open_data_by_id::<AssemblyModule>(source).unwrap();
    inside.persistent.clone()
}

#[test]
fn flexible_rows_survive_a_loop_and_keep_both_sibling_positions() {
    let door = door();
    let inside = door.data();
    let mut harness = cabinet(door);
    harness.msg("partflexible:0");
    harness.msg("partflexible:1");
    let outside = harness.data();
    let placed = assembly(&harness);
    let mut back = placed.instances()[0].clone();
    back.source = outside;
    back.id = Uuid::new_v4();
    let moving = assembly_module::tool::positions::moving_joints(harness.view(), &back);
    assert_eq!(moving.len(), 2);
    for (joint, instance) in moving.iter().zip(placed.instances()) {
        assert_eq!(joint.path, [instance.id]);
    }

    // The opposite placement arrives from another branch.
    harness.show_tab_of(inside);
    harness.change_assembly(AssemblyTransaction::AddInstance(back));
    for (data, count) in [(inside, 1), (outside, 2)] {
        harness.show_tab_of(data);
        let notes = lines(&harness, "debug dump positions:");
        assert_eq!(notes.len(), count);
        assert!(
            notes
                .iter()
                .all(|line| line.contains(r#"note=Some("flexible")"#)),
            "{notes:?}"
        );
        let rows = lines(&harness, "debug dump instance:");
        let errors = rows
            .iter()
            .filter(|line| line.contains("contains this assembly"));
        assert_eq!(errors.count(), count, "{rows:?}");
    }
}

#[test]
fn pulling_a_leaf_opens_the_door_of_a_flexible_instance_alone() {
    let door = door();
    let document = door.data();
    let own = assembly(&door);
    let mut harness = cabinet(door);
    harness.msg("partmenu:1");
    let note = harness.ui_text("Its joints can move here too");
    assert!(note.is_some(), "the menu says what `Make flexible` does");
    harness.msg("escape");
    harness.msg("partflexible:1");
    assert_eq!(positions(&harness, 1), Some(Vec::new()));
    let made = harness.history_names().0;
    assert_eq!(made.as_deref(), Some("making Assembly 2 flexible"));
    let placed = assembly(&harness);

    drag(&mut harness, leaf(30.0), leaf(75.0));
    assert_eq!(assembly(&harness), placed, "a drag stores on release");
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("Angle 75"), "{shown:?}");
    harness.release();

    let dragged = positions(&harness, 1).unwrap();
    assert!((dragged[0][0].unwrap() - 75.0).abs() < 1.0, "{dragged:?}");
    let mut rest = assembly(&harness);
    assert_eq!(rest.instances()[0], placed.instances()[0]);
    assert_eq!(
        rest.instances()[1].placement,
        placed.instances()[1].placement
    );
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("moving parts of Assembly 2"));
    let view = harness.view();
    let source = view.open_data_by_id::<AssemblyModule>(document).unwrap();
    assert_eq!(*source.persistent, own, "the document stays as it is");

    // The leaf is where the drag left it, so it is grabbed there and a click moves nothing.
    drag(&mut harness, leaf(75.0), leaf(75.0));
    harness.release();
    assert_eq!(positions(&harness, 1).unwrap(), dragged);

    harness.msg("undo");
    rest = assembly(&harness);
    assert_eq!(rest, placed, "one undo step shuts the door");
}

/// The corners of the label of a part drag and of the lock mark, in window pixels.
fn label_and_lock(harness: &WorkspaceHarness) -> [[f32; 4]; 2] {
    let line = &lines(harness, "debug dump drag label:")[0];
    let corners = |name: &str| {
        let (_, rest) = line.split_once(&format!("{name}=Some([")).unwrap();
        let (numbers, _) = rest.split_once(']').unwrap();
        let numbers: Vec<f32> = numbers.split(", ").map(|n| n.parse().unwrap()).collect();
        numbers.try_into().unwrap()
    };
    ["at", "lock"].map(corners)
}

#[test]
fn the_label_of_a_drag_inside_a_held_instance_never_meets_its_lock_mark() {
    let mut harness = cabinet(door());
    harness.msg("partflexible:0");
    let held = assembly(&harness).instances()[0].id;
    harness.select_parts(&[held]);
    let end = |angle: f64| {
        let (sin, cos) = angle.to_radians().sin_cos();
        [44.0 * cos, 44.0 * sin, 10.0]
    };
    harness.move_to(harness.on_screen(end(30.0)));
    harness.press();
    let mut moved = 0;
    for angle in (-30..=80).rev() {
        let cursor = harness.on_screen(end(f64::from(angle)));
        harness.move_to(cursor);
        let [label, lock] = label_and_lock(&harness);
        let apart = label[2] <= lock[0]
            || label[0] >= lock[2]
            || label[3] <= lock[1]
            || label[1] >= lock[3];
        assert!(apart, "at {angle} degrees {label:?} meets {lock:?}");
        let usual = [cursor.x + 14.0, cursor.y + 18.0];
        moved += u32::from((label[0] - usual[0]).hypot(label[1] - usual[1]) > 2.0);
    }
    harness.release();
    assert!(
        (5..105).contains(&moved),
        "it left its usual place {moved} times"
    );
}

/// Where the part inside instance `index` that lies on top of it stands.
fn stands(harness: &WorkspaceHarness, index: usize) -> Isometry3<f64> {
    let id = assembly(harness).instances()[index].id;
    let state = harness.view_state();
    let model = &state.view.model.as_ref().expect("the assembly shows").0;
    let part = model.occurrences.iter().find(|o| o.id == id).unwrap();
    let inside = part.source.occurrences.last();
    part.placement * inside.map_or_else(Isometry3::identity, |inside| inside.placement)
}

/// Whether the snaps of the joint `index` are turned.
fn snaps_turned(harness: &WorkspaceHarness, index: usize) -> [bool; 2] {
    let assembly = assembly(harness);
    let joint = &assembly.joints()[index];
    [&joint.first, &joint.second].map(|snap| snap.as_ref().unwrap().turned.is_some())
}

fn assert_same(one: &Isometry3<f64>, other: &Isometry3<f64>) {
    let off = one.inv_mul(other);
    let near = off.translation.vector.norm() < 1e-6 && off.rotation.angle() < 1e-6;
    assert!(near, "{one} is not {other}");
}

#[test]
fn a_bar_on_a_leaf_stays_on_it_when_its_door_becomes_flexible_and_rigid_again() {
    let mut harness = cabinet(door());
    harness.msg(&format!("insertsrc:{SHORT}"));
    harness.msg("value:x=0");
    harness.msg(&format!("value:y={}", 2.0 * BELOW));
    harness.msg("accept");
    harness.msg("view:top");
    harness.msg("fit");
    let end = [20.0 * 3f64.sqrt() + 3.0, 20.0 + BELOW, 10.0];
    let start = [3.0, 2.0 * BELOW, 5.0];
    join(&mut harness, "rigid", start, end, [5.0, 45.0]);
    let on_leaf = |harness: &WorkspaceHarness| stands(harness, 1).inv_mul(&stands(harness, 2));
    let (rigid, bar) = (assembly(&harness), stands(&harness, 2));
    let lies = on_leaf(&harness);

    harness.msg("partflexible:1");
    let flexible = assembly(&harness);
    assert_eq!(snaps_turned(&harness, 0), [false, true]);
    assert_eq!(flexible.joints()[0].angle_deg, 45.0);
    assert_same(&stands(&harness, 2), &bar);
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("making Assembly 2 flexible"));
    harness.msg("undo");
    assert_eq!(assembly(&harness), rigid, "one undo step");
    harness.msg("redo");
    assert_eq!(assembly(&harness), flexible);

    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=75");
    harness.msg("accept");
    assert_same(&on_leaf(&harness), &lies);
    harness.msg("partflexible:1");
    assert_eq!(snaps_turned(&harness, 0), [false, false]);
    assert_same(&stands(&harness, 2), &bar);
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("making Assembly 2 rigid"));

    // A click on its own marker picks the snap again, without what the switch left on it.
    harness.msg("partflexible:1");
    // The bar covers it from above.
    harness.msg("parthide:2");
    harness.msg("editjoint:0");
    harness.msg("field:second");
    harness.click_world(end);
    harness.msg("accept");
    assert_eq!(snaps_turned(&harness, 0), [false, false]);
    let turned = bar.rotation.angle_to(&stands(&harness, 2).rotation);
    assert!((turned.to_degrees() - 30.0).abs() < 1e-6, "{turned}");
}

#[test]
fn a_part_no_joint_moves_drags_the_whole_flexible_instance() {
    let mut harness = cabinet(door());
    let before = assembly(&harness).instances()[1].placement;

    // The leaf of a rigid instance takes all of it along.
    drag(&mut harness, leaf(30.0), leaf(75.0));
    harness.release();
    assert_ne!(assembly(&harness).instances()[1].placement, before);
    harness.msg("undo");

    // So does the held bar of a flexible one, at its far end the leaf doesn't cover.
    harness.msg("partflexible:1");
    let held = [70.0, BELOW, 5.0];
    drag(&mut harness, held, [80.0, BELOW - 10.0, 5.0]);
    harness.release();
    assert_ne!(assembly(&harness).instances()[1].placement, before);
    assert_eq!(positions(&harness, 1), Some(Vec::new()));
}

#[test]
fn a_loop_inside_a_flexible_instance_drags_together() {
    let mut harness = cabinet(parallelogram());
    harness.msg("partflexible:1");
    let (x, y) = (10.0, 10.0 * 3f64.sqrt());

    // The middle of the crank, from 60 to 90 degrees.
    drag(
        &mut harness,
        [x, y + BELOW, 10.0],
        [0.0, 20.0 + BELOW, 10.0],
    );
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("linkage=Some"), "{shown:?}");
    harness.release();

    let angles: Vec<f64> = (positions(&harness, 1).unwrap().iter())
        .filter_map(|at| at[0])
        .collect();
    assert!(angles.len() >= 3, "{angles:?}");
    assert!(
        angles.iter().all(|a| (a.abs() - 90.0).abs() < 1.0),
        "{angles:?}"
    );
    let failed = lines(&harness, "debug dump instance:");
    assert!(
        failed.iter().all(|l| l.contains("errors=[]")),
        "{failed:#?}"
    );
}

#[test]
fn a_position_typed_before_a_switch_of_units_keeps_its_angle() {
    let mut harness = cabinet(door());
    harness.msg("partflexible:0");
    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=75");
    harness.msg("units:rad");
    harness.msg("accept");
    assert_eq!(positions(&harness, 0), Some(vec![[Some(75.0), None]]));
    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=1");
    harness.msg("accept");
    let turned = Some(1f64.to_degrees());
    assert_eq!(positions(&harness, 0), Some(vec![[turned, None]]));
}

#[test]
fn the_positions_dialog_sets_what_a_drag_does_within_the_limits() {
    let mut harness = door();
    harness.msg("editjoint:0");
    harness.msg("jlimit:maximum_angle");
    harness.msg("value:maximum_angle=110");
    harness.msg("accept");
    let mut harness = cabinet(harness);
    harness.msg("partflexible:0");
    let start = assembly(&harness);

    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=90");
    harness.msg("position:Revolute_1=200");
    let note = lines(&harness, "debug dump positions:");
    let held = "Revolute 1 angle=110 in document=30 said=Held at the maximum, 110\u{b0}.";
    assert!(note[0].contains(held), "{note:?}");
    assert!(note[0].contains("flexible, 110\u{b0}"), "{note:?}");
    harness.msg("position:Revolute_1=half");
    harness.msg("accept");
    assert_eq!(assembly(&harness), start, "no value, so nothing to accept");
    harness.msg("position:Revolute_1=30*3");
    harness.msg("accept");
    assert_eq!(positions(&harness, 0), Some(vec![[Some(90.0), None]]));

    harness.msg("partpositions:0");
    harness.msg("positionreset:Revolute_1");
    harness.msg("accept");
    assert_eq!(positions(&harness, 0), Some(Vec::new()));
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("resetting Revolute 1 of Assembly"));
    harness.msg("undo");
    harness.msg("undo");
    assert_eq!(assembly(&harness), start, "each Accept is one undo step");

    harness.msg("redo");
    harness.msg("partflexible:0");
    assert_eq!(positions(&harness, 0), None);
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("making Assembly rigid"));
}

/// An assembly seen from above that places `placed` once, flexible and turned by 90 degrees.
fn turned_cabinet(mut placed: WorkspaceHarness) -> WorkspaceHarness {
    placed.create_tab(ASSEMBLY, "/Cabinet");
    placed.msg("insertsrc:0");
    for value in ["rotate_z=90", "x=0", "y=0"] {
        placed.msg(&format!("value:{value}"));
    }
    placed.msg("accept");
    placed.msg("partflexible:0");
    placed.msg("view:top");
    placed.msg("fit");
    placed
}

/// What the first instance has for its only joint that differs from the document.
fn placed_value(harness: &WorkspaceHarness) -> PlacedValue {
    let assembly = assembly(harness);
    let flexible = assembly.instances()[0].flexible.as_ref();
    let mut values = flexible.expect("it is flexible").iter();
    values.next().cloned().unwrap_or_default()
}

#[test]
fn a_planar_part_of_a_flexible_instance_slides_for_it_alone() {
    let door = sliding_bar();
    let own = assembly(&door);
    let mut harness = turned_cabinet(door);
    let placed = assembly(&harness);

    drag(&mut harness, [0.0, 20.0, 10.0], [-15.0, 50.0, 10.0]);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("X offset"), "{shown:?}");
    harness.release();

    let slid = placed_value(&harness);
    let moved = slid.across.map(|at| at.map(f64::abs));
    assert_eq!(moved, [Some(30.0), Some(15.0)], "{slid:?}");
    assert_eq!((slid.angle_deg, slid.offset), (None, None));
    let at = stands(&harness, 0).translation.vector;
    assert!(
        (at.x + 15.0).abs() < 1e-6 && (at.y - 30.0).abs() < 1e-6,
        "{at}"
    );
    assert_eq!(assembly_inside(&harness, 0), own);

    harness.msg("partpositions:0");
    harness.msg("position:Planar_1/x_offset=12");
    let note = lines(&harness, "debug dump positions:");
    assert!(
        note[0].contains("Planar 1 x offset=12 in document=0"),
        "{note:?}"
    );
    harness.msg("position:Planar_1/angle=40");
    harness.msg("accept");
    let typed = placed_value(&harness);
    assert_eq!(typed.across, [Some(12.0), slid.across[1]]);
    assert_eq!(typed.angle_deg, Some(40.0));

    harness.msg("undo");
    harness.msg("undo");
    assert_eq!(assembly(&harness), placed);
}

#[test]
fn a_ball_part_of_a_flexible_instance_rolls_for_it_alone() {
    let door = hanging_bar();
    let own = assembly(&door);
    let mut harness = turned_cabinet(door);
    let placed = assembly(&harness);

    // As in its own document, turned with the instance.
    drag(&mut harness, [0.0, 30.0, 10.0], [0.0, 15.0, 10.0]);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("Tilt 60"), "{shown:?}");
    harness.release();

    let rolled = placed_value(&harness);
    assert_eq!((rolled.angle_deg, rolled.tilt_deg), (None, Some(60.0)));
    let direction = rolled.direction_deg.expect("it leans");
    assert!((direction.abs() - 180.0).abs() < 1.0, "{direction}");
    assert_eq!(assembly_inside(&harness, 0), own);

    harness.msg("partpositions:0");
    harness.msg("position:Ball_1/direction=45");
    harness.msg("position:Ball_1/tilt=200");
    let note = lines(&harness, "debug dump positions:");
    let held = "Ball 1 tilt=180 in document=0 said=Held at the maximum, 180\u{b0}.";
    assert!(note[0].contains(held), "{note:?}");
    harness.msg("position:Ball_1/tilt=20");
    harness.msg("accept");
    let typed = placed_value(&harness);
    assert_eq!(typed.tilt_deg, Some(20.0));
    assert_eq!(typed.direction_deg, Some(45.0));

    harness.msg("partpositions:0");
    harness.msg("positionreset:Ball_1/tilt");
    harness.msg("positionreset:Ball_1/direction");
    harness.msg("accept");
    assert_eq!(assembly(&harness), placed);
}

#[test]
fn a_loop_saved_before_goes_back_to_its_document_too() {
    let mut harness = cabinet(parallelogram_with(saved_before));
    harness.msg("partflexible:1");
    let start = assembly(&harness);
    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=90");
    harness.msg("accept");
    let angles = turns(&harness, 1);
    assert!(angles.contains(&90.0) && angles.len() >= 3, "{angles:?}");
    harness.msg("partpositions:1");
    harness.msg("positionreset:Revolute_1");
    harness.msg("accept");
    assert_eq!(assembly(&harness), start);
}

#[test]
fn a_joint_two_levels_down_is_named_with_the_whole_way_to_it() {
    let mut harness = cabinet(door());
    harness.msg("partflexible:0");
    harness.msg("partflexible:1");
    harness.create_tab(ASSEMBLY, "/Kitchen");
    // The cabinet, after the bars and the door.
    harness.msg("insertsrc:1");
    harness.msg("accept");
    harness.msg("partflexible:0");
    harness.msg("partpositions:0");
    harness.msg("position:Assembly_2,_Revolute_1=90");
    let note = lines(&harness, "debug dump positions:");
    assert!(
        note[0].contains("Assembly 2, Revolute 1 angle=90 in document=30"),
        "{note:?}"
    );
    assert!(
        note[0].contains("Assembly, Revolute 1 angle=30 "),
        "{note:?}"
    );
    harness.msg("accept");
    let name = harness.history_names().0.unwrap();
    assert!(name.starts_with("moving parts of "), "{name}");
    harness.msg("partpositions:0");
    harness.msg("positionreset:Assembly_2,_Revolute_1");
    harness.msg("accept");
    let name = harness.history_names().0.unwrap();
    assert!(
        name.starts_with("resetting Assembly 2, Revolute 1 of "),
        "{name}"
    );
}

/// The angles the joints of instance `index` have for themselves, without their signs.
fn turns(harness: &WorkspaceHarness, index: usize) -> Vec<f64> {
    (positions(harness, index).unwrap().iter())
        .filter_map(|at| at[0].map(f64::abs))
        .collect()
}

/// The angle at which the first joint of the second instance stands.
fn crank_stands(harness: &WorkspaceHarness) -> f64 {
    stands_inside(harness, 0)
}

/// The angle the joint `index` of the flexible instance stands at.
fn stands_inside(harness: &WorkspaceHarness, index: usize) -> f64 {
    let cache = ModelCache::new(modules::kinds());
    let shown = cache.shown(harness.view(), harness.data()).unwrap();
    let built = shown.output::<assembly_module::build::BuiltAssembly>();
    let id = assembly(harness).instances()[1].id;
    let joint = assembly_inside(harness, 1).joints()[index].id;
    let built = built.unwrap();
    let stands = built.inside(id).unwrap().stands(joint);
    stands.unwrap().angle_deg
}

/// Gives a joint of the first instance on screen, or of one inside it, an angle and leaves the others.
fn turn_alone(harness: &mut WorkspaceHarness, index: usize, path: Vec<Uuid>, joint: Uuid, to: f64) {
    let id = assembly(harness).instances()[index].id;
    harness.change_assembly(AssemblyTransaction::EditInstance {
        id,
        change: InstanceChange::SetPosition(Position {
            path,
            joint,
            number: Number::Angle,
            value: Some(to),
        }),
    });
}

#[test]
fn the_angle_a_joint_has_stored_can_be_typed_where_its_loop_no_longer_closes() {
    let mut harness = cabinet(parallelogram());
    harness.msg("partflexible:1");
    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=90");
    harness.msg("accept");
    // As when a bar gets longer after the angles were stored.
    let rocker = assembly_inside(&harness, 1).joints()[2].id;
    turn_alone(&mut harness, 1, Vec::new(), rocker, -80.0);
    let stands = crank_stands(&harness);
    assert!((stands - 90.0).abs() < 1e-6, "the crank stands at {stands}");
    let stands = stands_inside(&harness, 2);
    assert!((stands + 80.0).abs() > 0.1, "the rocker stands at {stands}");

    harness.msg("partpositions:1");
    harness.msg("position:Revolute_3=-80");
    harness.msg("accept");
    let stands = stands_inside(&harness, 2);
    assert!(
        (stands + 80.0).abs() < 1e-6,
        "the rocker stands at {stands}"
    );
}

#[test]
fn the_angle_of_the_document_can_be_typed_in_a_loop_saved_before() {
    let mut harness = cabinet(parallelogram_with(saved_before));
    harness.msg("partflexible:1");
    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=60");
    harness.msg("accept");
    let stands = crank_stands(&harness);
    assert!((stands - 60.0).abs() < 1e-6, "the crank stands at {stands}");
    let placed = assembly(&harness);
    let flexible = placed.instances()[1].flexible.as_ref().unwrap();
    let crank = assembly_inside(&harness, 1).joints()[0].id;
    assert_eq!(flexible.get(&[], crank, Number::Angle), None);
    assert!(!flexible.is_empty(), "the others follow the crank");
}

#[test]
fn a_reset_joint_follows_its_document_where_its_loop_stays_apart() {
    let mut harness = cabinet(five_bars());
    harness.msg("partflexible:1");
    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=90");
    harness.msg("position:Revolute_2=-90");
    harness.msg("accept");
    let joints = assembly_inside(&harness, 1).joints().to_vec();
    let own = |harness: &WorkspaceHarness, index: usize| {
        let placed = assembly(harness);
        let flexible = placed.instances()[1].flexible.as_ref().unwrap();
        flexible.get(&[], joints[index].id, Number::Angle)
    };
    assert!(own(&harness, 0).is_some());
    assert_eq!(own(&harness, 1), Some(-90.0));

    harness.msg("partpositions:1");
    harness.msg("positionreset:Revolute_1");
    harness.msg("accept");
    assert_eq!(own(&harness, 0), None);
    assert!(own(&harness, 1).is_some(), "the other joint stays apart");
    let stands = crank_stands(&harness);
    let document = joints[0].angle_deg;
    assert!((stands - document).abs() < 1e-6, "{stands} {document}");
    let name = harness.history_names().0;
    let reset = "resetting Revolute 1 of Assembly 2";
    assert_eq!(name.as_deref(), Some(reset));
}

#[test]
fn an_angle_the_loop_of_a_flexible_instance_stops_says_where() {
    let mut harness = parallelogram();
    limit_the_crank(&mut harness, "maximum");
    let mut harness = cabinet(harness);
    harness.msg("partflexible:1");
    harness.msg("partpositions:1");
    // The coupler turns back as the crank turns, which stops at 60 degrees.
    harness.msg("position:Revolute_2=-90");
    let note = lines(&harness, "debug dump positions:");
    let held = "said=Held at -61.5\u{b0} by the other joints.";
    assert!(note[0].contains(held), "{note:?}");
}

#[test]
fn an_angle_stored_beyond_what_the_loop_allows_goes_as_near_as_its_limits_let_it() {
    let mut harness = cabinet(parallelogram_with(|harness| {
        harness.msg("editjoint:2");
        harness.msg("jlimit:minimum_angle");
        harness.msg("value:minimum_angle=-125");
        harness.msg("jlimit:maximum_angle");
        harness.msg("value:maximum_angle=-110");
        harness.msg("accept");
    }));
    harness.msg("partflexible:1");
    let crank = assembly_inside(&harness, 1).joints()[0].id;
    // The third joint stands at the crank's angle less 180 degrees.
    for (stored, stands) in [(150.0, 70.0), (0.0, 55.0), (60.0, 60.0)] {
        turn_alone(&mut harness, 1, Vec::new(), crank, stored);
        let note = lines(&harness, "debug dump positions:");
        assert!(note[0].contains("fails=None"), "{note:?}");
        let at = [0, 2].map(|index| stands_inside(&harness, index));
        let near = (at[0] - stands).abs() < 1e-4 && (at[1] - (stands - 180.0)).abs() < 1e-4;
        assert!(near, "{stored} stands at {at:?}");
    }
}

#[test]
fn the_dialog_names_the_motion_link_that_fails_and_the_way_to_it() {
    let mut harness = cabinet(geared());
    harness.msg("partflexible:0");
    harness.msg("partflexible:1");
    let inside = assembly_inside(&harness, 1);
    let second = assembly(&harness).instances()[1].id;
    harness.create_tab(ASSEMBLY, "/Kitchen");
    // The cabinet, after the bars and the linked doors.
    harness.msg("insertsrc:1");
    harness.msg("accept");
    harness.msg("partflexible:0");
    turn_alone(&mut harness, 0, vec![second], inside.joints()[0].id, 90.0);
    let note = lines(&harness, "debug dump positions:");
    assert!(note[0].contains("fails=None"), "{note:?}");
    turn_alone(&mut harness, 0, vec![second], inside.joints()[1].id, 10.0);
    let note = lines(&harness, "debug dump positions:");
    let fails = "fails=Some(\"Assembly 2, Motion link 1 keeps a joint off its position. Give one of them another value or Reset it.\")";
    assert!(note[0].contains(fails), "{note:?}");
}

#[test]
fn an_angle_typed_before_the_flexible_instance_is_built_moves_its_loop_too() {
    let mut shell = ShellHarness::new();
    std::fs::remove_dir_all(shell.projects_dir().join("Examples")).unwrap();
    shell.add_project("Four bar", include_bytes!("data/baselines/four-bar.cadara"));
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    // Opening the first tab of a project makes its cache.
    shell.msg("opendoc:0");
    shell.hold_builds();
    shell.msg("newassembly");
    // The other documents by name: Coupler, Crank, Frame, Linkage, Rocker.
    shell.workspace_msg("insertsrc:3");
    shell.workspace_msg("accept");
    shell.land_builds();
    shell.workspace_msg("partflexible:0");
    shell.workspace_msg("partpositions:0");
    shell.workspace_msg("position:Revolute_1=100");
    shell.workspace_msg("accept");
    let data = shell.tab_data().expect("a document is open");
    let view = shell.project_view().expect("a project is open");
    let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    let flexible = assembly.persistent.instances()[0].flexible.clone();
    assert_eq!(flexible.unwrap().iter().count(), 4);
}

#[test]
fn an_angle_typed_for_a_joint_of_a_loop_moves_the_loop_with_it() {
    let mut harness = cabinet(parallelogram());
    harness.msg("partflexible:1");
    let start = assembly(&harness);
    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=9");
    harness.msg("position:Revolute_1=90");
    let note = lines(&harness, "debug dump positions:");
    assert!(note[0].contains("Revolute 1 angle=90 in"), "{note:?}");
    harness.msg("accept");

    let angles = turns(&harness, 1);
    assert_eq!(angles.len(), 4, "{angles:?}");
    assert!(angles.contains(&90.0), "typed as it is: {angles:?}");
    for angle in &angles {
        assert!((angle - 90.0).abs() < 1e-3, "{angles:?}");
    }
    let failed = lines(&harness, "debug dump instance:");
    assert!(
        failed.iter().all(|l| l.contains("errors=[]")),
        "{failed:#?}"
    );
    let stands = crank_stands(&harness);
    assert!((stands - 90.0).abs() < 1e-6, "the crank stands at {stands}");

    // Of two values that can't both hold the one typed last does.
    harness.msg("partpositions:1");
    harness.msg("position:Revolute_1=70");
    harness.msg("position:Revolute_3=-80");
    let note = lines(&harness, "debug dump positions:");
    assert!(!note[0].contains("Revolute 1 angle=70 "), "{note:?}");
    harness.msg("cancel");
    assert_eq!(turns(&harness, 1), angles);

    harness.msg("partpositions:1");
    harness.msg("positionreset:Revolute_1");
    harness.msg("accept");
    assert_eq!(assembly(&harness), start, "the loop goes back with it");
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("resetting joints of Assembly 2"));
}

#[test]
fn a_part_joined_to_a_leaf_follows_it() {
    let mut harness = cabinet(door());
    harness.msg("partflexible:0");
    harness.msg("insertsrc:3");
    harness.msg("value:x=0");
    harness.msg("value:y=40");
    harness.msg("accept");
    harness.msg("view:top");
    harness.msg("fit");
    let end = [20.0 * 3f64.sqrt() + 3.0, 20.0, 10.0];
    join(&mut harness, "rigid", [3.0, 40.0, 5.0], end, [5.0, 0.0]);
    let origin = |harness: &WorkspaceHarness| {
        let cache = ModelCache::new(modules::kinds());
        let built = cache.built(harness.view(), harness.data()).unwrap();
        let at = built.occurrences[2].placement.translation.vector;
        [at.x, at.y, at.z].map(|c| (c * 1e6).round() / 1e6)
    };
    let shut = 20.0 * 3f64.sqrt();
    assert_eq!(origin(&harness), [(shut * 1e6).round() / 1e6, 20.0, 10.0]);

    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=90");
    harness.msg("accept");
    assert_eq!(origin(&harness), [0.0, 40.0, 10.0]);
    let apart = |harness: &WorkspaceHarness, from: [f64; 3]| {
        let stored = assembly(harness).instances()[2].placement.translation;
        let off = stored.iter().zip(from).map(|(a, b)| (a - b).abs());
        off.fold(0.0, f64::max)
    };
    assert!(apart(&harness, [0.0, 40.0, 10.0]) < 1e-6);

    // Back down to the X axis, which the bar follows and is stored at.
    drag(&mut harness, [0.0, 20.0, 10.0], [20.0, 0.0, 10.0]);
    harness.release();
    assert!(apart(&harness, [40.0, 0.0, 10.0]) < 1.0);
    let shown = origin(&harness);
    assert!(apart(&harness, shown) < 1e-5, "{shown:?}");
}

/// A door open at 60 degrees in its document, placed flexible and held, with a bar of 100 mm on its
/// leaf that another of 40 mm holds on the far end of the door, a parallelogram.
fn strutted_door() -> WorkspaceHarness {
    let mut harness = door();
    harness.msg("editjoint:0");
    harness.msg("value:angle=60");
    harness.msg("accept");
    harness.create_tab(ASSEMBLY, "/Cabinet");
    for (index, source) in [0, 2, 3].into_iter().enumerate() {
        harness.msg(&format!("insertsrc:{source}"));
        harness.msg("value:x=0");
        harness.msg(&format!("value:y={}", 40 * index));
        harness.msg("accept");
    }
    harness.msg("partflexible:0");
    harness.msg("view:top");
    harness.msg("fit");
    let (x, y) = (20.0, 20.0 * 3f64.sqrt());
    let leaf = [x + 3.0, y, 10.0];
    let revolute = "revolute";
    // Level, so 60 degrees back from the leaf.
    join(&mut harness, revolute, [3.0, 40.0, 5.0], leaf, [5.0, -60.0]);
    let end = [x + 103.0, y, 15.0];
    join(
        &mut harness,
        revolute,
        [3.0, 80.0, 5.0],
        end,
        [-5.0, -117.0],
    );
    let (moved, onto) = ([104.476, -2.430, 10.0], [102.636, -1.431, 5.0]);
    join(&mut harness, revolute, moved, onto, [5.0, 0.0]);
    harness
}

fn assert_no_errors(harness: &WorkspaceHarness) {
    for start in ["debug dump instance:", "debug dump joint:"] {
        let lines = lines(harness, start);
        let fine = |line: &String| line.contains("errors=[]") || line.contains("error=None");
        assert!(lines.iter().all(fine), "{lines:#?}");
    }
}

#[test]
fn a_leaf_held_by_joints_around_its_door_drags_with_them() {
    let mut harness = strutted_door();
    assert_no_errors(&harness);
    let start = assembly(&harness);
    let entries = harness.project().log_len();
    // The middle of the leaf, from 60 to 90 degrees.
    let leaf = [10.0, 10.0 * 3f64.sqrt(), 10.0];
    drag(&mut harness, leaf, [0.0, 20.0, 10.0]);
    assert_eq!(harness.project().log_len(), entries);
    let shown = lines(&harness, "debug dump part drag:");
    assert!(shown[0].contains("Angle 90"), "{shown:?}");
    harness.release();

    assert!((turns(&harness, 0)[0] - 90.0).abs() < 1.0);
    let bars = turned(&harness);
    assert!(bars[1].abs() < 1.0, "the long bar stays level: {bars:?}");
    assert_ne!(angles(&harness), angles_of(&start));
    assert_no_errors(&harness);
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("moving parts of Assembly"));
    harness.msg("undo");
    assert_eq!(assembly(&harness), start, "one undo step takes all back");

    // The bar that holds the leaf takes it along the other way.
    let bar = [70.0, 20.0 * 3f64.sqrt(), 15.0];
    drag(&mut harness, bar, [50.0, 40.0, 15.0]);
    harness.release();
    assert!((turns(&harness, 0)[0] - 90.0).abs() < 1.0);
    assert_no_errors(&harness);
}

/// The lower corners of the solids of a STEP export, each with its name.
fn exported(harness: &WorkspaceHarness) -> Vec<(String, [f64; 3])> {
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let product = assembly_product(&cache, harness.view(), harness.data()).unwrap();
    let path = std::env::temp_dir().join(format!("cadara-strut-{}", std::process::id()));
    write(&product, Choices::default(), &path, &Progress::default()).unwrap();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    (occara::step::read(&file).unwrap().solids.iter())
        .map(|solid| {
            let name = solid.name.clone().unwrap_or_default();
            (name, solid.shape.bounding_box().unwrap().0)
        })
        .collect()
}

#[test]
fn an_export_shows_a_leaf_where_the_joints_around_its_door_put_it() {
    let mut harness = strutted_door();
    let leaf = |harness: &WorkspaceHarness| {
        let solids = exported(harness);
        assert_eq!(solids.len(), 4, "{solids:?}");
        let mut corners = solids.into_iter().filter(|(name, _)| name == "Short");
        // The other short bar starts 100 mm along X.
        corners.find(|(_, at)| at[0] < 50.0).unwrap().1
    };
    let shut = leaf(&harness);
    harness.msg("editjoint:0");
    harness.msg("value:angle=-90");
    harness.msg("accept");
    let open = leaf(&harness);
    assert!(
        (open[0] + 8.0).abs() < 1e-2 && (open[1] + 8.0).abs() < 1e-2,
        "{open:?}"
    );
    assert!((shut[0] - open[0]).abs() > 1.0, "{shut:?}");
}

#[test]
fn a_joint_around_a_door_opens_its_leaf_and_a_typed_position_moves_the_joints_around() {
    let mut harness = strutted_door();
    let start = assembly(&harness);
    harness.msg("editjoint:0");
    harness.msg("value:angle=-90");
    harness.msg("accept");
    assert!((turns(&harness, 0)[0] - 90.0).abs() < 1e-3);
    let name = harness.history_names().0;
    assert_eq!(name.as_deref(), Some("turning Revolute 1"));
    harness.msg("undo");
    assert_eq!(
        assembly(&harness),
        start,
        "one undo step shuts the leaf too"
    );

    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=90");
    let note = lines(&harness, "debug dump positions:");
    assert!(!note[0].contains("said="), "{note:?}");
    harness.msg("accept");
    assert_eq!(turns(&harness, 0), [90.0]);
    assert!((angles(&harness)[0] + 90.0).abs() < 1e-3);
    assert_no_errors(&harness);
    harness.msg("undo");
    assert_eq!(assembly(&harness), start, "and takes the bars back");

    // A limit of a joint around stops the leaf.
    harness.msg("editjoint:0");
    harness.msg("jlimit:minimum_angle");
    harness.msg("value:minimum_angle=-80");
    harness.msg("accept");
    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=90");
    let note = lines(&harness, "debug dump positions:");
    let held = "said=Held at 80\u{b0} by the other joints.";
    assert!(note[0].contains(held), "{note:?}");
    let row = "note=Some(\"flexible, 80\u{b0}\")";
    assert!(note[0].contains(row), "the row agrees: {note:?}");
    harness.msg("accept");
    assert!((turns(&harness, 0)[0] - 80.0).abs() < 1e-3);
    assert_no_errors(&harness);
}

#[test]
fn a_leaf_moved_by_an_edit_around_it_goes_back_when_asked_and_its_row_says_where_it_is() {
    let mut harness = strutted_door();
    harness.msg("partpositions:0");
    harness.msg("position:Revolute_1=60");
    harness.msg("accept");
    let joint = assembly(&harness).joints()[1].clone();
    let [along, across, up] = joint.offset;
    // As if the long bar grew in its own document, so nothing stores where the leaf goes.
    harness.change_assembly(AssemblyTransaction::EditJoint {
        id: joint.id,
        change: JointChange::SetOffset([along + 4.0, across, up]),
    });
    let start = assembly(&harness);
    assert_eq!(turns(&harness, 0), Vec::<f64>::new());
    let note = |harness: &WorkspaceHarness| {
        let lines = lines(harness, "debug dump positions:");
        let (_, note) = lines[0].split_once("note=").unwrap();
        note.split(" fails=").next().unwrap().to_owned()
    };
    assert!(note(&harness).contains("flexible, "), "{}", note(&harness));

    // Typed, and with `Reset`, which puts it where its document has it too.
    for ask in ["position:Revolute_1=60", "positionreset:Revolute_1"] {
        harness.msg("partpositions:0");
        harness.msg(ask);
        let said = lines(&harness, "debug dump positions:");
        assert!(!said[0].contains("said="), "{said:?}");
        assert_eq!(note(&harness), "Some(\"flexible\")");
        harness.msg("accept");
        assert_eq!(note(&harness), "Some(\"flexible\")");
        assert_ne!(angles(&harness), angles_of(&start), "the bars are stored");
        assert_no_errors(&harness);
        let name = harness.history_names().0;
        assert_eq!(name.as_deref(), Some("resetting Revolute 1 of Assembly"));
        harness.msg("undo");
        assert_eq!(assembly(&harness), start);
    }
}

/// Two bars of 40 mm hinged on the holes of a held one, the first at 30 degrees, and the Motion
/// link dialog open.
fn linking() -> WorkspaceHarness {
    let mut harness = door();
    harness.msg("insertsrc:2");
    harness.msg("value:x=0");
    harness.msg("value:y=50");
    harness.msg("accept");
    let (moved, onto) = ([3.0, 50.0, 5.0], [103.0, 0.0, 5.0]);
    join(&mut harness, "revolute", moved, onto, [5.0, 0.0]);
    harness.msg("motionlink");
    harness
}

/// [`linking`] with the second bar turning back by 2 degrees for each of the first.
fn geared() -> WorkspaceHarness {
    let mut harness = linking();
    harness.msg("selectjoint:0");
    harness.msg("selectjoint:1");
    harness.msg("value:Joint_1_turns=180");
    harness.msg("reverse");
    harness.msg("accept");
    harness
}

#[test]
fn a_motion_link_turns_both_bars_as_one_undo_step() {
    let mut harness = geared();
    let before = assembly(&harness);
    assert_eq!(before.motion_links().len(), 1);
    assert_eq!(angles(&harness), [30.0, 0.0], "linking moves nothing");
    let entries = harness.project().log_len();
    let (x, y) = (10.0 * 3f64.sqrt(), 10.0);

    // The middle of the first bar, from 30 to 60 degrees.
    drag(&mut harness, [x, y, 10.0], [y, x, 10.0]);
    assert_eq!(harness.project().log_len(), entries);
    harness.release();

    let dragged = angles(&harness);
    assert!((dragged[0] - 60.0).abs() < 1.0, "{dragged:?}");
    let second = -2.0 * (dragged[0] - 30.0);
    assert!((dragged[1] - second).abs() < 1e-6, "{dragged:?}");
    assert!((turned(&harness)[2] - second).abs() < 1e-6);
    assert_eq!(
        harness.history_names().0.as_deref(),
        Some("turning Revolute 1")
    );
    harness.msg("undo");
    assert_eq!(assembly(&harness), before);

    // The middle of the second bar, from 0 to 90 degrees.
    drag(&mut harness, [120.0, 0.0, 10.0], [100.0, 20.0, 10.0]);
    harness.release();
    let dragged = angles(&harness);
    assert!((dragged[1] - 90.0).abs() < 1.0, "{dragged:?}");
    let first = 30.0 - dragged[1] / 2.0;
    assert!((dragged[0] - first).abs() < 1e-6, "{dragged:?}");
}

#[test]
fn a_new_motion_link_moves_no_joint_between_its_two_picks() {
    let mut harness = linking();
    harness.show_side_panels();
    let row = |harness: &mut WorkspaceHarness, name: &str| {
        harness.ui_text(name).expect("the row shows").center()
    };
    let first = row(&mut harness, "Revolute 1");
    let second = row(&mut harness, "Revolute 2");

    harness.ui_click(first);
    assert_eq!(row(&mut harness, "Revolute 2"), second);
    assert!(row(&mut harness, "Motion link 1").y > second.y);
    harness.ui_click(second);
    assert_eq!(row(&mut harness, "Revolute 2"), second);
    assert!(row(&mut harness, "Motion link 1").y > second.y);

    harness.msg("accept");
    assert_eq!(assembly(&harness).motion_links().len(), 1);
    let link = row(&mut harness, "Motion link 1").y;
    assert!(first.y < link && link < row(&mut harness, "Revolute 2").y);
}

#[test]
fn a_part_clicked_in_the_view_links_the_joint_that_moves_it() {
    let mut harness = linking();
    harness.click_world([50.0, 0.0, 5.0]);
    assert_eq!(
        harness.take_notices(),
        ["No joint moves Long. Pick another part."]
    );
    harness.click_world([120.0, 0.0, 10.0]);
    harness.click_world([10.0 * 3f64.sqrt(), 10.0, 10.0]);
    let link = lines(&harness, "debug dump motion link:");
    let sides = "[\"Revolute 2 Angle per=360 at=0\", \"Revolute 1 Angle per=360 at=30\"]";
    assert!(link[0].contains(sides), "{link:?}");
    harness.msg("accept");
    assert_eq!(assembly(&harness).motion_links().len(), 1);
}

#[test]
fn a_motion_link_that_fights_another_says_so_and_waits() {
    let mut harness = geared();
    harness.msg("motionlink");
    harness.msg("selectjoint:1");
    harness.msg("selectjoint:0");
    let status = lines(&harness, "debug dump status:");
    let says = "This link conflicts with Motion link 1. Edit or delete one of them.";
    assert!(status.iter().any(|line| line.contains(says)), "{status:#?}");
    harness.msg("accept");
    assert_eq!(assembly(&harness).motion_links().len(), 1);
    harness.msg("cancel");
    assert_eq!(assembly(&harness).motion_links().len(), 1);
}

#[test]
fn a_ball_is_refused_by_a_motion_link_with_the_reason() {
    let reason = "Revolute 2 turns every way, so it can't be linked. Pick another joint.";
    let mut harness = geared();
    let set = |harness: &mut WorkspaceHarness, joint: usize, kind| {
        let id = assembly(harness).joints()[joint].id;
        let change = JointChange::SetKind(kind);
        harness.change_assembly(AssemblyTransaction::EditJoint { id, change });
    };
    set(&mut harness, 1, JointKind::Ball);
    let link = lines(&harness, "debug dump motion link:");
    assert!(link[0].contains(reason), "{link:?}");
    drag(&mut harness, [120.0, 0.0, 10.0], [100.0, 20.0, 10.0]);
    harness.release();
    assert_eq!(angles(&harness)[0], 30.0, "the other bar stays");

    harness.msg("motionlink");
    assert!(!harness.has_dialog(), "one motion is no two to link");
    set(&mut harness, 0, JointKind::Cylindrical);

    harness.msg("motionlink");
    harness.msg("selectjoint:1");
    harness.click_world([100.0, 20.0, 10.0]);
    assert_eq!(harness.take_notices(), [reason, reason]);
    harness.msg("accept");
    assert!(harness.has_dialog(), "both joints are missing");
    harness.msg("cancel");
    assert_eq!(assembly(&harness).motion_links().len(), 1);
}

#[test]
fn a_motion_link_is_renamed_edited_and_deleted_by_its_row() {
    let mut harness = geared();
    assert_eq!(
        harness.undo_notice(false).as_deref(),
        Some("Undid Motion link 1")
    );
    assert!(assembly(&harness).motion_links().is_empty());
    harness.msg("redo");

    harness.msg("editlink:0");
    harness.msg("value:Joint_2_turns=90");
    harness.msg("accept");
    let link = assembly(&harness).motion_links()[0].clone();
    assert_eq!(
        link.motion.both().unwrap().map(|side| side.per),
        [180.0, 90.0]
    );
    assert_eq!(angles(&harness), [30.0, 0.0], "a new ratio moves nothing");
    assert_eq!(
        harness.undo_notice(false).as_deref(),
        Some("Undid the change to Motion link 1")
    );

    harness.msg("dellink:0");
    assert!(assembly(&harness).motion_links().is_empty());
    harness.msg("undo");
    assert_eq!(assembly(&harness).motion_links().len(), 1);

    harness.msg("deljoint:1");
    assert!(assembly(&harness).motion_links().is_empty());
    harness.msg("undo");
    assert_eq!(assembly(&harness).motion_links().len(), 1);
}

#[test]
fn an_assembly_saved_before_asks_to_solve_its_joints_together_first() {
    let mut harness = linking();
    harness.msg("cancel");
    for joint in assembly(&harness).joints() {
        harness.change_assembly(AssemblyTransaction::EditJoint {
            id: joint.id,
            change: JointChange::SetTogether(false),
        });
    }
    harness.msg("motionlink");
    assert!(!harness.has_dialog());
    harness.msg("solvetogether");
    harness.msg("motionlink");
    assert!(harness.has_dialog());
}

/// The doorway with its door copied once, half a turn around the other hole of the held bar, so
/// the copy hangs at x 200 and points the other way.
fn two_doors() -> WorkspaceHarness {
    let mut harness = door_with_handle();
    harness.msg("part:1");
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.click_world([103.0, 0.0, 5.0]);
    harness.msg("value:count=2");
    harness.msg("accept");
    harness.msg("fit");
    harness
}

/// A point 20 mm along the copied door with the first one at `door` degrees.
fn on_the_copy(door: f64) -> [f64; 3] {
    let (sin, cos) = (door + 180.0).to_radians().sin_cos();
    [200.0 + 20.0 * cos, 20.0 * sin, 10.0]
}

#[test]
fn pulling_the_copy_of_a_door_turns_the_first_door_with_it() {
    let mut harness = two_doors();
    drag(&mut harness, on_the_copy(30.0), on_the_copy(60.0));
    assert_eq!(angles(&harness), [30.0, 45.0], "a drag stores on release");
    harness.release();
    let dragged = angles(&harness);
    assert!((dragged[0] - 60.0).abs() < 1.0, "{dragged:?}");
    harness.msg("undo");
    assert_eq!(angles(&harness), [30.0, 45.0]);

    drag(&mut harness, on_the_copy(30.0), on_the_copy(60.0));
    harness.msg("escape");
    harness.release();
    assert_eq!(angles(&harness), [30.0, 45.0], "Esc puts it back");
}

#[test]
fn a_pulled_copy_stops_at_the_limit_of_the_first_door() {
    let mut harness = two_doors();
    harness.msg("editjoint:0");
    harness.msg("jlimit:maximum_angle");
    harness.msg("value:maximum_angle=45");
    harness.msg("accept");
    drag(&mut harness, on_the_copy(30.0), on_the_copy(80.0));
    harness.release();
    assert_eq!(angles(&harness), [45.0, 45.0]);
}

#[test]
fn pulling_the_copy_of_a_bar_of_a_loop_moves_every_bar() {
    let mut harness = parallelogram();
    harness.msg("part:1");
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.msg("paxis:z");
    harness.msg("value:count=2");
    harness.msg("accept");
    harness.msg("fit");
    let copies = lines(&harness, "debug dump copy:");
    assert!(copies[0].contains("freedom=linkage"), "{copies:?}");
    let stored = angles(&harness);
    let (x, y) = (10.0, 10.0 * 3f64.sqrt());

    // The copy points the other way from the same hinge, from 60 to 90 degrees.
    drag(&mut harness, [-x, -y, 10.0], [0.0, -20.0, 10.0]);
    assert_eq!(angles(&harness), stored, "a drag stores on release");
    harness.release();
    let dragged = angles(&harness);
    assert_eq!(dragged[0], 90.0);
    assert!((dragged[1] + 90.0).abs() < 1e-6, "{dragged:?}");

    harness.msg("undo");
    assert_eq!(angles(&harness), stored);
}
