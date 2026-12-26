//! The Assembly workspace driven without a window, through the debug driver's messages.
#![cfg(debug_driver)]

use assembly_module::assembly::Instance;
use assembly_module::session::{AssemblyDraft, DraftItem};
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

fn draft(assembly: &WorkspaceHarness) -> Option<AssemblyDraft> {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    data.session_data.draft.clone()
}

#[test]
fn a_ray_traced_preview_belongs_to_the_assembly_tab() {
    let mut assembly = WorkspaceHarness::assembly();
    let default = assembly.appearance();
    assert!(!default.ray_traced);
    assert!(default.studio);
    let entries = assembly.project().log_len();
    assembly.msg("renderer:ray");
    assembly.msg("previewfinish:plastic");
    assembly.msg("studio:off");
    assert!(!assembly.appearance().studio);
    assert!(assembly.appearance().ray_traced);
    assert_eq!(
        assembly.appearance().finish,
        modeling_workspace::viewport::appearance::Finish::Plastic
    );
    assert_eq!(assembly.project().log_len(), entries);
    assembly.reopen();
    assert_eq!(assembly.appearance(), default);
}

#[test]
fn undo_after_cancel_reopens_the_draft_with_its_typed_value_and_undo_step() {
    let mut assembly = WorkspaceHarness::assembly();
    // `insertsrc` counts the documents by name, so `Part` follows `Assembly`.
    assembly.msg("insertsrc:1");
    assembly.msg("value:x=10");
    let typed = draft(&assembly).expect("Insert opens a draft");
    let mark = assembly.project().history_mark();
    assembly.msg("cancel");
    assert_eq!(draft(&assembly), None, "Cancel closes the draft");

    assembly.msg("undo");

    assert_eq!(draft(&assembly), Some(typed));
    assert_eq!(
        assembly.project().history_mark(),
        mark,
        "the assembly's own history stays"
    );
}

#[test]
fn closing_the_tab_keeps_an_open_insert_draft_for_the_reopened_tab() {
    let mut assembly = WorkspaceHarness::assembly();
    assembly.msg("insertsrc:1");
    assembly.msg("value:x=10");
    let open = draft(&assembly).expect("Insert opens a draft");

    assembly.reopen();

    assert_eq!(draft(&assembly), Some(open));
    assert!(
        assembly.has_dialog(),
        "the reopened tab shows the draft's dialog"
    );
}

fn instances(assembly: &WorkspaceHarness) -> Vec<Instance> {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    data.persistent.instances().to_vec()
}

fn instance(draft: &AssemblyDraft) -> &Instance {
    match &draft.draft.item {
        DraftItem::Instance(instance) => instance,
        _ => panic!("expected an instance draft"),
    }
}

#[test]
fn undo_and_redo_inside_a_draft_step_through_its_checkpoints() {
    let mut assembly = WorkspaceHarness::assembly();
    assembly.msg("insertsrc:1");
    assembly.msg("value:x=10");
    let moved = draft(&assembly).expect("Insert opens a draft");
    assembly.msg("value:rotate_z=30");
    let turned = draft(&assembly).expect("the draft stays open");

    assembly.msg("undo");
    assert_eq!(
        draft(&assembly).map(|d| d.draft.item),
        Some(moved.draft.item)
    );
    assembly.msg("redo");

    let redone = draft(&assembly).expect("the draft stays open");
    assert_eq!(redone.draft.item, turned.draft.item);
    assert_eq!(
        (redone.draft.history.len(), redone.draft.redo.len()),
        (2, 0)
    );
}

#[test]
fn an_accepted_insert_draft_adds_one_instance_in_one_undo_step() {
    let mut assembly = WorkspaceHarness::assembly();
    assembly.msg("insertsrc:1");
    assembly.msg("value:x=10");
    let typed = draft(&assembly).expect("Insert opens a draft");

    assembly.msg("accept");

    assert_eq!(draft(&assembly), None, "Accept closes the draft");
    assert_eq!(instances(&assembly), [instance(&typed).clone()]);
    assembly.msg("undo");
    assert_eq!(instances(&assembly), []);
}

/// The assembly of the recovery fixture, whose second instance places a box and is free.
fn assembly_with_a_free_box() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

#[test]
fn a_move_draft_accepted_after_an_undo_commits_what_it_shows() {
    let mut assembly = assembly_with_a_free_box();
    assembly.msg("move:1");
    assembly.msg("value:x=25");
    assembly.msg("value:rotate_z=30");
    assembly.msg("undo");
    let shown = draft(&assembly).expect("Move opens a draft");

    assembly.msg("accept");

    assert_eq!(draft(&assembly), None, "Accept closes the draft");
    assert_eq!(instances(&assembly)[1], *instance(&shown));
}

