//! What an open dialog keeps and writes when someone else deletes or renames what it edits.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::joint::JointChange;
use assembly_module::AssemblyModule;
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Delete, ModelingTransaction, Rename, Step};
use modeling_module::ModelingModule;
use uuid::Uuid;

fn steps(part: &WorkspaceHarness) -> Vec<Step> {
    part.view()
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open")
        .persistent
        .steps()
        .to_vec()
}

fn names(part: &WorkspaceHarness) -> Vec<String> {
    steps(part).into_iter().map(|s| s.name).collect()
}

fn depth(step: &Step) -> f64 {
    modeling_module::number::Number::Depth
        .get(&step.operation)
        .expect("the step has a depth")
}

fn change_part(part: &mut WorkspaceHarness, change: ModelingTransaction) {
    part.change_elsewhere::<ModelingModule>(part.data(), [change]);
}

fn delete_step(part: &mut WorkspaceHarness, step: &Step) {
    change_part(
        part,
        ModelingTransaction::Delete(Delete {
            id: step.id,
            name: step.name.clone(),
        }),
    );
}

fn rename_step(part: &mut WorkspaceHarness, step: &Step, name: &str) {
    change_part(
        part,
        ModelingTransaction::Rename(Rename {
            id: step.id,
            new_name: name.into(),
        }),
    );
}

/// Whether the status block of the open dialog has a line with `text`.
fn says(harness: &WorkspaceHarness, text: &str) -> bool {
    harness
        .dump()
        .iter()
        .any(|line| line.starts_with("debug dump status:") && line.contains(text))
}

/// A box of a 40 x 25 mm rectangle: Sketch 1, Extrude 1 and Datum 1 after them.
fn boxed() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:depth=10");
    part.msg("accept");
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg("accept");
    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    part
}

const STEP_GONE: &str = "was deleted since. Accept adds it again";

#[test]
fn accept_adds_a_step_deleted_elsewhere_again_where_it_was() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");

    delete_step(&mut part, &extrude);

    assert_eq!(names(&part), ["Sketch 1", "Datum 1"]);
    assert!(part.has_dialog(), "the dialog stays open");
    assert!(says(&part, STEP_GONE), "{:#?}", part.dump());
    part.msg("accept");
    assert!(!part.has_dialog());
    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    assert_eq!(steps(&part)[1].id, extrude.id);
    assert!((depth(&steps(&part)[1]) - 30.0).abs() < 1e-9);
}

#[test]
fn cancel_leaves_a_step_deleted_elsewhere_deleted() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");
    delete_step(&mut part, &extrude);

    part.msg("cancel");

    assert!(!part.has_dialog());
    assert_eq!(names(&part), ["Sketch 1", "Datum 1"]);
}

#[test]
fn a_step_that_comes_back_takes_only_the_edits_of_the_dialog() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");
    delete_step(&mut part, &extrude);

    // The deletion undone, and the step renamed.
    let before = Some(steps(&part)[1].id);
    change_part(
        &mut part,
        ModelingTransaction::Create(modeling_module::persistent_data::Create {
            id: extrude.id,
            before,
            name: "Plate".into(),
            operation: extrude.operation,
            part_number: extrude.part_number,
            joins_touching: true,
            folder: None,
        }),
    );

    assert!(!says(&part, STEP_GONE), "{:#?}", part.dump());
    part.msg("accept");
    assert_eq!(names(&part), ["Sketch 1", "Plate", "Datum 1"]);
    assert!((depth(&steps(&part)[1]) - 30.0).abs() < 1e-9);
}

#[test]
fn accept_adds_a_deleted_step_before_the_next_one_left() {
    let mut part = boxed();
    part.msg("add:datum");
    part.msg("plane:yz");
    part.msg("accept");
    let all = steps(&part);
    part.msg("edit:1");
    part.msg("value:depth=30");

    delete_step(&mut part, &all[1]);
    delete_step(&mut part, &all[2]);
    part.msg("accept");

    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 2"]);
}

#[test]
fn a_deleted_step_keeps_its_place_in_a_tab_opened_since() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");
    delete_step(&mut part, &extrude);

    part.reopen();
    part.msg("accept");

    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
}

/// Another window on the box, in which the extrude got the depth 20 and then went.
fn deepened_then_deleted(part: &WorkspaceHarness) -> WorkspaceHarness {
    let mut other = part.another_window();
    other.msg("edit:1");
    other.msg("value:depth=20");
    other.msg("accept");
    other.msg("row:1");
    other.msg("treekey:delete");
    assert_eq!(names(&other), ["Sketch 1", "Datum 1"]);
    other
}

