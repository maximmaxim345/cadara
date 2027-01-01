//! What drawings, the Export and 3D print dialogs and the rows of an outer Assembly say of an
//! Assembly whose joint or pattern failed, and of steps that warn (`docs/specs/export.md`,
//! `docs/specs/drawings.md`, `docs/specs/assembly.md`).
#![cfg(debug_driver)]

mod common;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::joint::{Joint, Snap};
use assembly_module::number::Expressions;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use common::drawing::{line, serial, showing, source_of};
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use project::DataId;
use uuid::Uuid;

const JOINT: &str =
    "Rigid 1 of Two plates failed, so parts may stand in the wrong place. Open Two plates to see why.";
const PATTERN: &str =
    "Row 1 of Two plates places no copies, so parts are missing. Open Two plates to see why.";
const HOLE: &str = "Hole 1 of Plate may not be as meant. Open Plate to check.";

/// Adds a joint with both snaps on one part, which can't hold.
fn add_failing_joint(shell: &mut ShellHarness, assembly: DataId) {
    let part = instances(shell, assembly)[1];
    let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
    let snap = Some(Box::new(Snap::new(part, origin, None)));
    let joint = Joint {
        id: Uuid::from_u128(1),
        name: "Rigid 1".into(),
        first: snap.clone(),
        second: snap,
        together: true,
        ..Joint::default()
    };
    shell.change_assembly(assembly, AssemblyTransaction::AddJoint(joint));
}

/// Adds a pattern of a part that is gone, which places nothing.
fn add_failing_pattern(shell: &mut ShellHarness, assembly: DataId) {
    let direction = PatternAxis {
        on: None,
        reference: AxisRef::World(WorldAxis::Y),
        flip: false,
    };
    let pattern = InstancePattern {
        id: Uuid::from_u128(2),
        name: "Row 1".into(),
        parts: vec![Uuid::from_u128(3)],
        kind: InstancePatternKind::Linear {
            direction,
            count: 2,
            spacing: 90.0,
        },
        skipped: vec![],
        expressions: Expressions::default(),
    };
    shell.change_assembly(assembly, AssemblyTransaction::AddPattern(pattern));
}

/// Adds a hole beside the plate, which warns that it removes nothing.
fn add_hole_beside(shell: &mut ShellHarness) {
    let part = source_of(shell, "Plate");
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(part);
        let create = Create {
            id: Uuid::from_u128(0xda7a),
            before: None,
            name: "Hole 1".into(),
            operation: ModelingOperation::Hole(Hole {
                plane: SketchPlane::World(Plane::XY),
                centers: vec![Point2D::new(900.0, 900.0)],
                ..Hole::new(5.0)
            }),
            part_number: None,
            folder: None,
            joins_touching: true,
        };
        (part.expect("the project holds the part"))
            .apply_persistent(ModelingTransaction::Create(create), cb);
    });
}

fn instances(shell: &ShellHarness, assembly: DataId) -> Vec<Uuid> {
    let view = shell.project_view().expect("a tab is on screen");
    let data = view.open_data_by_id::<AssemblyModule>(assembly);
    let data = data.expect("it is an Assembly").persistent.clone();
    data.instances().iter().map(|i| i.id).collect()
}

/// A new Assembly on screen that places `Two plates`.
fn assembly_around_two_plates(shell: &mut ShellHarness) {
    shell.msg("newassembly");
    let source = source_of(shell, "Two plates");
    let instance = Instance {
        id: Uuid::from_u128(9),
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: 1,
        placement: Placement {
            translation: [0.0; 3],
            rotation_deg: [0.0; 3],
        },
        grounded: true,
        expressions: Expressions::default(),
        overrides: ParameterOverrides::new(),
        origin: None,
        flexible: None,
    };
    shell.change_assembly(shell_tab(shell), AssemblyTransaction::AddInstance(instance));
    shell.settle();
}

fn shell_tab(shell: &ShellHarness) -> DataId {
    shell.tab_data().expect("a tab is on screen")
}

/// The lines about gaps the dialog `dialog` shows, which it opens and closes.
fn said_in(shell: &mut ShellHarness, dialog: &str) -> Vec<String> {
    shell.driver_msg(dialog);
    shell.settle();
    let dump = shell.dump().into_iter();
    let gaps = dump.filter_map(|l| l.strip_prefix("debug dump export gap: ").map(str::to_owned));
    let gaps: Vec<String> = gaps.collect();
    for gap in &gaps {
        assert!(shell.shows_text(gap), "{gap}: {:#?}", shell.texts());
    }
    shell.driver_msg("cancel");
    shell.settle();
    gaps
}

/// The dump line of the only row in Parts.
fn row(shell: &ShellHarness) -> String {
    let mut rows = shell.dump().into_iter();
    let row = rows.find(|line| line.starts_with("debug dump instance:"));
    row.expect("Parts has a row")
}

