//! Joints on an edge whose sketch line was deleted and drawn again since, whose face was extruded
//! or that was chamfered.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::workspaces::{ASSEMBLY, PART};
use modeling_module::topo::name::GeometryKey;
use project::DataId;

type At = (f64, f64);

fn draw(part: &mut WorkspaceHarness, through: &[At]) {
    part.msg("tool:line");
    for (x, y) in through {
        part.click_sketch(*x, *y);
    }
    part.msg("escape");
}

/// Draws an 80 x 50 plate in the part on screen, `height` high.
fn plate(part: &mut WorkspaceHarness, height: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    let corners = [(-40.0, -25.0), (40.0, -25.0), (40.0, 25.0), (-40.0, 25.0)];
    draw(part, &corners);
    draw(part, &[corners[3], corners[0]]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// Deletes the front line of the plate on screen and draws a notch in its place.
fn notch(part: &mut WorkspaceHarness) {
    part.msg("edit:0");
    part.click_sketch(-16.0, -25.0);
    part.ui_key("Delete");
    let through = [
        (-40.0, -25.0),
        (-10.0, -25.0),
        (-10.0, -15.0),
        (10.0, -15.0),
        (10.0, -25.0),
        (40.0, -25.0),
    ];
    draw(part, &through);
    part.msg("finish");
}

/// Hinges the lid at x 90 with its front edge onto the front edge of the plate at the origin,
/// clicked on its top.
fn hinge(assembly: &mut WorkspaceHarness) {
    assembly.msg("view:iso");
    assembly.msg("fit");
    assembly.msg("joint");
    assembly.click_world([90.0, -24.0, 3.0]);
    assembly.click_world([0.0, -24.0, 10.0]);
    assembly.msg("jtype:revolute");
    assembly.msg("accept");
}

/// A plate and a lid in documents of their own, hinged in the assembly on screen, with the data
/// of the plate and of the assembly.
fn hinged() -> (WorkspaceHarness, DataId, DataId) {
    let mut tabs = WorkspaceHarness::part();
    let base = tabs.data();
    plate(&mut tabs, 10.0);
    tabs.create_tab(PART, "/Lid");
    plate(&mut tabs, 3.0);
    let assembly = tabs.create_tab(ASSEMBLY, "/Hinge");
    // The documents count by name: Hinge, Lid, Untitled 1.
    for source in ["insertsrc:2", "insertsrc:1"] {
        tabs.msg(source);
        tabs.msg("accept");
    }
    hinge(&mut tabs);
    (tabs, base, assembly)
}

/// The dumped lines of the assembly on screen starting with `debug dump KIND:`.
fn dumped(assembly: &WorkspaceHarness, kind: &str) -> Vec<String> {
    let start = format!("debug dump {kind}: ");
    let lines = assembly.dump().into_iter();
    lines
        .filter_map(|l| l.strip_prefix(&start).map(str::to_owned))
        .collect()
}

/// Where the second snap of the only joint lies, and which way its X axis runs.
fn second_snap(assembly: &WorkspaceHarness) -> String {
    let [joint] = &dumped(assembly, "joint")[..] else {
        panic!("the assembly has one joint");
    };
    let (_, second) = joint.split_once("second=[").expect("it has two snaps");
    let (second, _) = second.split_once(" z=").expect("the snap has a frame");
    second.to_owned()
}

const NEAREST: &str = "origin=(-25, -25, 10) x=(0, 1, 0)";

#[test]
fn a_lid_hinged_on_a_front_edge_stays_there_when_a_notch_cuts_it() {
    let (mut tabs, base, assembly) = hinged();
    assert_eq!(
        second_snap(&tabs),
        "edge midpoint on Untitled 1 origin=(0, -25, 10) x=(0, 1, 0)"
    );
    tabs.show_tab_of(base);
    notch(&mut tabs);
    tabs.show_tab_of(assembly);
    assert!(
        second_snap(&tabs).ends_with(NEAREST),
        "{}",
        second_snap(&tabs)
    );

    let warning = "warning: Snap 2 was found by its position, check it.";
    tabs.msg("editjoint:0");
    assert!(dumped(&tabs, "status").iter().any(|l| l == warning));
    tabs.msg("field:second");
    tabs.click_world([-25.0, -25.0, 10.0]);
    let status = dumped(&tabs, "status");
    assert!(status.iter().all(|l| l != warning), "{status:?}");
    tabs.msg("accept");
    assert!(
        second_snap(&tabs).ends_with(NEAREST),
        "{}",
        second_snap(&tabs)
    );
}

#[test]
fn a_joint_on_an_inline_part_stays_on_its_front_edge_too() {
    let mut tabs = WorkspaceHarness::part();
    plate(&mut tabs, 3.0);
    let assembly = tabs.create_tab(ASSEMBLY, "/Hinge");
    tabs.msg("newpart");
    let base = {
        let view = tabs.view();
        let data = view.open_data_by_id::<AssemblyModule>(assembly);
        data.expect("it is open").persistent.instances()[0].source
    };
    tabs.open_tab(base);
    plate(&mut tabs, 10.0);
    tabs.show_tab_of(assembly);
    tabs.msg("insertsrc:1");
    tabs.msg("accept");
    hinge(&mut tabs);
    assert!(second_snap(&tabs).ends_with("origin=(0, -25, 10) x=(0, 1, 0)"));
    tabs.show_tab_of(base);
    notch(&mut tabs);
    tabs.show_tab_of(assembly);
    assert!(
        second_snap(&tabs).ends_with(NEAREST),
        "{}",
        second_snap(&tabs)
    );
}

#[test]
fn the_other_face_of_a_repaired_edge_can_be_chosen() {
    let (mut tabs, base, assembly) = hinged();
    tabs.show_tab_of(base);
    notch(&mut tabs);
    tabs.show_tab_of(assembly);
    tabs.msg("editjoint:0");
    tabs.msg("jface:second");
    tabs.msg("accept");
    assert!(
        second_snap(&tabs).ends_with("origin=(-25, -25, 10) x=(0, 0, -1)"),
        "{}",
        second_snap(&tabs)
    );
}

/// The plate with a hole of 8 mm through its middle and a pin of 8 mm, 20 mm long, joined by its
/// lower end to the hole's end at `height`, clicked on the plate in `view`, with the data of the
/// plate and of the assembly.
fn pinned(height: f64, view: &str) -> (WorkspaceHarness, DataId, DataId) {
    let mut tabs = WorkspaceHarness::part();
    let base = tabs.data();
    plate(&mut tabs, 10.0);
    for step in ["view:iso", "fit", "add:hole", "field:centers"] {
        tabs.msg(step);
    }
    tabs.click_world([0.0, 0.0, 10.0]);
    for step in ["value:diameter=8", "hextent:all", "accept"] {
        tabs.msg(step);
    }
    tabs.create_tab(PART, "/Pin");
    for step in ["add:sketch", "plane:xy", "tool:circle"] {
        tabs.msg(step);
    }
    tabs.click_sketch(0.0, 0.0);
    tabs.click_sketch(4.0, 0.0);
    for step in ["finish", "add:extrude", "value:20", "accept"] {
        tabs.msg(step);
    }
    let assembly = tabs.create_tab(ASSEMBLY, "/Seat");
    // The documents count by name: Pin, Seat, Untitled 1.
    for source in ["insertsrc:2", "insertsrc:0"] {
        tabs.msg(source);
        tabs.msg("accept");
    }
    for step in ["view:iso", "fit", "joint"] {
        tabs.msg(step);
    }
    tabs.click_world([56.83, -2.83, 4.0]);
    tabs.msg(view);
    tabs.msg("fit");
    tabs.click_world([3.5, 2.5, height]);
    tabs.msg("accept");
    (tabs, base, assembly)
}

/// Draws the face of the plate on screen at `height` out by 5 mm, clicked in `view`.
fn raise(part: &mut WorkspaceHarness, height: f64, view: &str) {
    part.msg(view);
    part.msg("fit");
    part.click_world([20.0, 10.0, height]);
    for step in ["add:extrude", "value:5", "accept"] {
        part.msg(step);
    }
}

#[test]
fn a_pin_keeps_its_end_of_a_hole_when_the_plate_is_extruded_on_both_sides() {
    for (height, view, after) in [(10.0, "view:iso", 15.0), (0.0, "view:bottom", -5.0)] {
        let (mut tabs, base, assembly) = pinned(height, view);
        let assert_at = |tabs: &WorkspaceHarness, height: f64| {
            let snap = second_snap(tabs);
            let end = snap.starts_with("cylinder end on Untitled 1 ");
            assert!(end && snap.contains(&format!(", {height}) x=")), "{snap}");
        };
        assert_at(&tabs, height);
        tabs.show_tab_of(base);
        raise(&mut tabs, 10.0, "view:iso");
        raise(&mut tabs, 0.0, "view:bottom");
        tabs.show_tab_of(assembly);
        assert_at(&tabs, after);
        tabs.msg("editjoint:0");
        let warning = "warning: Snap 2 was found by its position, check it.";
        let status = dumped(&tabs, "status");
        assert!(status.iter().any(|l| l == warning), "{status:?}");
    }
}

#[test]
fn the_dialog_of_a_joint_on_a_chamfered_end_lights_the_circle_left_of_it() {
    let (mut tabs, base, assembly) = pinned(10.0, "view:iso");
    let at = second_snap(&tabs);
    tabs.show_tab_of(base);
    for step in ["view:iso", "fit", "add:chamfer"] {
        tabs.msg(step);
    }
    tabs.click_world([4.0, 0.0, 10.0]);
    for step in ["value:1.5", "accept"] {
        tabs.msg(step);
    }
    tabs.show_tab_of(assembly);
    assert_eq!(second_snap(&tabs), at);

    tabs.msg("editjoint:0");
    let status = dumped(&tabs, "status");
    assert!(status.iter().all(|l| !l.contains("Snap")), "{status:?}");
    tabs.msg("field:second");
    let state = tabs.view_state();
    let [_, second] = state.view.picked_snaps.as_slice() else {
        panic!("both snaps show");
    };
    let GeometryKey::Circle { radius, .. } = second.pick.fingerprint.geometry else {
        panic!("the end shows as a circle");
    };
    assert!((radius - 5.5).abs() < 1e-6, "{radius}");
}

#[test]
fn the_dialog_of_a_joint_that_lost_its_edge_opens_on_that_snap_empty() {
    let (mut tabs, base, assembly) = hinged();
    tabs.show_tab_of(base);
    for step in ["view:iso", "fit", "add:chamfer"] {
        tabs.msg(step);
    }
    tabs.click_world([0.0, -25.0, 10.0]);
    for step in ["value:2", "accept"] {
        tabs.msg(step);
    }
    tabs.show_tab_of(assembly);
    let gone = "The edge this joint used is no longer in the part.";
    let joint = dumped(&tabs, "joint").remove(0);
    assert!(joint.contains(gone), "{joint}");

    let snaps = |tabs: &mut WorkspaceHarness| -> Vec<String> {
        let texts = tabs.ui_texts().into_iter().map(|(text, _)| text);
        texts.filter(|t| t.contains(": edge midpoint")).collect()
    };
    tabs.msg("editjoint:0");
    assert_eq!(snaps(&mut tabs), ["Lid: edge midpoint"]);
    assert!(!tabs.can_undo(), "opening the dialog is no step of it");
    let says = |tabs: &mut WorkspaceHarness| {
        let texts = tabs.ui_texts().into_iter();
        texts.filter(|(text, _)| text.starts_with(gone)).count()
    };
    let asked = says(&mut tabs);
    assert!(asked > 0, "the dialog says why the snap is empty");

    // The next click picks into the empty field. The lid still covers the top of the plate.
    tabs.click_world([0.0, -25.0, 0.0]);
    let snaps = snaps(&mut tabs);
    assert!(
        snaps.len() == 2 && snaps[1].starts_with("Untitled 1: edge"),
        "{snaps:?}"
    );
    assert!(says(&mut tabs) < asked, "the picked snap is not lost");
    tabs.msg("accept");
    let joint = dumped(&tabs, "joint").remove(0);
    assert!(joint.contains("error=None"), "{joint}");
    assert!(joint.contains("kind=Revolute"), "{joint}");
}