/// An assembly placing once a 20 mm block whose height is the part parameter `knob_h` = 12 mm.
fn assembly_with_a_part_parameter() -> WorkspaceHarness {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    let data = serde_json::from_value(serde_json::json!("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

/// The placement and the stored overrides of the open dialog's instance.
fn drafted(assembly: &WorkspaceHarness) -> (modeling_module::placement::Placement, Vec<String>) {
    let draft = draft(assembly).expect("the dialog opens a draft");
    let instance = instance(&draft);
    (
        instance.placement,
        instance
            .overrides
            .values()
            .map(|e| e.text.clone())
            .collect(),
    )
}

/// Clicks the last text field the page shows, which selects its text.
fn click_last_field(assembly: &mut WorkspaceHarness) {
    let field = *assembly.ui_fields().last().expect("the page shows a field");
    assembly.ui_click(field.center());
}

#[test]
fn fractions_place_a_part_and_set_its_parameters() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    assembly.msg("override:knob_h=1/2 in");
    assert_eq!(drafted(&assembly).1, ["1/2 in"]);

    let mut assembly = assembly_with_a_free_box();
    assembly.msg("move:1");
    assembly.msg("value:x=1 1/2\"");
    let (placed, _) = drafted(&assembly);
    assert!((placed.translation[0] - 38.1).abs() < 1e-9, "{placed:?}");
}

#[test]
fn a_part_parameter_field_keeps_the_keys_after_its_first_sets_an_override() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    let (placed, _) = drafted(&assembly);
    click_last_field(&mut assembly);

    assembly.ui_type("20");

    assert_eq!(drafted(&assembly), (placed, vec!["20".to_owned()]));
}

#[test]
fn a_part_parameter_field_keeps_the_keys_after_its_value_fails_the_part() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    assembly.msg("override:knob_h=2");
    let (placed, _) = drafted(&assembly);
    click_last_field(&mut assembly);

    assembly.ui_type("0");
    assert!(
        assembly
            .dump()
            .iter()
            .any(|line| line.starts_with("debug dump instance:") && !line.contains("errors=[]")),
        "the part fails with knob_h at 0"
    );
    assembly.ui_type(".5");

    assert_eq!(drafted(&assembly), (placed, vec!["0.5".to_owned()]));
}

#[test]
fn enter_in_a_part_parameter_field_keeps_the_typed_value_and_then_accepts() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    let (placed, _) = drafted(&assembly);
    click_last_field(&mut assembly);
    assembly.ui_type("20");

    assembly.ui_key("Enter");
    assert_eq!(drafted(&assembly), (placed, vec!["20".to_owned()]));

    assembly.ui_key("Enter");
    assert_eq!(draft(&assembly), None, "Enter with nothing typed accepts");
    assert_eq!(
        instances(&assembly)[0]
            .overrides
            .values()
            .map(|e| e.text.clone())
            .collect::<Vec<_>>(),
        ["20"]
    );
}

#[test]
fn a_parameter_that_names_its_unit_shows_no_second_one() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    assert!(
        assembly.ui_text("mm").is_some(),
        "a plain number has a unit"
    );
    click_last_field(&mut assembly);

    assembly.ui_type("80 mm");

    assert!(assembly.ui_text("mm").is_none());
    assert_eq!(drafted(&assembly).1, ["80 mm"]);
}

#[test]
fn a_digit_typed_in_the_parameters_dialog_moves_no_part() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    let shown = drafted(&assembly);

    assembly.ui_key("5");

    assert_eq!(drafted(&assembly), shown);
}

