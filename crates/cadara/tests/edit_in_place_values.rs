//! The values and overrides a part edited in place shows (`docs/specs/edit-in-place.md`
//! sections 3 and 5), and the notes of the Parts rows.
//!
//! The project in `tests/data/edit-in-place-values` was built with the debug driver by
//! `tests/data/edit-in-place-values/build.txt`. The Part `Untitled 1` is a block of 20 x 10 mm
//! extruded by `length` of 60 mm, three of its edges (two of the top face and one upright)
//! rounded by `radius` of 1 mm and copied by a linear pattern of `count` 2 copies 30 mm apart, with `width` reading `length / 10`. The
//! Assembly `Untitled 2` places it four times: `Untitled 1`, `Untitled 1 (2)` overriding
//! `length` with 80 mm and `count` with 4, `Untitled 1 (3)` overriding `radius` with 20 mm,
//! which its fillet can't take, and `Untitled 1 (4)`. It also places its inline part `Part 1`, a
//! plate of 30 x 30 x 5 mm, as `Part 1` and `Part 1 (2)` joined by `Revolute 1`.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing the Assembly, built and drawn.
fn assembly() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    open_assembly(&mut shell);
    shell
}

fn open_assembly(shell: &mut ShellHarness) {
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
}

/// Edits the `n`-th instance in place, counting from 0 in the Parts panel.
fn enter(shell: &mut ShellHarness, n: usize) {
    shell.workspace_msg(&format!("partinplace:{n}"));
    shell.settle();
    assert!(
        shell.in_place().is_some(),
        "instance {n} is edited in place"
    );
}

fn back(shell: &mut ShellHarness) {
    shell.msg("backtohost");
    shell.settle();
    assert!(shell.in_place().is_none());
}

/// The lines of `dump` after `prefix`, each without it.
fn lines(shell: &ShellHarness, prefix: &str) -> Vec<String> {
    shell
        .dump()
        .iter()
        .filter_map(|line| Some(line.split_once(prefix)?.1.to_string()))
        .collect()
}

fn has(shell: &ShellHarness, text: &str) -> bool {
    shell.dump().iter().any(|line| line.contains(text))
}

/// Where the tab on screen draws the point `at` of its own coordinates.
fn on_screen(shell: &ShellHarness, at: [f64; 3]) -> iced::Point {
    shell
        .camera()
        .expect("the view has a camera")
        .world_to_screen(
            at,
            iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(1440.0, 900.0)),
        )
        .expect("the point lies in front of the camera")
}

const LEG_2: usize = 1;
const LEG_3: usize = 2;
const PLATE_2: usize = 5;

#[test]
fn the_parameters_rows_name_the_value_at_each_placement() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell, LEG_2);
    let parameters = lines(&shell, "debug dump in place parameter: ");
    for note in [
        "length: Untitled 1 (2) (this one) uses 80 mm",
        "length: Untitled 1, Untitled 1 (3) and Untitled 1 (4): 60 mm",
        "width: Untitled 1 (2) (this one): 8 mm, from its length",
        "width: Untitled 1, Untitled 1 (3) and Untitled 1 (4): 6 mm",
        "radius: Untitled 1 (2) (this one), Untitled 1 and Untitled 1 (4): 1 mm",
        "radius: Untitled 1 (3) uses 20 mm",
    ] {
        assert!(
            parameters.iter().any(|l| l == note),
            "{note} in {parameters:#?}"
        );
    }

    let placements = lines(&shell, "debug dump in place placement: ");
    assert!(
        placements
            .iter()
            .any(|l| l == "Untitled 1 (2) edited=true overrides=[\"count=4\", \"length=80\"]"),
        "{placements:#?}"
    );

    back(&mut shell);
    enter(&mut shell, 0);
    let parameters = lines(&shell, "debug dump in place parameter: ");
    assert_eq!(
        parameters
            .iter()
            .filter(|l| l.starts_with("length: "))
            .collect::<Vec<_>>(),
        [
            "length: Untitled 1 (this one), Untitled 1 (3) and Untitled 1 (4): 60 mm",
            "length: Untitled 1 (2) uses 80 mm"
        ]
    );
}