fn assert_new_body_of_20(part: &WorkspaceHarness) {
    assert_eq!(names(part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    let step = &steps(part)[1];
    assert!((depth(step) - 20.0).abs() < 1e-9, "{}", depth(step));
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        panic!("the step is an extrude");
    };
    assert_eq!(
        extrude.mode(),
        modeling_module::operation::extrude::ExtrudeMode::NewBody
    );
}

#[test]
fn accept_keeps_what_a_step_got_elsewhere_before_it_was_deleted() {
    let mut part = boxed();
    part.msg("edit:1");
    part.msg("emode:newbody");
    let other = deepened_then_deleted(&part);

    // The change and the deletion arrive together, as after working offline.
    part.take_in(&other);

    assert!(says(&part, STEP_GONE), "{:#?}", part.dump());
    part.msg("accept");
    assert_new_body_of_20(&part);
}

#[test]
fn a_tab_closed_with_its_dialog_open_puts_a_step_deleted_meanwhile_back_where_it_was() {
    let mut part = boxed();
    let data = part.data();
    part.msg("edit:1");
    part.msg("emode:newbody");
    let other = deepened_then_deleted(&part);

    // Only a tab of another part is open when the deletion arrives.
    let kind = workspace_kit::kinds::Kind::of_workspace::<part_workspace::PartWorkspace>();
    part.create_tab(kind, "/Other");
    part.take_in(&other);
    part.open_tab(data);

    assert!(says(&part, STEP_GONE), "{:#?}", part.dump());
    part.msg("accept");
    assert_new_body_of_20(&part);
}

#[test]
fn accept_keeps_what_this_window_wrote_and_the_deleting_one_never_saw() {
    let mut part = boxed();
    let mut other = part.another_window();
    part.msg("edit:1");
    part.msg("value:depth=20");
    part.msg("accept");
    part.msg("edit:1");
    part.msg("emode:newbody");
    other.msg("row:1");
    other.msg("treekey:delete");

    part.take_in(&other);
    part.msg("accept");

    assert_new_body_of_20(&part);
}

#[test]
fn a_deleted_step_goes_back_with_the_names_it_and_its_parameter_got_in_the_same_join() {
    let mut part = typed_with_width();
    part.msg("accept");
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("emode:newbody");
    let mut other = part.another_window();
    rename_step(&mut other, &extrude, "Plate");
    delete_step(&mut other, &extrude);
    rename_width(&mut other);

    part.take_in(&other);
    part.msg("accept");

    assert_eq!(names(&part), ["Sketch 1", "Plate", "Datum 1"]);
    assert_eq!(depth_text(&part), "breadth*2");
}

/// Takes in what the other window changed on both sides, which then show the same steps.
fn meet(one: &mut WorkspaceHarness, other: &mut WorkspaceHarness) {
    one.take_in(other);
    other.take_in(one);
    assert_eq!(steps(one), steps(other));
}

#[test]
fn accepted_edits_of_a_deleted_step_stay_when_its_deletion_is_undone_unseen() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");
    let mut other = part.another_window();
    other.msg("row:1");
    other.msg("treekey:delete");
    assert_eq!(names(&other), ["Sketch 1", "Datum 1"]);
    part.take_in(&other);

    part.msg("accept");
    other.undo_notice(false);
    assert_eq!(names(&other), ["Sketch 1", "Extrude 1", "Datum 1"]);
    meet(&mut part, &mut other);

    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    assert_eq!(steps(&part)[1].id, extrude.id);
    assert!((depth(&steps(&part)[1]) - 30.0).abs() < 1e-9);
}

#[test]
fn what_was_drawn_in_a_deleted_sketch_stays_when_its_deletion_is_undone_unseen() {
    let mut part = boxed();
    draw_in_first_sketch(&mut part);
    let mut other = part.another_window();
    other.msg("row:0");
    other.msg("treekey:delete");
    other.msg("confirmstep");
    assert_eq!(names(&other), ["Extrude 1", "Datum 1"]);
    part.take_in(&other);

    part.msg("finish");
    other.undo_notice(false);
    meet(&mut part, &mut other);

    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    assert_eq!(circles(&steps(&part)[0]), 1);
}

#[test]
fn two_windows_that_both_accept_a_deleted_step_keep_the_edits_of_both() {
    let mut part = boxed();
    let mut other = part.another_window();
    part.msg("edit:1");
    part.msg("value:depth=30");
    other.msg("edit:1");
    other.msg("emode:newbody");
    let mut third = part.another_window();
    third.msg("row:1");
    third.msg("treekey:delete");
    part.take_in(&third);
    other.take_in(&third);

    part.msg("accept");
    other.msg("accept");
    meet(&mut part, &mut other);

    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    let step = &steps(&part)[1];
    assert!((depth(step) - 30.0).abs() < 1e-9);
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        panic!("the step is an extrude");
    };
    assert_eq!(
        extrude.mode(),
        modeling_module::operation::extrude::ExtrudeMode::NewBody
    );
}