#[test]
fn the_insert_filter_keeps_the_keys_after_its_first_hides_the_own_parts() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("insert");
    click_last_field(&mut assembly);

    // No own part's name holds a "u", so the "In this assembly" group leaves.
    assembly.ui_type("unt");

    assert!(
        assembly
            .dump()
            .iter()
            .any(|line| line.contains(r#"picker=Some((None, "unt"))"#)),
        "{:?}",
        assembly.dump().last()
    );
}

#[test]
fn the_parts_rows_of_one_frame_check_the_built_assembly_once() {
    let mut assembly = WorkspaceHarness::assembly();
    for _ in 0..20 {
        assembly.msg("insertsrc:1");
        assembly.msg("accept");
    }
    assembly.show_side_panels();
    let before = assembly.build_checks();

    assert!(assembly.ui_text("Parts").is_some(), "the Parts panel shows");

    let checks = assembly.build_checks() - before;
    assert!(
        checks <= 4,
        "one frame of 20 rows checked the kept builds {checks} times"
    );
}

#[test]
fn a_joint_picked_with_a_finger_is_dark_again_after_the_next_dialog() {
    let mut assembly = assembly_with_a_free_box();
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.msg("jtype:slider");
    assembly.msg("accept");
    assembly.show_side_panels();
    let row = assembly.ui_text("Slider 1").expect("the joint has a row");
    let lit = |assembly: &WorkspaceHarness| assembly.view_state().inbox.outlined_parts.len();
    assembly.ui_tap(row.center());
    assert_eq!(lit(&assembly), 2);
    assembly.msg("insertsrc:0");
    assembly.msg("cancel");
    assert_eq!(lit(&assembly), 0);
}

#[test]
fn a_drag_that_pans_on_a_held_part_shows_its_lock_mark() {
    for held in [true, false] {
        let mut assembly = assembly_with_a_free_box();
        if held {
            assembly.msg("ground:1");
        }
        assembly.msg("fit");
        // The middle of the second box, 40 x 25 x 10 mm at X 60.
        let at = assembly.on_screen([80.0, 12.5, 5.0]);
        let id = instances(&assembly)[1].id.to_string();
        let locked = |assembly: &WorkspaceHarness| {
            let dump = assembly.dump();
            let handles = dump.iter().find(|line| line.contains("dump handles:"));
            handles.is_some_and(|line| line.contains(&format!("lock=Some(({id}")))
        };
        let hovers = |assembly: &WorkspaceHarness| assembly.view_state().view.hovered.is_some();

        assembly.move_to(at);
        assert!(hovers(&assembly) && !locked(&assembly), "held={held}");
        let camera = assembly.view_state().view.camera.clone();

        assembly.press();
        assembly.move_to(iced::Point::new(at.x + 40.0, at.y + 10.0));
        let panned = assembly.view_state().view.camera != camera;
        assert_eq!((panned, locked(&assembly)), (held, held), "held={held}");
        assert!(!held || !hovers(&assembly), "the held part draws hovered");

        assembly.release();
        assert!(!locked(&assembly), "held={held}");
    }
}

/// Types `text` into the dialog's text field `index`, then presses Enter, which keeps it.
fn type_into(assembly: &mut WorkspaceHarness, index: usize, text: &str) {
    let field = assembly.ui_fields()[index];
    assembly.ui_click(field.center());
    assembly.ui_type(text);
    assembly.ui_key("Enter");
}

const ROTATE_Z: usize = 5;

#[test]
fn a_typed_rotation_keeps_the_middle_after_a_typed_position() {
    let mut control = assembly_with_a_free_box();
    control.msg("move:1");
    control.msg("value:x=50");
    control.msg("value:rotate_z=20");
    let turned = instance(&draft(&control).expect("Move opens a draft")).placement;
    let mut assembly = assembly_with_a_free_box();
    assembly.msg("move:1");
    type_into(&mut assembly, 0, "50");
    let typed = draft(&assembly).expect("Enter keeps the dialog open");

    type_into(&mut assembly, ROTATE_Z, "20");

    let after = draft(&assembly).expect("Enter keeps the dialog open");
    let moved = instance(&after).placement.translation;
    assert!(
        (turned.translation[0] - 50.0).abs() > 1.0,
        "the part's middle is off its origin"
    );
    for (moved, turned) in moved.into_iter().zip(turned.translation) {
        assert!((moved - turned).abs() < 1e-9, "{moved} is not {turned}");
    }
    let shown: f64 = assembly.ui_field_texts()[0].parse().expect("X is a number");
    assert!((shown - moved[0]).abs() < 0.01, "X shows {shown}");
    assembly.msg("undo");
    assert_eq!(
        draft(&assembly).map(|d| d.draft.item),
        Some(typed.draft.item),
        "one Undo takes back the rotation"
    );
}

#[test]
fn a_typed_rotation_leaves_no_expression_in_a_position_it_moved() {
    let mut assembly = assembly_with_a_free_box();
    assembly.msg("addparam:gap=50");
    assembly.msg("move:1");
    type_into(&mut assembly, 0, "gap");
    let typed = draft(&assembly).expect("Enter keeps the dialog open");
    assert!(!instance(&typed).expressions.is_empty());

    type_into(&mut assembly, ROTATE_Z, "20");

    let after = draft(&assembly).expect("Enter keeps the dialog open");
    assert!(instance(&after).expressions.is_empty());
    assert!((instance(&after).placement.translation[0] - 50.0).abs() > 1.0);
}

#[test]
fn a_length_past_1_km_is_refused_in_a_placement_and_in_a_part_parameter() {
    const REFUSED: &str = "Enter a length of at most 1 km.";
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    let kept = drafted(&assembly).1;
    assembly.msg("override:knob_h=1e308");
    assert!(assembly.ui_text(REFUSED).is_some());
    assert_eq!(drafted(&assembly).1, kept);

    let mut assembly = WorkspaceHarness::assembly();
    assembly.msg("insertsrc:1");
    let refused = |assembly: &WorkspaceHarness| {
        let line = format!("debug dump status: error: X: {REFUSED}");
        assembly.dump().contains(&line)
    };
    assembly.msg("value:x=1000001");
    assert!(refused(&assembly), "{:?}", assembly.dump());
    assembly.msg("value:x=1000000");
    assert!(!refused(&assembly));
}