#[test]
fn a_step_failing_only_at_the_edited_placement_says_the_part_builds_with_its_own_values() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell, LEG_3);
    assert!(
        has(&shell, "debug dump step: 2 Fillet 1 error: "),
        "the Design tree shows the error of the edited placement's build: {:#?}",
        lines(&shell, "debug dump")
            .into_iter()
            .filter(|l| l.contains("step") || l.contains("in place"))
            .collect::<Vec<_>>()
    );
    assert!(has(
        &shell,
        "debug dump in place step: Fillet 1 Untitled 1 builds with its own values."
    ));
    back(&mut shell);
    // The other placements build: only the third has a failure, as its badge says.
    enter(&mut shell, LEG_2);
    assert!(!has(&shell, "debug dump step: 2 Fillet 1 error: "));
}

/// The Assembly on screen with its instances' ids, in the order of the Parts panel.
fn instances(shell: &ShellHarness) -> (DataId, Vec<uuid::Uuid>, usize) {
    let view = shell.project_view().expect("a tab is on screen");
    let assembly = shell.tab_data().expect("a tab is on screen");
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .expect("the tab shows the Assembly");
    let ids = data.persistent.instances().iter().map(|i| i.id).collect();
    (assembly, ids, data.persistent.joints().len())
}

/// Opens Extrude 1 of the part edited in place and types `depth` into it, a draft.
fn draft_depth(shell: &mut ShellHarness, depth: &str) {
    shell.driver_msg("edit:1");
    shell.driver_msg(&format!("value:{depth}"));
    shell.settle();
    assert!(
        has(shell, &format!("debug dump numbers: Depth=\"{depth}\"")),
        "the draft holds {depth}: {:#?}",
        lines(shell, "debug dump numbers")
    );
}

#[test]
fn a_draft_in_place_builds_to_the_end_once_per_set_of_values_and_names_failures() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell, LEG_2);
    draft_depth(&mut shell, "70");
    shell.settle_drawn();
    let builds = lines(&shell, "debug dump in place build: ");
    assert!(
        builds.iter().any(|l| l == "own values errors=[]"),
        "{builds:#?}"
    );
    assert!(
        builds
            .iter()
            .any(|l| l == "values of Untitled 1 (2) errors=[]"),
        "{builds:#?}"
    );
    assert!(
        builds
            .iter()
            .any(|l| l.starts_with("values of Untitled 1 (3) errors=[") && l.contains("fillet")),
        "{builds:#?}"
    );
    assert_eq!(builds.len(), 3, "{builds:#?}");
    let status = lines(&shell, "debug dump in place status: ");
    assert!(
        status
            .iter()
            .any(|l| l.starts_with("error: With Untitled 1 (3)'s values: Fillet 1 fails.")),
        "{status:#?}"
    );
}

#[test]
fn the_status_block_names_three_failing_placements_and_counts_the_rest() {
    let _serial = serial();
    let mut shell = assembly();
    let (assembly, _, _) = instances(&shell);
    // Four more copies of the third placement, whose radius override fails the fillet.
    let failing = {
        let view = shell.project_view().expect("a tab is on screen");
        let data = view
            .open_data_by_id::<AssemblyModule>(assembly)
            .expect("the tab shows the Assembly");
        data.persistent.instances()[LEG_3].clone()
    };
    for number in 5..9 {
        shell.change_assembly(
            assembly,
            assembly_module::assembly::AssemblyTransaction::AddInstance(
                assembly_module::assembly::Instance {
                    id: uuid::Uuid::new_v4(),
                    number,
                    ..failing.clone()
                },
            ),
        );
    }
    shell.settle();
    enter(&mut shell, LEG_2);
    draft_depth(&mut shell, "70");
    shell.settle_drawn();
    let status = lines(&shell, "debug dump in place status: ");
    let failures: Vec<_> = status
        .iter()
        .filter(|l| l.starts_with("error: With ") && l.contains("'s values: Fillet 1 fails."))
        .collect();
    assert_eq!(failures.len(), 3, "{status:#?}");
    assert!(
        status
            .iter()
            .any(|l| l == "error: And 2 more placements fail."),
        "{status:#?}"
    );
}

#[test]
fn a_dialog_field_names_the_value_at_the_edited_placement_and_back_the_rows_mark_the_draft() {
    let _serial = serial();
    let mut shell = assembly();
    assert!(lines(&shell, "debug dump kept draft: ").is_empty());
    enter(&mut shell, LEG_2);
    // The Parameters panel lies folded here, so only the dialog can show the note.
    let note = "Untitled 1 (2) (this one) uses 80 mm";
    assert!(!shell.shows_text(note));
    shell.driver_msg("edit:1");
    shell.settle();
    assert!(shell.shows_text(note), "{:#?}", shell.texts());
    // A plain number typed in its place reads the same at every placement.
    draft_depth(&mut shell, "70");
    assert!(!shell.shows_text(note));

    back(&mut shell);
    assert_eq!(
        lines(&shell, "debug dump kept draft: "),
        [
            "Untitled 1 under Untitled 1",
            "Untitled 1 (2) under Untitled 1",
            "Untitled 1 (3) under Untitled 1",
            "Untitled 1 (4) under Untitled 1"
        ]
    );
}