#[test]
fn the_first_dimension_of_a_sketch_deleted_elsewhere_still_scales_it() {
    // The extrude after the sketch builds a body, which only fixes the size of later sketches.
    let mut part = boxed();
    let sketch = steps(&part)[0].clone();
    part.msg("edit:0");

    delete_step(&mut part, &sketch);
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:80");
    part.msg("dimcommit");
    part.msg("finish");

    let ModelingOperation::Sketch(sketch) = &steps(&part)[0].operation else {
        panic!("the step is a sketch");
    };
    let height = sketch
        .points
        .iter()
        .filter_map(|(id, _)| sketch.point_position(*id))
        .map(|at| at.y)
        .fold(0.0, f64::max);
    assert!((height - 50.0).abs() < 1e-6, "{height}");
}

#[test]
fn a_dimensioned_sketch_goes_back_as_it_was_drafted() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:30");
    part.msg("dimcommit");
    part.msg("finish");
    let sketch = steps(&part)[0].clone();
    part.msg("edit:0");
    part.msg("dim:0");
    part.msg("dimval:36");
    part.msg("dimcommit");
    let drafted = draft(&part).expect("the sketch is open").item;

    delete_step(&mut part, &sketch);
    part.msg("finish");

    assert_eq!(steps(&part), [drafted]);
}

fn draft(part: &WorkspaceHarness) -> Option<modeling_module::session_data::Draft> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.session_data.draft.clone()
}

#[test]
fn a_cancelled_dialog_opened_again_puts_its_deleted_step_back_where_it_was() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");
    delete_step(&mut part, &extrude);
    part.msg("cancel");

    part.undo_notice(false);

    assert!(part.has_dialog(), "Undo opens the dialog again");
    assert!(says(&part, STEP_GONE), "{:#?}", part.dump());
    part.msg("accept");
    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    assert!((depth(&steps(&part)[1]) - 30.0).abs() < 1e-9);
}

#[test]
fn a_dialog_opened_again_edits_its_step_once_the_deletion_is_undone() {
    let mut part = boxed();
    part.msg("edit:1");
    part.msg("value:depth=30");
    let mut other = part.another_window();
    other.msg("row:1");
    other.msg("treekey:delete");
    part.take_in(&other);
    part.msg("cancel");
    part.undo_notice(false);
    assert!(says(&part, STEP_GONE), "{:#?}", part.dump());

    other.undo_notice(false);
    part.take_in(&other);

    assert!(!says(&part, STEP_GONE), "{:#?}", part.dump());
    part.msg("accept");
    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    assert!((depth(&steps(&part)[1]) - 30.0).abs() < 1e-9);
}

#[test]
fn accept_keeps_the_name_a_step_got_elsewhere() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("value:depth=30");

    rename_step(&mut part, &extrude, "Plate");
    part.msg("accept");

    assert_eq!(names(&part), ["Sketch 1", "Plate", "Datum 1"]);
    assert!((depth(&steps(&part)[1]) - 30.0).abs() < 1e-9);
}

#[test]
fn accept_of_an_unchanged_dialog_keeps_the_name_a_step_got_elsewhere() {
    let mut part = boxed();
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");

    rename_step(&mut part, &extrude, "Plate");
    part.msg("accept");

    assert_eq!(names(&part), ["Sketch 1", "Plate", "Datum 1"]);
}

/// Opens Sketch 1 and draws a circle in it.
fn draw_in_first_sketch(part: &mut WorkspaceHarness) {
    part.msg("edit:0");
    part.msg("tool:circle");
    part.click_sketch(20.0, 12.0);
    part.click_sketch(24.0, 12.0);
}

fn circles(step: &Step) -> usize {
    match &step.operation {
        ModelingOperation::Sketch(sketch) => sketch
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, SketchEntity::Circle { .. }))
            .count(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

#[test]
fn finish_adds_a_sketch_deleted_elsewhere_again_where_it_was() {
    let mut part = boxed();
    let sketch = steps(&part)[0].clone();
    draw_in_first_sketch(&mut part);

    delete_step(&mut part, &sketch);

    assert!(part
        .ui_text(
            "The step this dialog edited was deleted since. Finish adds it again as a new step."
        )
        .is_some());
    part.msg("finish");
    assert_eq!(names(&part), ["Sketch 1", "Extrude 1", "Datum 1"]);
    assert_eq!(circles(&steps(&part)[0]), 1);
}

#[test]
fn the_sketch_dialog_takes_the_name_its_sketch_got_elsewhere() {
    let mut part = boxed();
    let sketch = steps(&part)[0].clone();
    draw_in_first_sketch(&mut part);

    rename_step(&mut part, &sketch, "Outline");

    assert!(
        part.ui_text("Outline").is_some(),
        "the dialog is titled anew"
    );
    part.msg("finish");
    assert_eq!(names(&part), ["Outline", "Extrude 1", "Datum 1"]);
    assert_eq!(circles(&steps(&part)[0]), 1);
}

fn parameter(name: &str, text: &str) -> Parameter {
    Parameter {
        id: Uuid::new_v4(),
        name: name.into(),
        expression: Expression::new(text, Units::default()),
    }
}

/// The parameters of the part as `name=expression`.
fn parameters(part: &WorkspaceHarness) -> Vec<String> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let parameters = data.persistent.parameters();
    parameters
        .iter()
        .map(|p| format!("{}={}", p.name, p.expression.text))
        .collect()
}

