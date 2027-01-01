//! The Assembly workspace driven without a window, through the debug driver's messages.
#![cfg(debug_driver)]

mod common;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::number::Number;
use assembly_module::session::{AssemblyDraft, DraftItem};
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use common::logged_transactions;
use iced::Point;
use modeling_module::expression::{Expression, Units};
use modeling_module::placement::MovedNumbers;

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
fn undo_after_cancel_keeps_flip_and_axis_when_picking_the_socket_again() {
    let archive = include_bytes!("data/baselines/ball-in-socket.cadara");
    let data = serde_json::from_value(serde_json::json!("1debeb1b-9b1a-405b-9819-791cbcfe86b4"))
        .expect("the assembly of the ball and socket");
    let mut tab = WorkspaceHarness::import(archive, data);
    tab.msg("view:iso");
    tab.msg("fit");
    // The ball covers the socket.
    tab.msg("parthide:1");
    tab.msg("editjoint:0");
    tab.msg("flip");
    tab.msg("jaxis:x");
    let joint = |tab: &WorkspaceHarness| {
        let DraftItem::Joint(joint) = draft(tab).unwrap().draft.item else {
            panic!("the joint dialog is open");
        };
        joint
    };
    let chosen = joint(&tab);
    let automatic = chosen.flip_as_drawn(&tab.built().occurrences).unwrap();
    assert_ne!(chosen.flip, automatic);
    assert_eq!(chosen.axis, assembly_module::joint::JointAxis::X);

    tab.msg("cancel");
    assert!(draft(&tab).is_none());
    tab.msg("undo");
    assert_eq!(joint(&tab), chosen);
    let socket = chosen.second.as_deref().unwrap();
    let center = socket.frame(&tab.built()).unwrap().translation.vector;
    tab.msg("clear:second");
    assert!(joint(&tab).second.is_none());
    // Through the open socket onto its wall.
    tab.click_world(center.into());

    let picked = joint(&tab);
    assert_eq!(
        picked.flip_as_drawn(&tab.built().occurrences),
        Some(automatic)
    );
    assert_eq!((picked.flip, picked.axis), (chosen.flip, chosen.axis));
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

#[test]
fn the_last_insert_cannot_close_a_loop_between_two_tabs() {
    for reverse in [false, true] {
        let mut tabs = WorkspaceHarness::assembly();
        let a = tabs.data();
        let b = tabs.create_tab(cadara_lib::workspaces::ASSEMBLY, "/Cabinet");
        // By document name, Assembly, Cabinet, Part.
        for data in [a, b] {
            tabs.show_tab_of(data);
            tabs.msg("insertsrc:2");
            tabs.msg("accept");
        }
        let (host, source, name, insert_source, insert_host) = if reverse {
            (b, a, "Assembly", "insertsrc:0", "insertsrc:1")
        } else {
            (a, b, "Cabinet", "insertsrc:1", "insertsrc:0")
        };
        tabs.show_tab_of(host);
        tabs.msg(insert_source);
        let open = draft(&tabs).unwrap();
        assert_eq!(instance(&open).source, source);
        tabs.show_tab_of(source);
        tabs.msg(insert_host);
        tabs.msg("accept");
        assert_eq!(instances(&tabs)[1].source, host);

        tabs.show_tab_of(host);
        tabs.msg("accept");

        assert_eq!(instances(&tabs).len(), 1);
        assert_eq!(draft(&tabs), Some(open));
        let reason = format!(
            "{name} already uses this assembly. Cancel, or take this assembly out of it first."
        );
        assert!(tabs.ui_text(&reason).is_some());
        assert!(tabs.view().reaches(source, host));
        assert!(!tabs.view().reaches(host, source));

        tabs.show_tab_of(source);
        tabs.msg("undo");
        tabs.show_tab_of(host);
        tabs.msg("accept");
        assert_eq!(instances(&tabs)[1].source, source);
    }
}

#[test]
fn an_insert_cannot_add_a_source_deleted_while_the_dialog_was_open() {
    let mut tab = WorkspaceHarness::assembly();
    tab.msg("insertsrc:1");
    let source = instance(&draft(&tab).unwrap()).source;
    let view = tab.view();
    let mut changes = project::ChangeBuilder::from(&**view);
    let owner = view.owner_of(source).unwrap();
    view.open_document(owner).unwrap().delete(&mut changes);
    tab.apply_elsewhere(changes);

    tab.msg("accept");

    assert!(instances(&tab).is_empty());
    assert!(tab.has_dialog());
    assert!(tab.ui_text("There is nothing to place").is_some());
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
fn a_move_cannot_restore_a_deleted_placement_that_would_now_close_a_loop() {
    let mut tabs = assembly_with_a_free_box();
    let source = tabs.data();
    let mut placed = instances(&tabs)[1].clone();
    placed.source = source;
    let host = tabs.create_tab(cadara_lib::workspaces::ASSEMBLY, "/Cabinet");
    tabs.change_assembly(AssemblyTransaction::AddInstance(placed.clone()));
    tabs.msg("move:0");
    tabs.msg("value:x=70");
    assert_eq!(instance(&draft(&tabs).unwrap()).source, source);

    tabs.change_elsewhere::<AssemblyModule>(host, [AssemblyTransaction::RemoveInstance(placed.id)]);
    placed.source = host;
    placed.id = uuid::Uuid::new_v4();
    tabs.change_elsewhere::<AssemblyModule>(source, [AssemblyTransaction::AddInstance(placed)]);
    tabs.msg("accept");

    assert!(tabs.has_dialog());
    assert!(instances(&tabs).is_empty());
    assert!(tabs.view().reaches(source, host));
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

#[test]
fn a_move_stores_only_the_numbers_it_changed() {
    let mut assembly = assembly_with_a_free_box();
    let before = instances(&assembly)[1].placement;
    assembly.msg("move:1");
    assembly.msg("value:x=25");
    assembly.msg("value:y=7");
    assembly.msg(&format!("value:x={}", before.translation[0]));
    let moved = MovedNumbers {
        translation: [None, Some(7.0), None],
        rotation_deg: None,
    };
    let y = Number::Position(1);
    let typed = InstanceChange::SetExpression(y, None);
    assert_eq!(
        changes(&assembly),
        [InstanceChange::MoveNumbers(moved), typed]
    );
}

/// The changes Accept would write for the open draft of `assembly`.
fn changes(assembly: &WorkspaceHarness) -> Vec<InstanceChange> {
    let shown = draft(assembly).expect("the dialog opens a draft");
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    let edits = shown.accept(data.persistent, None).into_iter();
    let changes = edits.map(|edit| match edit {
        AssemblyTransaction::EditInstance { change, .. } => change,
        other => panic!("only the part is edited, not {other:?}"),
    });
    changes.collect()
}

#[test]
fn an_expression_of_the_value_a_part_has_is_stored() {
    let mut assembly = assembly_with_a_free_box();
    let x = instances(&assembly)[1].placement.translation[0];
    assembly.msg(&format!("addparam:side={x}"));
    assembly.msg("addparam:tilt=0");
    let typed = |text: &str| Expression::new(text, Units::default());
    for (field, number, text) in [
        ("x", Number::Position(0), "side"),
        ("rotate_z", Number::Rotation(2), "tilt"),
    ] {
        assembly.msg("move:1");
        assembly.msg(&format!("value:{field}={text}"));
        let stored = InstanceChange::SetExpression(number, Some(typed(text)));
        assert_eq!(changes(&assembly), [stored]);
        assembly.msg("accept");
        assert!(instances(&assembly)[1].expressions.get(number).is_some());
    }

    // The value typed over it fixes the number again.
    for (field, number, value) in [
        ("x", Number::Position(0), x),
        ("rotate_z", Number::Rotation(2), 0.0),
    ] {
        assembly.msg("move:1");
        assembly.msg(&format!("value:{field}={value}"));
        let stored = InstanceChange::SetExpression(number, None);
        assert_eq!(changes(&assembly), [stored]);
        assembly.msg("accept");
        assert!(instances(&assembly)[1].expressions.get(number).is_none());
    }
}

#[test]
fn an_expression_of_the_value_a_new_part_has_is_stored() {
    let mut assembly = assembly_with_a_free_box();
    assembly.msg("insertsrc:0");
    let shown = draft(&assembly).expect("Insert opens a draft");
    let x = instance(&shown).placement.translation[0];
    assembly.msg(&format!("addparam:side={x}"));
    assembly.msg("value:x=side");
    assembly.msg("accept");
    let added = instances(&assembly).pop().expect("the part was added");
    let x = added.expressions.get(Number::Position(0));
    assert_eq!(x.map(|e| e.text.as_str()), Some("side"));
}

#[test]
fn a_part_dragged_by_its_body_in_the_top_view_stores_no_height() {
    let mut assembly = assembly_with_a_free_box();
    assembly.msg("move:1");
    assembly.msg("value:y=143.7");
    assembly.msg("value:z=93.3");
    assembly.msg("accept");
    assembly.msg("view:top");
    assembly.msg("fit");
    let before = instances(&assembly)[1].placement;
    let [x, y, _] = before.translation;
    let top = assembly.on_screen([x + 3.0, y + 2.0, 93.3]);
    assembly.move_to(top);
    assembly.press();
    for step in 1..=6u8 {
        assembly.wait(30);
        let t = f32::from(step) * 7.0;
        assembly.move_to(top + iced::Vector::new(t, t * 0.7));
    }
    assembly.release();
    let after = instances(&assembly)[1].placement;
    assert_ne!(after.translation[0], before.translation[0]);
    assert_ne!(after.translation[1], before.translation[1]);
    let logged = logged_transactions(&assembly);
    let mut moves = logged
        .iter()
        .filter_map(|t| t.pointer("/EditInstance/change/MoveNumbers"));
    let moved = moves.next_back().expect("the drag is stored");
    assert_eq!(moved["translation"][2], serde_json::Value::Null, "{moved}");
}

/// An assembly placing once a 20 mm block whose height is the part parameter `knob_h` = 12 mm.
fn assembly_with_a_part_parameter() -> WorkspaceHarness {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    let data = serde_json::from_value(serde_json::json!("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

#[test]
fn escape_closes_interference_before_the_parts_list() {
    let mut tab = assembly_with_a_part_parameter();
    let mut second = instances(&tab).remove(0);
    second.id = uuid::Uuid::from_u128(42);
    second.number = 2;
    tab.change_assembly(AssemblyTransaction::AddInstance(second));
    tab.show_side_panels();
    tab.msg("partslist");
    tab.msg("interference");
    let open = |tab: &WorkspaceHarness| {
        tab.dump()
            .iter()
            .any(|line| line.starts_with("debug dump interference:"))
    };
    assert!(open(&tab));
    tab.msg("escape");
    assert!(!open(&tab));
    assert!(tab.ui_text("Quantity").is_some());
    tab.msg("escape");
    assert!(tab.ui_text("Quantity").is_none());
}

/// Capture the bytes at the save boundary, then act as if the user cancelled the picker.
fn capture_parts_csv(
    tab: &mut WorkspaceHarness,
    view: std::sync::Weak<project::ProjectView>,
    data: project::DataId,
) -> Option<(String, Vec<u8>)> {
    use assembly_workspace::{AssemblyWorkspace, Message};
    use std::sync::{Arc, OnceLock};
    use workspace_kit::kinds::WorkspaceMessage;
    let file = Arc::new(OnceLock::new());
    tab.send(WorkspaceMessage::of::<AssemblyWorkspace>(
        Message::CapturePartsList(view, data, Arc::clone(&file)),
    ));
    file.get().cloned()
}

fn parts_csv(tab: &mut WorkspaceHarness) -> Option<(String, Vec<u8>)> {
    let view = std::sync::Arc::downgrade(tab.view());
    let data = tab.data();
    capture_parts_csv(tab, view, data)
}

#[test]
fn the_parts_list_compares_variants_in_history_without_writing() {
    let mut assembly = assembly_with_a_part_parameter();
    let mut second = instances(&assembly).remove(0);
    second.id = uuid::Uuid::from_u128(42);
    second.number = 2;
    assembly.change_assembly(AssemblyTransaction::AddInstance(second));
    assembly.msg("partparams:0");
    assembly.msg("override:knob_h=20 mm");
    assembly.msg("accept");
    assembly.read_only();
    assembly.show_side_panels();
    let entries = assembly.project().log_len();
    let action = assembly
        .ui_text("Parts list")
        .expect("the Parts panel offers quantities");
    assembly.ui_click(action.center());
    assert!(assembly.ui_text("In /Untitled 1\nknob_h = 12 mm").is_some());
    assert!(assembly.ui_text("In /Untitled 1\nknob_h = 20 mm").is_some());
    assert!(assembly.ui_text("2 parts in total").is_some());
    assert!(assembly.ui_text("Export CSV").is_some());
    assembly.take_notices();
    let (stem, bytes) = parts_csv(&mut assembly).unwrap();
    assert_eq!(stem, "Untitled 1");
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        concat!(
            "\u{feff}\"Part\",\"Details\",\"Quantity\"\r\n",
            "\"Part 1\",\"In /Untitled 1\nknob_h = 20 mm\",1\r\n",
            "\"Part 1\",\"In /Untitled 1\nknob_h = 12 mm\",1\r\n",
        )
    );
    assert!(assembly.take_notices().is_empty());
    let back = assembly
        .ui_text("Back")
        .expect("the list goes back to placements");
    assembly.ui_click(back.center());
    assert!(assembly.ui_text("Quantity").is_none());
    assert_eq!(assembly.project().log_len(), entries);
}

#[test]
fn the_open_parts_list_waits_for_each_new_build_and_follows_source_names() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.reopen_unbuilt();
    assembly.show_side_panels();
    assembly.msg("partslist");
    assert!(assembly
        .ui_text("Waiting for the assembly to build…")
        .is_some());
    assert!(assembly.ui_text("Export CSV").is_none());
    assert!(parts_csv(&mut assembly).is_none());
    assembly.land_builds();
    assert!(assembly.ui_text("1 part in total").is_some());
    let old = std::sync::Arc::downgrade(assembly.view());

    let mut second = instances(&assembly).remove(0);
    let source = second.source;
    second.id = uuid::Uuid::from_u128(42);
    second.number = 2;
    assembly.change_assembly(AssemblyTransaction::AddInstance(second));
    assert!(assembly.ui_text("1 part in total").is_none());
    assert!(assembly
        .ui_text("Waiting for the assembly to build…")
        .is_some());
    assembly.land_builds();
    assert!(assembly.ui_text("2 parts in total").is_some());
    let data = assembly.data();
    assert!(capture_parts_csv(&mut assembly, old, data).is_none());
    let current = std::sync::Arc::downgrade(assembly.view());
    assert!(capture_parts_csv(&mut assembly, current, source).is_none());
    assert!(assembly
        .take_notices()
        .iter()
        .any(|text| text.contains("list changed")));
    let (_, bytes) = parts_csv(&mut assembly).unwrap();
    assert!(bytes.ends_with(b"\"Part 1\",\"In /Untitled 1\",2\r\n"));

    let view = assembly.view();
    let mut changes = project::ChangeBuilder::from(&**view);
    view.open_document(view.owner_of(source).unwrap())
        .unwrap()
        .rename(&mut changes, "Renamed block");
    assembly.apply_elsewhere(changes);
    assembly.land_builds();
    assert!(assembly.ui_text("In /Renamed block").is_some());
    let (stem, bytes) = parts_csv(&mut assembly).unwrap();
    assert_eq!(stem, "Renamed block");
    assert!(bytes.ends_with(b"\"Part 1\",\"In /Renamed block\",2\r\n"));
    assembly.msg("escape");
    assert!(assembly.ui_text("Quantity").is_none());
}

#[test]
fn build_again_replaces_the_error_in_an_open_parts_list_without_a_project_change() {
    use cadara_lib::harness::ShellHarness;
    use model_cache::{PartStep, WalkedStep};
    use modeling_module::inputs::ProjectInputs;
    use storage::building::BuildNote;

    // Leave the same build note as a close during the inline part's Extrude.
    #[derive(Default)]
    struct Last(std::sync::Mutex<Option<WalkedStep>>);
    impl ProjectInputs for Last {
        fn walking(&self, step: WalkedStep) {
            *self.0.lock().unwrap() = Some(step);
        }
    }
    let assembly = assembly_with_a_part_parameter();
    let part = instances(&assembly)[0].source;
    let data = assembly
        .view()
        .open_data_by_id::<modeling_module::ModelingModule>(part)
        .unwrap();
    let last = Last::default();
    let _ = data.persistent.build_with(&last);
    let step = last.0.into_inner().unwrap().unwrap();
    let log = storage::files::serialize_project(assembly.project(), &modules::registry()).unwrap();
    let mut shell = ShellHarness::new();
    BuildNote::new(shell.projects_dir()).close(&[PartStep { part, step }]);
    shell.add_project("Mount", &storage::files::archive_project(&log, []).unwrap());
    shell.resize(1440.0, 900.0);
    shell.msg(&format!("openproject:{}", shell.project_index("Mount")));
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("partslist");
    shell.settle();
    assert!(shell.shows_text("Build again"));
    assert!(shell.shows_text("Back"));
    assert!(!shell.shows_text("Quantity"));
    shell.msg("build:again");
    shell.settle();
    assert!(shell.shows_text("1 part in total"), "{:#?}", shell.texts());
}

#[test]
fn the_parts_list_distinguishes_empty_from_incomplete_and_closes_for_insert() {
    let mut assembly = WorkspaceHarness::assembly();
    assembly.show_side_panels();
    assembly.msg("partslist");
    assert!(assembly.ui_text("No parts placed yet.").is_some());
    assert!(assembly.ui_text("Export CSV").is_none());
    assert!(parts_csv(&mut assembly).is_none());
    assembly.msg("insertsrc:1");
    assert!(assembly.ui_text("No parts placed yet.").is_none());
    assembly.msg("accept");
    assembly.msg("partslist");
    assert!(assembly
        .ui_texts()
        .iter()
        .any(|(line, _)| line.contains("missing or empty parts")));
    assert!(assembly.ui_text("Quantity").is_none());
    assert!(assembly.ui_text("Export CSV").is_none());
    assert!(parts_csv(&mut assembly).is_none());
}

#[test]
fn the_parts_list_csv_preserves_text_and_disarms_formula_prefixes() {
    let mut tab = assembly_with_a_part_parameter();
    let data = instances(&tab)[0].source;
    tab.show_side_panels();
    tab.msg("partslist");
    for (name, encoded) in [
        ("A,\"Bearing\"\tL\r\nFine", "A,\"\"Bearing\"\"\tL\r\nFine"),
        ("Plate - 1", "Plate - 1"),
        ("螺栓-8", "螺栓-8"),
        ("高さ = 20 mm", "高さ = 20 mm"),
        ("٥-6", "٥-6"),
        ("=2+2", "'=2+2"),
        ("+4", "'+4"),
        ("-1", "'-1"),
        ("@sum(1)", "'@sum(1)"),
        ("\tA", "'\tA"),
        ("\r\n=1", "'\r\n=1"),
        (" \u{200b}\u{feff}=2", "' \u{200b}\u{feff}=2"),
        ("\u{2060} ＋2", "'\u{2060} ＋2"),
        ("\u{3164}=2", "'\u{3164}=2"),
        ("=\"x\",=3", "'=\"\"x\"\",=3"),
    ] {
        tab.change_assembly(AssemblyTransaction::RenameInlinePart {
            data,
            name: name.into(),
        });
        let (_, bytes) = parts_csv(&mut tab).unwrap();
        let expected = format!(
            "\u{feff}\"Part\",\"Details\",\"Quantity\"\r\n\"{encoded}\",\"In /Untitled 1\",1\r\n"
        );
        assert_eq!(String::from_utf8(bytes).unwrap(), expected);
    }
    for name in ["A".repeat(32_001), "A\0B".to_owned()] {
        tab.change_assembly(AssemblyTransaction::RenameInlinePart { data, name });
        assert!(parts_csv(&mut tab).is_none());
        assert!(tab
            .take_notices()
            .iter()
            .any(|text| text.contains("Cannot export this list")));
    }
}

#[test]
fn the_parts_list_bounds_shared_area_labels_and_the_union_of_sparse_settings() {
    use modeling_module::expression::Parameter;
    use modeling_module::persistent_data::ModelingTransaction;
    // One long default repeated on 64 other rows, then 65 settings displayed on every row.
    // Each variant overrides at most two parameters.
    for (settings, padding) in [(1, 16_000), (64, 0)] {
        let mut tab = assembly_with_a_part_parameter();
        let mut placed = instances(&tab).remove(0);
        let view = tab.view();
        let assembly = view.open_data_by_id::<AssemblyModule>(tab.data()).unwrap();
        let part = view
            .open_data_by_id::<modeling_module::ModelingModule>(placed.source)
            .unwrap();
        let height = part.persistent.parameters().iter().next().unwrap().id;
        let mut changes = project::ChangeBuilder::from(&assembly);
        for number in 2..=65_u32 {
            placed.id = uuid::Uuid::from_u128(number.into());
            placed.number = number;
            placed.overrides.clear();
            placed.overrides.insert(
                height,
                Expression::new(format!("{} mm", number + 12), Units::default()),
            );
            if number <= settings + 1 {
                let area = Parameter::new(
                    format!("area{number}"),
                    format!("2 mm * 3 mm{}", " ".repeat(padding)),
                );
                placed
                    .overrides
                    .insert(area.id, Expression::new("4 mm * 5 mm", Units::default()));
                part.apply_persistent(ModelingTransaction::SetParameter(area), &mut changes);
            }
            assembly.apply_persistent(
                AssemblyTransaction::AddInstance(placed.clone()),
                &mut changes,
            );
        }
        tab.apply_elsewhere(changes);
        tab.show_side_panels();
        tab.msg("partslist");
        assert!(
            tab.ui_texts()
                .iter()
                .any(|(text, _)| text.contains("bytes of labels")),
            "expected the label limit with {settings} settings"
        );
        assert!(tab.ui_text("Quantity").is_none());
        assert!(tab.ui_text("Export CSV").is_none());
        assert!(parts_csv(&mut tab).is_none());
    }
}

#[test]
fn the_parts_list_limits_distinct_variants_and_reuses_all_rows_when_drawing() {
    let mut tab = assembly_with_a_part_parameter();
    let mut placed = instances(&tab).remove(0);
    let view = tab.view();
    let assembly = view.open_data_by_id::<AssemblyModule>(tab.data()).unwrap();
    let part = view
        .open_data_by_id::<modeling_module::ModelingModule>(placed.source)
        .unwrap();
    let height = part.persistent.parameters().iter().next().unwrap().id;
    let mut changes = project::ChangeBuilder::from(&assembly);
    for number in 2..=257 {
        placed.number = number;
        placed.id = uuid::Uuid::from_u128(number.into());
        placed.overrides.insert(
            height,
            Expression::new(format!("{} mm", number + 12), Units::default()),
        );
        assembly.apply_persistent(
            AssemblyTransaction::AddInstance(placed.clone()),
            &mut changes,
        );
    }
    tab.apply_elsewhere(changes);
    tab.show_side_panels();
    tab.msg("partslist");
    assert!(tab
        .ui_texts()
        .iter()
        .any(|(label, _)| label.contains("256 rows")));
    assert!(tab.ui_text("Quantity").is_none());
    assert!(parts_csv(&mut tab).is_none());
    tab.change_assembly(AssemblyTransaction::RemoveInstance(placed.id));
    let before = tab.build_checks();
    assert!(tab.ui_text("256 parts in total").is_some());
    assert!(
        tab.build_checks() - before <= 4,
        "a frame should reuse the list"
    );
    tab.change_assembly(AssemblyTransaction::RenameInlinePart {
        data: placed.source,
        name: "\"".repeat(2200),
    });
    assert!(parts_csv(&mut tab).is_none());
    assert!(tab
        .take_notices()
        .iter()
        .any(|text| text.contains("Cannot export this list")));
    tab.change_assembly(AssemblyTransaction::RenameInlinePart {
        data: placed.source,
        name: "A".repeat(4096),
    });
    assert!(tab
        .ui_texts()
        .iter()
        .any(|(text, _)| text.contains("bytes of labels")));
    assert!(tab.ui_text("Quantity").is_none());
    assert!(parts_csv(&mut tab).is_none());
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
fn linked_overrides_save_the_shown_size_in_both_id_orders() {
    use modeling_module::expression::{parameter_value, Parameter};
    use modeling_module::persistent_data::ModelingTransaction;
    use modeling_module::ModelingModule;
    use storage::files::{archive_project, serialize_project};

    for id in [1, u128::MAX] {
        let mut assembly = assembly_with_a_part_parameter();
        let source = instances(&assembly)[0].source;
        // Put depth on either side of the fixture's knob_h in the retry order.
        let depth = Parameter {
            id: uuid::Uuid::from_u128(id),
            ..Parameter::new("depth", "knob_h")
        };
        let height = Parameter::new("height", "depth");
        assembly.change_elsewhere::<ModelingModule>(
            source,
            [depth, height].map(ModelingTransaction::SetParameter),
        );
        assembly.msg("partparams:0");
        assembly.msg("override:knob_h=depth");
        assembly.msg("override:depth=height");
        assembly.msg("accept");
        assert!(assembly.has_dialog(), "both formulas still make cycles");
        assembly.msg("override:height=20 mm");
        assembly.msg("accept");
        assert!(!assembly.has_dialog());

        let saved = serialize_project(assembly.project(), &modules::registry()).unwrap();
        let archive = archive_project(&saved, std::iter::empty()).unwrap();
        let reopened = WorkspaceHarness::import(&archive, assembly.data());
        let copy = &instances(&reopened)[0];
        let part = reopened
            .view()
            .open_data_by_id::<ModelingModule>(source)
            .unwrap();
        let configured = part.persistent.overridden(&copy.overrides);
        let size = parameter_value("knob_h", &configured.parameters().scoped(&[])).unwrap();
        assert!((size.value - 20.0).abs() < 1e-9, "{size:?}");
        assert_eq!(copy.overrides.len(), 3);
    }
}

#[test]
fn a_typed_override_applies_once_the_part_has_what_it_reads() {
    use modeling_module::expression::Parameter;
    use modeling_module::persistent_data::ModelingTransaction;

    let mut assembly = assembly_with_a_part_parameter();
    let source = instances(&assembly)[0].source;
    assembly.msg("partparams:0");
    assembly.msg("override:knob_h=depth");
    assembly.msg("accept");
    assert!(assembly.has_dialog(), "the part has no depth yet");
    let depth = Parameter::new("depth", "20 mm");
    assembly.change_elsewhere::<modeling_module::ModelingModule>(
        source,
        [ModelingTransaction::SetParameter(depth)],
    );
    assembly.msg("accept");
    assert!(!assembly.has_dialog());
    let set = &instances(&assembly)[0].overrides;
    let texts: Vec<_> = set.values().map(|set| set.text.as_str()).collect();
    assert_eq!(texts, ["depth"]);
}

#[test]
fn accept_works_when_the_part_no_longer_needs_a_typed_override() {
    use modeling_module::expression::Parameter;
    use modeling_module::persistent_data::ModelingTransaction;
    use modeling_module::ModelingModule;

    let deleted = ModelingTransaction::DeleteParameter {
        name: "knob_h".into(),
        value: Some("10 mm".into()),
        settled: None,
    };
    let same = ModelingTransaction::SetParameter(Parameter::new("knob_h", "17 mm"));
    for change in [deleted, same] {
        let mut assembly = assembly_with_a_part_parameter();
        let source = instances(&assembly)[0].source;
        assembly.msg("partparams:0");
        assembly.msg("override:knob_h=17 mm");
        assembly.change_elsewhere::<ModelingModule>(source, [change]);
        assembly.msg("accept");
        assert!(!assembly.has_dialog());
        // Undoing the change of the part brings the size of this copy back.
        assert_eq!(instances(&assembly)[0].overrides.len(), 1);
    }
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