fn assert_drawing_says(shell: &mut ShellHarness, trouble: &str, said: &str) {
    let marked = line(shell, "Front");
    assert!(marked.contains(trouble), "{marked}");
    shell.workspace_msg("editview:0");
    assert!(shell.shows_text(said), "{:#?}", shell.texts());
    shell.workspace_msg("cancel");
    shell.workspace_msg("export");
    assert!(shell.shows_text(said), "{:#?}", shell.texts());
    shell.workspace_msg("cancel");
}

#[test]
fn a_drawing_of_an_assembly_says_which_joint_failed() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    let assembly = source_of(&shell, "Two plates");
    add_failing_joint(&mut shell, assembly);
    shell.settle();
    assert_drawing_says(&mut shell, "trouble=Part(Joint", JOINT);
}

#[test]
fn a_drawing_of_an_assembly_says_which_pattern_failed() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    let assembly = source_of(&shell, "Two plates");
    add_failing_pattern(&mut shell, assembly);
    shell.settle();
    assert_drawing_says(&mut shell, "trouble=Part(Pattern", PATTERN);
}

#[test]
fn a_drawing_says_what_failed_in_an_assembly_inside_another() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let inner = shell_tab(&shell);
    add_failing_joint(&mut shell, inner);
    add_failing_pattern(&mut shell, inner);
    assembly_around_two_plates(&mut shell);
    shell.msg("newdrawing");
    shell.settle_drawn();
    assert_drawing_says(&mut shell, "trouble=Part(Joint", JOINT);
    shell.workspace_msg("export");
    assert!(shell.shows_text(PATTERN), "{:#?}", shell.texts());
}

#[test]
fn a_view_without_the_parts_of_a_failed_joint_shows_nothing_wrong() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    let assembly = source_of(&shell, "Two plates");
    add_failing_joint(&mut shell, assembly);
    shell.settle();
    // The joint is on the second plate alone.
    for msg in ["editview:0", "viewpart:all", "viewpart:1", "accept"] {
        shell.workspace_msg(msg);
        shell.settle();
    }
    let fine = line(&shell, "Front");
    assert!(!fine.contains("trouble"), "{fine}");
}

#[test]
fn export_and_print_of_an_assembly_name_its_failed_joints_and_patterns() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let assembly = shell_tab(&shell);
    assert_eq!(said_in(&mut shell, "export"), Vec::<String>::new());
    add_failing_joint(&mut shell, assembly);
    add_failing_pattern(&mut shell, assembly);
    shell.settle();
    for dialog in ["export", "print"] {
        assert_eq!(
            said_in(&mut shell, dialog),
            [
                "Rigid 1 fails, so parts may stand in the wrong place in the file. \
                 Both snaps of this joint are on the same part.",
                "Row 1 fails, so its copies will be missing from the file. \
                 The parts this pattern copies are gone or could not be placed.",
            ]
        );
    }
}

#[test]
fn an_outer_assembly_says_what_failed_in_the_one_it_places() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let inner = shell_tab(&shell);
    assembly_around_two_plates(&mut shell);
    assert!(row(&shell).contains("errors=[]"), "{}", row(&shell));
    add_failing_joint(&mut shell, inner);
    add_failing_pattern(&mut shell, inner);
    shell.settle();
    let row = row(&shell);
    assert!(row.contains(JOINT) && row.contains(PATTERN), "{row}");
    for dialog in ["export", "print"] {
        assert_eq!(said_in(&mut shell, dialog), [JOINT, PATTERN]);
    }
}

#[test]
fn a_step_that_warns_is_named_once_and_marks_no_view() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    add_hole_beside(&mut shell);
    shell.settle();
    assert_eq!(said_in(&mut shell, "export"), [HOLE]);
    assert_eq!(said_in(&mut shell, "print"), [HOLE]);
    let plate = row(&shell);
    assert!(plate.contains("errors=[]"), "{plate}");
    assert!(plate.contains(&format!("warnings=[{HOLE:?}]")), "{plate}");

    assembly_around_two_plates(&mut shell);
    assert_eq!(said_in(&mut shell, "export"), [HOLE]);
    shell.msg("newdrawing");
    shell.settle_drawn();
    let fine = line(&shell, "Front");
    assert!(!fine.contains("trouble"), "{fine}");
    shell.workspace_msg("export");
    let texts = shell.texts();
    assert_eq!(texts.iter().filter(|text| *text == HOLE).count(), 1);
    shell.workspace_msg("cancel");

    let plate = source_of(&shell, "Plate");
    shell.open_data(plate);
    shell.settle();
    assert_eq!(
        said_in(&mut shell, "export"),
        ["Hole 1 may not be as meant in the file. See the marked steps in Design."]
    );
}