/// A part with the parameter `width` of 10 whose row is being typed.
fn typing_width() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:width=10");
    part.msg("editparam:width");
    part
}

fn rename_width(part: &mut WorkspaceHarness) {
    change_part(
        part,
        ModelingTransaction::RenameParameter {
            from: "width".into(),
            to: "breadth".into(),
        },
    );
}

#[test]
fn a_typed_value_goes_to_the_parameter_renamed_elsewhere() {
    let mut part = typing_width();
    part.msg("paramexpr:25");

    rename_width(&mut part);
    part.msg("paramcommit");

    assert_eq!(parameters(&part), ["breadth=25"]);
}

#[test]
fn a_typed_name_keeps_the_value_a_parameter_got_elsewhere() {
    let mut part = typing_width();
    part.msg("paramname:length");

    change_part(
        &mut part,
        ModelingTransaction::SetParameter(parameter("width", "40")),
    );
    part.msg("paramcommit");

    assert_eq!(parameters(&part), ["length=40"]);
}

fn delete_width(part: &mut WorkspaceHarness) {
    change_part(
        part,
        ModelingTransaction::DeleteParameter {
            name: "width".into(),
            value: Some("10 mm".into()),
            settled: None,
        },
    );
}

/// The box with `width` of 10 and the dialog of its extrude open, the depth typed as twice that.
fn typed_with_width() -> WorkspaceHarness {
    let mut part = boxed();
    part.msg("addparam:width=10");
    part.msg("edit:1");
    part.msg("value:depth=width*2");
    part
}

/// The text the depth of the extrude is typed as.
fn depth_text(part: &WorkspaceHarness) -> String {
    let extrude = &steps(part)[1];
    let [(_, expression)] = &extrude.expressions[..] else {
        panic!("one input is typed: {:?}", extrude.expressions);
    };
    expression.text.clone()
}

#[test]
fn a_step_dialog_reads_a_parameter_renamed_elsewhere_by_its_new_name() {
    let mut part = typed_with_width();

    rename_width(&mut part);
    part.msg("accept");

    assert!(!part.has_dialog(), "{:#?}", part.dump());
    assert_eq!(depth_text(&part), "breadth*2");
}

#[test]
fn sketch_text_height_follows_a_parameter_renamed_elsewhere() {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:width=10");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:text");
    part.wait(600);
    part.click_sketch(12.0, 9.0);
    part.msg("text:A");
    part.msg("value:height=width");

    rename_width(&mut part);
    assert!(part.ui_field_texts().contains(&"breadth".to_owned()));
    part.msg("accept");
    part.msg("finish");
    assert_eq!(steps(&part)[0].expressions[0].1.text, "breadth");
}

#[test]
fn a_step_dialog_holds_the_value_of_a_parameter_deleted_elsewhere() {
    let mut part = typed_with_width();

    delete_width(&mut part);
    part.msg("accept");

    assert!(!part.has_dialog(), "{:#?}", part.dump());
    let extrude = &steps(&part)[1];
    assert!((depth(extrude) - 20.0).abs() < 1e-9);
    assert!(extrude.expressions.is_empty(), "{:?}", extrude.expressions);
}

#[test]
fn a_deleted_step_goes_back_with_the_name_its_parameter_got_since() {
    let mut part = typed_with_width();
    part.msg("accept");
    let extrude = steps(&part)[1].clone();
    part.msg("edit:1");
    part.msg("emode:newbody");

    delete_step(&mut part, &extrude);
    rename_width(&mut part);
    part.msg("accept");

    assert_eq!(depth_text(&part), "breadth*2");
}

#[test]
fn a_dimension_drawn_with_a_parameter_renamed_elsewhere_reads_its_new_name() {
    let mut part = boxed();
    part.msg("addparam:width=10");
    part.msg("edit:0");
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:width*3");
    part.msg("dimcommit");

    rename_width(&mut part);
    part.msg("finish");

    let texts: Vec<String> = steps(&part)[0]
        .expressions
        .iter()
        .map(|(_, e)| e.text.clone())
        .collect();
    assert_eq!(texts, ["breadth*3"]);
}

