//! A Motion link between two gears in the Assembly workspace, driven without a window: the numbers
//! from the teeth, `Interlock teeth`, and `Update` after the teeth of one changed.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::workspaces::PART;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::snap::SnapGeometry;
use project::DataId;
use uuid::Uuid;

/// The gears turn on a plate, the second `right` of its middle, their teeth on each other.
struct Gears {
    harness: WorkspaceHarness,
    assembly: DataId,
    /// The part of the second gear.
    second: DataId,
}

fn gear(harness: &mut WorkspaceHarness, name: &str, teeth: u32) -> DataId {
    let part = harness.create_tab(PART, name);
    harness.msg("add:gear");
    harness.msg(&format!("value:teeth={teeth}"));
    harness.msg("accept");
    part
}

fn gears(right: f64) -> Gears {
    let mut harness = WorkspaceHarness::assembly();
    let assembly = harness.data();
    harness.create_tab(PART, "/Base");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-30.0, -12.0);
    harness.click_sketch(60.0, 12.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
    gear(&mut harness, "/Gear 1", 20);
    let second = gear(&mut harness, "/Gear 2", 40);
    harness.show_tab_of(assembly);
    // After Assembly, as `insertsrc` counts the documents by name.
    for part in ["insertsrc:1", "insertsrc:2", "insertsrc:3"] {
        harness.msg(part);
        harness.msg("accept");
    }
    let parts: Vec<Uuid> = (of(&harness).instances().iter()).map(|i| i.id).collect();
    for (number, x) in [(1, -20.0), (2, right)] {
        let snap = |part: Uuid| {
            let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
            Some(Box::new(Snap::new(part, origin, None)))
        };
        harness.change_assembly(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(number),
            name: format!("Revolute {number}"),
            kind: JointKind::Revolute,
            first: snap(parts[usize::try_from(number).unwrap()]),
            second: snap(parts[0]),
            offset: [x, 0.0, 5.0],
            flip: true,
            together: true,
            ..Joint::default()
        }));
    }
    Gears {
        harness,
        assembly,
        second,
    }
}

fn of(harness: &WorkspaceHarness) -> Assembly {
    let view = harness.view();
    let data = view.open_data_by_id::<AssemblyModule>(harness.data());
    data.expect("the assembly is open").persistent.clone()
}

fn angles(harness: &WorkspaceHarness) -> Vec<f64> {
    of(harness).joints().iter().map(|j| j.angle_deg).collect()
}

/// The only line of the dump that starts with `debug dump START:`.
#[track_caller]
fn line(harness: &WorkspaceHarness, start: &str) -> String {
    let start = format!("debug dump {start}:");
    let dump = harness.dump();
    let mut lines = dump.into_iter().filter(|line| line.starts_with(&start));
    let line = lines.next().unwrap_or_else(|| panic!("no `{start}` line"));
    assert_eq!(lines.next(), None);
    line
}

impl Gears {
    /// Links both joints in the dialog, which stays open.
    fn link(&mut self) -> &mut WorkspaceHarness {
        self.harness.msg("motionlink:0");
        self.harness.msg("selectjoint:1");
        &mut self.harness
    }

    /// Gives the second gear `teeth` in its own tab.
    fn change_teeth(&mut self, teeth: u32) {
        self.harness.show_tab_of(self.second);
        self.harness.msg("edit:0");
        self.harness.msg(&format!("value:teeth={teeth}"));
        self.harness.msg("accept");
        self.harness.show_tab_of(self.assembly);
    }
}