#[test]
fn a_sketch_on_a_copy_only_this_placement_makes_says_what_the_part_s_own_values_find() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell, LEG_2);
    // The top face of the fourth copy, which the part's own count of 2 does not make.
    shell.key("Escape");
    shell.click_view(on_screen(&shell, [90.0, 0.0, 80.0]));
    shell.driver_msg("add:sketch");
    shell.settle_builds();
    let status = lines(&shell, "debug dump in place status: ");
    assert!(
        status
            .iter()
            .any(|l| l.starts_with("error: With Untitled 1's own values: ")
                && l.contains("no longer in the model")),
        "{status:#?}"
    );
}

#[test]
fn removing_an_inline_part_s_placement_ends_editing_in_place_and_keeps_its_draft() {
    let _serial = serial();
    let mut shell = assembly();
    let (assembly, ids, _) = instances(&shell);
    enter(&mut shell, PLATE_2);
    draft_depth(&mut shell, "7");
    shell.change_assembly(
        assembly,
        assembly_module::assembly::AssemblyTransaction::RemoveInstance(ids[PLATE_2]),
    );
    // Read at once, as a notice stays for a moment only.
    assert_eq!(
        shell.notice().as_deref(),
        Some("Part 1 (2) was removed, so editing in place ended.")
    );
    shell.settle();
    assert_eq!(shell.in_place(), None);
    assert!(
        has(&shell, "debug dump kept draft: Part 1 under Part 1"),
        "{:#?}",
        lines(&shell, "debug dump kept draft")
    );
    enter(&mut shell, PLATE_2 - 1);
    assert!(has(&shell, "debug dump numbers: Depth=\"7\""));
}