#[test]
fn a_parameter_that_takes_the_name_another_gave_up_is_read_as_itself() {
    let mut part = typed_with_width();
    part.msg("addparam:length=50");

    let rename = |from: &str, to: &str| ModelingTransaction::RenameParameter {
        from: from.into(),
        to: to.into(),
    };
    part.change_elsewhere::<ModelingModule>(
        part.data(),
        [rename("length", "reach"), rename("width", "length")],
    );
    part.msg("accept");

    assert_eq!(depth_text(&part), "length*2");
}

#[test]
fn parameters_that_swapped_their_names_are_each_read_as_themselves() {
    let mut part = typed_with_width();
    part.msg("addparam:length=50");
    part.msg("value:depth=width*2+length");

    let rename = |from: &str, to: &str| ModelingTransaction::RenameParameter {
        from: from.into(),
        to: to.into(),
    };
    part.change_elsewhere::<ModelingModule>(
        part.data(),
        [
            rename("width", "other"),
            rename("length", "width"),
            rename("other", "length"),
        ],
    );
    part.msg("accept");

    assert_eq!(depth_text(&part), "length*2+width");
    assert!((depth(&steps(&part)[1]) - 70.0).abs() < 1e-9);
}

#[test]
fn a_typed_row_of_a_parameter_deleted_elsewhere_stays_and_adds_it_again() {
    let mut part = typing_width();
    part.msg("paramexpr:25");

    delete_width(&mut part);

    assert_eq!(
        part.notice().as_deref(),
        Some("width was deleted since. Enter adds it again.")
    );
    part.msg("paramcommit");
    assert_eq!(parameters(&part), ["width=25"]);
}

#[test]
fn an_untouched_row_of_a_parameter_deleted_elsewhere_closes() {
    let mut part = typing_width();

    delete_width(&mut part);
    part.msg("paramcommit");

    assert!(parameters(&part).is_empty());
}

/// The two boxes of the recovery fixture joined by a Slider.
fn joined() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("boxselect");
    assembly.ui_drag(
        iced::Point::new(330.0, 90.0),
        iced::Point::new(1270.0, 790.0),
    );
    assembly.msg("joint");
    assembly.msg("jtype:slider");
    assembly.msg("accept");
    assert_eq!(assembly_of(&assembly).joints().len(), 1);
    assembly
}

fn assembly_of(harness: &WorkspaceHarness) -> Assembly {
    let view = harness.view();
    view.open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open")
        .persistent
        .clone()
}

fn change_assembly(assembly: &mut WorkspaceHarness, change: AssemblyTransaction) {
    assembly.change_elsewhere::<AssemblyModule>(assembly.data(), [change]);
}

#[test]
fn accept_adds_a_joint_deleted_elsewhere_again() {
    let mut assembly = joined();
    let joint = assembly_of(&assembly).joints()[0].clone();
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=7");

    change_assembly(&mut assembly, AssemblyTransaction::RemoveJoint(joint.id));

    assert!(assembly.has_dialog(), "the dialog stays open");
    assert!(says(&assembly, STEP_GONE), "{:#?}", assembly.dump());
    assembly.msg("accept");
    assert!(!assembly.has_dialog());
    let joints = assembly_of(&assembly).joints().to_vec();
    assert_eq!(joints.len(), 1);
    assert_eq!(joints[0].id, joint.id);
    assert!((joints[0].offset.iter().sum::<f64>() - 7.0).abs() < 1e-9);
}

#[test]
fn accept_keeps_the_name_a_joint_got_elsewhere() {
    let mut assembly = joined();
    let joint = assembly_of(&assembly).joints()[0].clone();
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=7");

    change_assembly(
        &mut assembly,
        AssemblyTransaction::EditJoint {
            id: joint.id,
            change: JointChange::Rename("Rail".into()),
        },
    );
    assembly.msg("accept");

    let joints = assembly_of(&assembly).joints().to_vec();
    assert_eq!(joints[0].name, "Rail");
    assert!((joints[0].offset.iter().sum::<f64>() - 7.0).abs() < 1e-9);
}

#[test]
fn accept_keeps_what_a_joint_got_elsewhere_before_it_was_deleted() {
    let mut assembly = joined();
    let joint = assembly_of(&assembly).joints()[0].clone();
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=7");
    let mut other = assembly.another_window();
    change_assembly(
        &mut other,
        AssemblyTransaction::EditJoint {
            id: joint.id,
            change: JointChange::Rename("Rail".into()),
        },
    );
    other.msg("deljoint:0");

    assembly.take_in(&other);

    assert!(says(&assembly, STEP_GONE), "{:#?}", assembly.dump());
    assembly.msg("accept");
    let joints = assembly_of(&assembly).joints().to_vec();
    assert_eq!(joints.len(), 1);
    assert_eq!(joints[0].name, "Rail");
    assert!((joints[0].offset.iter().sum::<f64>() - 7.0).abs() < 1e-9);
}