#[test]
fn two_picked_gears_fill_the_link_and_interlock_in_one_undo_step() {
    let mut gears = gears(40.0);
    let harness = gears.link();
    let status = line(harness, "status");
    assert!(
        status.ends_with("info: Set from the gears' 20 and 40 teeth."),
        "{status}"
    );
    let link = line(harness, "motion link");
    let sides = r#"["Revolute 1 Angle per=40 at=0", "Revolute 2 Angle per=20 at=0"]"#;
    assert!(link.contains(sides), "{link}");
    assert!(
        link.contains("reversed=true teeth=Some([20, 40])"),
        "{link}"
    );
    assert!(
        link.contains("gears=Some(([20, 40], None, Some(false)))"),
        "{link}"
    );

    // The way of each arrow, `along` the joint's axis or against it.
    let same_way = |harness: &WorkspaceHarness| {
        let dump = harness.dump();
        let arrows = dump.iter().filter(|line| line.contains("way arrow: turns"));
        let down: Vec<bool> = arrows.map(|line| line.contains("-1.0")).collect();
        assert_eq!(down.len(), 2, "{dump:#?}");
        down[0] == down[1]
    };
    let warned = |harness: &WorkspaceHarness| {
        let warns = "warning: The teeth push the second gear the other way.";
        harness.dump().iter().any(|line| line.contains(warns))
    };
    assert!(!same_way(harness), "gears that mesh turn apart");
    assert!(!warned(harness));
    assert!(harness.ui_text("Flip").is_some(), "as every other dialog");
    harness.msg("reverse");
    assert!(same_way(harness), "Flip turns the second");
    assert!(warned(harness), "{:#?}", harness.dump());
    harness.msg("reverse");
    assert!(!warned(harness));

    harness.ui_msg("interlock");
    let link = line(harness, "motion link");
    assert!(
        link.contains("gears=Some(([20, 40], None, Some(true)))"),
        "{link}"
    );
    assert_eq!(angles(harness), [0.0, 0.0]);
    harness.msg("accept");
    let stored = angles(harness);
    assert!(
        stored[0].abs() < 1e-9 && (stored[1].abs() - 4.5).abs() < 1e-9,
        "{stored:?}"
    );
    harness.msg("undo");
    assert!(of(harness).motion_links().is_empty());
    assert_eq!(angles(harness), [0.0, 0.0]);
}

#[test]
fn gears_too_far_apart_say_so_with_both_distances() {
    let mut gears = gears(42.5);
    let harness = gears.link();
    let warns = "warning: The axes of the gears are 62.5 mm apart. Their teeth need 60 mm.";
    let dump = harness.dump();
    assert!(dump.iter().any(|line| line.ends_with(warns)), "{dump:#?}");
    harness.msg("accept");
    assert_eq!(
        of(harness).motion_links().len(),
        1,
        "the line blocks nothing"
    );
}

#[test]
fn new_teeth_warn_in_the_row_until_update_takes_them_in_one_undo_step() {
    let mut gears = gears(40.0);
    gears.link().msg("accept");
    gears.harness.show_side_panels();
    assert!(gears.harness.ui_text("Update").is_none());

    gears.change_teeth(60);
    let harness = &mut gears.harness;
    let before = of(harness);
    let link = line(harness, "motion link");
    assert!(
        link.contains("teeth=Some([20, 40]) gears=Some(([20, 60]"),
        "{link}"
    );
    let fields = harness.ui_fields().len();
    harness.msg("linkrename:0");
    assert_eq!(harness.ui_fields().len(), fields + 1, "one of both rows");
    harness.ui_key("Escape");
    let update = harness.ui_text("Update").expect("the row offers it");
    harness.ui_click(update.center());
    let after = of(harness);
    let sides = after.motion_links()[0].motion.both().unwrap();
    assert_eq!(sides.map(|side| side.per), [60.0, 20.0]);
    assert_eq!(after.motion_links()[0].motion.teeth, Some([20, 60]));
    assert_eq!(after.joints(), before.joints(), "nothing moves");
    assert!(harness.ui_text("Update").is_none());
    harness.msg("undo");
    assert_eq!(of(harness), before);

    harness.msg("editlink:0");
    let dump = harness.dump();
    let warns = "warning: The gears have 20 and 60 teeth now, this link is for 20 and 40.";
    assert!(dump.iter().any(|line| line.ends_with(warns)), "{dump:#?}");
    harness.msg("useteeth");
    let link = line(harness, "motion link");
    assert!(link.contains("teeth=Some([20, 60])"), "{link}");
}