#[test]
fn undoing_the_deletion_of_an_inline_part_brings_back_its_placements_joint_and_draft() {
    let _serial = serial();
    let mut shell = assembly();
    let (_, before, joints) = instances(&shell);
    enter(&mut shell, PLATE_2);
    draft_depth(&mut shell, "7");
    shell.msg("tab:0");
    shell.msg("delinline:0");
    let question = shell.delete_question().expect("the confirm is open");
    assert!(
        question.ends_with("Its unfinished edit goes too."),
        "{question}"
    );
    shell.msg("confirmdel");
    shell.settle();
    shell.command_key("z");
    shell.settle();
    shell.msg("tab:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    let (_, after, joints_after) = instances(&shell);
    assert_eq!(after, before, "the placements come back");
    assert_eq!(joints_after, joints, "the joint comes back");
    enter(&mut shell, PLATE_2);
    assert!(
        has(&shell, "debug dump numbers: Depth=\"7\""),
        "the draft comes back"
    );
}

/// The shell showing a new Assembly `Untitled 3`, which places `Untitled 2` and one `Untitled 1`
/// of its own overriding `radius` with 25 mm, which its fillet can't take.
fn assembly_around() -> ShellHarness {
    let mut shell = assembly();
    shell.msg("newassembly");
    shell.settle();
    for (source, values) in [(1, None), (0, Some("override:radius=25"))] {
        shell.workspace_msg(&format!("insertsrc:{source}"));
        if let Some(values) = values {
            shell.workspace_msg(values);
        }
        shell.workspace_msg("accept");
        shell.settle();
    }
    shell
}

/// Edits `Untitled 1 (2)` of the `Untitled 2` that [`assembly_around`] places.
fn enter_inside(shell: &mut ShellHarness) {
    shell.workspace_msg(&format!("partinplace:0/{LEG_2}"));
    shell.settle();
    let at = shell.in_place().expect("it is edited in place");
    assert_eq!(at.way.len(), 2);
}

#[test]
fn inside_a_placed_assembly_the_notes_read_its_values_and_name_the_placements_outside_it() {
    let _serial = serial();
    let mut shell = assembly_around();
    enter_inside(&mut shell);
    let placements = lines(&shell, "debug dump in place placement: ");
    let names: Vec<_> = placements
        .iter()
        .filter_map(|line| line.split_once(" edited="))
        .collect();
    let expected = [
        ("Untitled 1", "false overrides=[]"),
        (
            "Untitled 1 (2)",
            "true overrides=[\"count=4\", \"length=80\"]",
        ),
        ("Untitled 1 (3)", "false overrides=[\"radius=20\"]"),
        ("Untitled 1 (4)", "false overrides=[]"),
        (
            "Untitled 1 in Untitled 3",
            "false overrides=[\"radius=25\"]",
        ),
    ];
    assert_eq!(names, expected);

    let parameters = lines(&shell, "debug dump in place parameter: ");
    for note in [
        "length: Untitled 1 (2) (this one) uses 80 mm",
        "radius: Untitled 1 in Untitled 3 uses 25 mm",
    ] {
        assert!(
            parameters.iter().any(|line| line == note),
            "{note} in {parameters:#?}"
        );
    }
    shell.driver_msg("edit:1");
    shell.settle();
    let note = "Untitled 1 (2) (this one) uses 80 mm";
    assert!(shell.shows_text(note), "{:#?}", shell.texts());
}

#[test]
fn a_draft_inside_a_placed_assembly_names_the_placements_that_fail_in_and_outside_it() {
    let _serial = serial();
    let mut shell = assembly_around();
    enter_inside(&mut shell);
    draft_depth(&mut shell, "70");
    shell.settle_drawn();
    let mut builds = lines(&shell, "debug dump in place build: ");
    builds.sort();
    // The part's own values, those of the edited placement and the two that fail, each once.
    assert_eq!(builds.len(), 4, "{builds:#?}");
    assert_eq!(builds[0], "own values errors=[]");
    let status = lines(&shell, "debug dump in place status: ");
    for name in ["Untitled 1 (3)", "Untitled 1 in Untitled 3"] {
        let failing = format!("error: With {name}'s values: Fillet 1 fails.");
        assert!(
            status.iter().any(|line| line.starts_with(&failing)),
            "{failing} in {status:#?}"
        );
    }
}

/// Where the pointer rests on the Parts row of the `n`-th placement, which is free.
fn row(shell: &ShellHarness, n: usize) -> iced::Point {
    let free = shell.text_bounds("free").expect("Leg 2 is free");
    let below = f32::from(u16::try_from(n - LEG_2).expect("a small index")) * 32.0;
    iced::Point::new(free.x - 60.0, free.center_y() + below)
}

#[test]
fn a_parts_row_shows_its_cut_note_and_its_error_in_one_tip() {
    let _serial = serial();
    let shell = assembly();
    let whole = shell.tips_at(row(&shell, LEG_2));
    let failed = shell.tips_at(row(&shell, LEG_3));
    assert_eq!(whole.len(), 1, "the whole note of Leg 2: {whole:?}");
    assert_eq!(failed.len(), 1, "the note and the error: {failed:?}");
    // Leg 3 has no body, so its tip holds the error where that of Leg 2 names the material.
    assert_ne!(failed[0].size(), whole[0].size(), "{failed:?}");
}

#[test]
fn a_parts_note_is_cut_between_its_values() {
    let _serial = serial();
    let mut shell = assembly();
    shell.workspace_msg("partrename:1");
    shell.workspace_msg("renametext:Leg");
    shell.workspace_msg("renamecommit");
    shell.settle();
    let cut = "from Untitled 1, \u{2026}";
    assert!(shell.shows_text(cut), "{:?}", shell.texts());
}

/// Whether a finger's tap opens a tip somewhere right of `name` in its row of the side panel, and
/// whether one on the name does.
fn taps(shell: &ShellHarness, name: iced::Rectangle) -> (bool, bool) {
    let opens = |x| {
        !shell
            .tips_after_tap(iced::Point::new(x, name.center_y()))
            .is_empty()
    };
    let end = (15_u8..32).map(|x| f32::from(x) * 10.0);
    (
        end.filter(|x| *x > name.x + name.width + 20.0).any(opens),
        opens(name.center_x()),
    )
}

#[test]
fn a_finger_opens_the_error_of_a_step_on_its_mark_only() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell, LEG_3);
    let name = |label| shell.text_bounds(label).expect("the Design tree lists it");
    assert_eq!(taps(&shell, name("Fillet 1")), (true, false));
    assert_eq!(taps(&shell, name("Extrude 1")), (false, false));
}