#[test]
fn accept_keeps_what_a_placed_part_got_elsewhere_before_it_was_removed() {
    let mut assembly = joined();
    let moved = assembly_of(&assembly).instances()[1].clone();
    let joint = assembly_of(&assembly).joints()[0].id;
    change_assembly(&mut assembly, AssemblyTransaction::RemoveJoint(joint));
    assembly.msg("move:1");
    assembly.msg("value:x=70");
    let mut other = assembly.another_window();
    change_assembly(
        &mut other,
        AssemblyTransaction::EditInstance {
            id: moved.id,
            change: InstanceChange::Rename("Lid".into()),
        },
    );
    change_assembly(&mut other, AssemblyTransaction::RemoveInstance(moved.id));

    assembly.take_in(&other);
    assembly.msg("accept");

    let instances = assembly_of(&assembly).instances().to_vec();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[1].id, moved.id);
    assert_eq!(instances[1].name, "Lid");
    assert!((instances[1].placement.translation[0] - 70.0).abs() < 1e-9);
}

#[test]
fn accept_adds_a_part_removed_elsewhere_again() {
    let mut assembly = joined();
    let moved = assembly_of(&assembly).instances()[1].clone();
    assembly.msg("partrename:1");
    assembly.msg("renametext:Lid");
    assembly.msg("renamecommit");
    let joint = assembly_of(&assembly).joints()[0].id;
    change_assembly(&mut assembly, AssemblyTransaction::RemoveJoint(joint));
    assembly.msg("move:1");
    assembly.msg("value:x=70");
    assert!(assembly.has_dialog());

    change_assembly(&mut assembly, AssemblyTransaction::RemoveInstance(moved.id));

    assert!(says(&assembly, STEP_GONE), "{:#?}", assembly.dump());
    assembly.msg("accept");
    let instances = assembly_of(&assembly).instances().to_vec();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[1].id, moved.id);
    assert_eq!(instances[1].name, "Lid");
    assert!((instances[1].placement.translation[0] - 70.0).abs() < 1e-9);
}

#[test]
fn accepted_edits_of_a_deleted_joint_stay_when_its_deletion_is_undone_unseen() {
    let mut assembly = joined();
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=7");
    let mut other = assembly.another_window();
    other.msg("deljoint:0");
    assert!(assembly_of(&other).joints().is_empty());
    assembly.take_in(&other);
    assert!(says(&assembly, STEP_GONE), "{:#?}", assembly.dump());

    assembly.msg("accept");
    other.undo_notice(false);
    assembly.take_in(&other);

    let joints = assembly_of(&assembly).joints().to_vec();
    assert_eq!(joints.len(), 1);
    assert!((joints[0].offset.iter().sum::<f64>() - 7.0).abs() < 1e-9);
}

#[test]
fn a_cancelled_joint_dialog_opened_again_edits_the_joint_once_it_is_back() {
    let mut assembly = joined();
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=7");
    let mut other = assembly.another_window();
    other.msg("deljoint:0");
    assembly.take_in(&other);
    assembly.msg("cancel");
    assembly.undo_notice(false);
    assert!(says(&assembly, STEP_GONE), "{:#?}", assembly.dump());

    other.undo_notice(false);
    assembly.take_in(&other);

    assert!(!says(&assembly, STEP_GONE), "{:#?}", assembly.dump());
    assembly.msg("accept");
    let joints = assembly_of(&assembly).joints().to_vec();
    assert_eq!(joints.len(), 1);
    assert!((joints[0].offset.iter().sum::<f64>() - 7.0).abs() < 1e-9);
}

#[test]
fn a_joint_dialog_reads_a_parameter_renamed_elsewhere_by_its_new_name() {
    let mut assembly = joined();
    assembly.msg("addparam:width=10");
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=width*2");

    change_assembly(
        &mut assembly,
        AssemblyTransaction::RenameParameter {
            from: "width".into(),
            to: "breadth".into(),
        },
    );
    assembly.msg("accept");

    assert!(!assembly.has_dialog(), "{:#?}", assembly.dump());
    let joint = assembly_of(&assembly).joints()[0].clone();
    assert!(
        format!("{:?}", joint.expressions).contains("breadth*2"),
        "{:?}",
        joint.expressions
    );
}

/// Adds an inline part with the design of the first placed part.
fn add_inline_part(assembly: &mut WorkspaceHarness) -> project::DataId {
    let host = assembly.data();
    let part = {
        let view = assembly.view();
        let mut cb = project::ChangeBuilder::from(&**view);
        let part = assembly_module::new_inline_part(
            view,
            &mut cb,
            host,
            modeling_module::placement::Placement::default(),
        )
        .expect("the assembly takes a part");
        assembly.apply_elsewhere(cb);
        part
    };
    // An empty part can't be moved, so it takes the design of the first one.
    let design: Vec<ModelingTransaction> = assembly
        .view()
        .open_data_by_id::<ModelingModule>(assembly_of(assembly).instances()[0].source)
        .expect("the first part is a part")
        .persistent
        .steps()
        .iter()
        .map(|step| {
            ModelingTransaction::Create(modeling_module::persistent_data::Create {
                id: step.id,
                before: None,
                name: step.name.clone(),
                operation: step.operation.clone(),
                part_number: step.part_number,
                joins_touching: true,
                folder: None,
            })
        })
        .collect();
    assembly.change_elsewhere::<ModelingModule>(part, design);
    part
}

#[test]
fn a_step_of_an_inline_part_reads_an_assembly_parameter_renamed_elsewhere_by_its_new_name() {
    let mut assembly = joined();
    assembly.msg("addparam:width=10");
    let host = assembly.data();
    let part = add_inline_part(&mut assembly);
    assembly.open_tab(part);
    assembly.msg("edit:1");
    assembly.msg("value:depth=width*2");

    assembly.change_elsewhere::<AssemblyModule>(
        host,
        [AssemblyTransaction::RenameParameter {
            from: "width".into(),
            to: "breadth".into(),
        }],
    );
    assembly.msg("accept");

    assert!(!assembly.has_dialog(), "{:#?}", assembly.dump());
    assert_eq!(depth_text(&assembly), "breadth*2");
}

#[test]
fn a_placement_whose_inline_part_is_gone_too_cannot_be_accepted() {
    let mut assembly = joined();
    let host = assembly.data();
    let before = assembly_of(&assembly).instances().len();
    let part = add_inline_part(&mut assembly);
    assembly.msg(&format!("move:{before}"));
    assembly.msg("value:x=70");
    assert!(assembly.has_dialog());

    let view = assembly.view().clone();
    let mut cb = project::ChangeBuilder::from(&*view);
    assembly_module::delete_inline_part(&view, &mut cb, host, part, None)
        .expect("the part is inline");
    assembly.apply_elsewhere(cb);

    assert!(says(&assembly, STEP_GONE), "{:#?}", assembly.dump());
    assembly.msg("accept");
    assert!(assembly.has_dialog(), "Accept stays off");
    assert_eq!(assembly_of(&assembly).instances().len(), before);
}

#[test]
fn accept_keeps_the_name_a_part_got_elsewhere() {
    let mut assembly = joined();
    let moved = assembly_of(&assembly).instances()[1].clone();
    let joint = assembly_of(&assembly).joints()[0].id;
    change_assembly(&mut assembly, AssemblyTransaction::RemoveJoint(joint));
    assembly.msg("move:1");
    assembly.msg("value:x=70");

    change_assembly(
        &mut assembly,
        AssemblyTransaction::EditInstance {
            id: moved.id,
            change: InstanceChange::Rename("Lid".into()),
        },
    );
    assembly.msg("accept");

    assert_eq!(assembly_of(&assembly).instances()[1].name, "Lid");
}

#[test]
fn a_typed_value_goes_to_the_assembly_parameter_renamed_elsewhere() {
    let mut assembly = joined();
    assembly.msg("addparam:width=10");
    assembly.msg("editparam:width");
    assembly.msg("paramexpr:25");

    change_assembly(
        &mut assembly,
        AssemblyTransaction::RenameParameter {
            from: "width".into(),
            to: "breadth".into(),
        },
    );
    assembly.msg("paramcommit");

    let parameters: Vec<(String, String)> = assembly_of(&assembly)
        .parameters()
        .iter()
        .map(|p| (p.name.clone(), p.expression.text.clone()))
        .collect();
    assert_eq!(parameters, [("breadth".to_string(), "25".to_string())]);
}

#[test]
fn a_step_another_window_deleted_stays_in_the_open_dialog() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.workspace_msg("add:datum");
    first.workspace_msg("plane:xy");
    first.workspace_msg("accept");
    first.msg("save");
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");

    first.workspace_msg("edit:0");
    first.workspace_msg("value:offset=12");
    second.workspace_msg("row:0");
    second.workspace_msg("treekey:delete");
    second.msg("save");
    // An edit of its own makes the first window save, and so meet the other log.
    first.msg("docrename");
    first.msg("docname:Bracket");
    first.msg("doccommit");
    first.msg("save");

    let offsets = |shell: &ShellHarness| -> Vec<f64> {
        let view = shell.project_view().expect("a project is open");
        view.open_data_by_id::<ModelingModule>(shell.tab_data().expect("a tab is open"))
            .expect("the part is open")
            .persistent
            .steps()
            .iter()
            .filter_map(|step| modeling_module::number::Number::Offset.get(&step.operation))
            .collect()
    };
    assert!(
        offsets(&first).is_empty(),
        "the first window took in the deletion"
    );
    assert!(
        first.dump().iter().any(|line| line.contains(STEP_GONE)),
        "{:#?}",
        first.dump()
    );
    first.workspace_msg("accept");
    assert_eq!(offsets(&first), [12.0]);
}

/// Puts a tab of an empty document in place of the one on screen, whose project stays open.
fn close_tab(harness: &mut WorkspaceHarness) {
    let kind = workspace_kit::kinds::Kind::of_workspace::<part_workspace::PartWorkspace>();
    harness.create_tab(kind, "/Other");
}

#[test]
fn a_step_dialog_reads_a_parameter_renamed_while_its_tab_was_closed_by_its_new_name() {
    let mut part = typed_with_width();
    let data = part.data();

    close_tab(&mut part);
    part.change_elsewhere::<ModelingModule>(
        data,
        [ModelingTransaction::RenameParameter {
            from: "width".into(),
            to: "breadth".into(),
        }],
    );
    part.open_tab(data);
    part.msg("accept");

    assert!(!part.has_dialog(), "{:#?}", part.dump());
    assert_eq!(depth_text(&part), "breadth*2");
}

#[test]
fn a_step_dialog_holds_the_value_of_a_parameter_deleted_while_its_tab_was_closed() {
    let mut part = typed_with_width();
    let data = part.data();

    close_tab(&mut part);
    part.change_elsewhere::<ModelingModule>(
        data,
        [ModelingTransaction::DeleteParameter {
            name: "width".into(),
            value: Some("10 mm".into()),
            settled: None,
        }],
    );
    part.open_tab(data);
    part.msg("accept");

    assert!(!part.has_dialog(), "{:#?}", part.dump());
    let extrude = &steps(&part)[1];
    assert!((depth(extrude) - 20.0).abs() < 1e-9);
    assert!(extrude.expressions.is_empty(), "{:?}", extrude.expressions);
}

#[test]
fn a_joint_dialog_reads_a_parameter_renamed_while_its_tab_was_closed_by_its_new_name() {
    let mut assembly = joined();
    let data = assembly.data();
    assembly.msg("addparam:width=10");
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=width*2");

    close_tab(&mut assembly);
    assembly.change_elsewhere::<AssemblyModule>(
        data,
        [AssemblyTransaction::RenameParameter {
            from: "width".into(),
            to: "breadth".into(),
        }],
    );
    assembly.open_tab(data);
    assembly.msg("accept");

    assert!(!assembly.has_dialog(), "{:#?}", assembly.dump());
    let joint = assembly_of(&assembly).joints()[0].clone();
    assert!(
        format!("{:?}", joint.expressions).contains("breadth*2"),
        "{:?}",
        joint.expressions
    );
}

#[test]
fn a_dialog_of_a_closed_tab_reads_a_parameter_another_window_renamed_by_its_new_name() {
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:Personal");
    first.msg("newdoc");
    first.msg("home");
    first.msg("openproject:0");
    first.msg("newdoc");
    first.workspace_msg("addparam:width=10");
    first.workspace_msg("add:datum");
    first.workspace_msg("plane:xy");
    first.workspace_msg("value:offset=width*2");
    let part = first.tab_data().expect("a tab is open");
    first.msg("save");
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    let index = (0..2).find(|index| {
        second.msg(&format!("opendoc:{index}"));
        second.tab_data() == Some(part)
    });
    let index = index.expect("the part is listed");

    // The tab of the other document keeps the project open.
    first.msg("closetab:2");
    second.workspace_msg("editparam:width");
    second.workspace_msg("paramname:breadth");
    second.workspace_msg("paramcommit");
    second.msg("save");
    first.msg("docrename");
    first.msg("docname:Bracket");
    first.msg("doccommit");
    first.msg("save");
    first.msg("home");
    first.msg("openproject:0");
    first.msg(&format!("opendoc:{index}"));
    assert_eq!(first.tab_data(), Some(part));
    first.workspace_msg("accept");

    let view = first.project_view().expect("a project is open");
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .expect("the part is open");
    let datum = data.persistent.steps().last().expect("the datum was added");
    assert_eq!(datum.expressions[0].1.text, "breadth*2");
}
