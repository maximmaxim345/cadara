//! The same edit of a Part made in the Part workspace and by a command of an assistant writes the
//! same transactions, or differs only where the test says so.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::{part_edit::Edit, sketch_edit};
use design_tools::{
    part_edit, sketch_edit as sketch_planner, BranchLibrary, LibraryWrite, PlanError,
};
use materials::LibraryChange;
use model_cache::ModelCache;
use modeling_module::expression::Expression;
use modeling_module::persistent_data::{ModelingTransaction as T, PersistentData, Reorder};
use modeling_module::ModelingModule;
use project::Change;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

const NEW: Uuid = Uuid::from_u128(1);

fn data(part: &WorkspaceHarness) -> PersistentData {
    part.view()
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open")
        .persistent
        .clone()
}

fn step(part: &WorkspaceHarness, n: usize) -> Uuid {
    data(part).steps()[n].id
}

fn folder(part: &WorkspaceHarness) -> Uuid {
    data(part).folders()[0].id
}

fn parameter(part: &WorkspaceHarness, name: &str) -> Uuid {
    let data = data(part);
    let found = data.parameters().iter().find(|p| p.name == name);
    found.expect("the part has the parameter").id
}

fn draw_rectangle(part: &mut WorkspaceHarness, x: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(x, 0.0);
    part.click_sketch(x + 40.0, 25.0);
}

fn add_sketch(part: &mut WorkspaceHarness, x: f64) {
    draw_rectangle(part, x);
    part.msg("finish");
}

/// Sketch 1, Extrude 1 of it and Sketch 2 to Sketch 5.
fn part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_sketch(&mut part, 0.0);
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    for n in 1..5 {
        add_sketch(&mut part, 50.0 * f64::from(n));
    }
    part
}

/// [`part`] with Sketch 3 and Sketch 4 in a folder.
fn grouped() -> WorkspaceHarness {
    let mut part = part();
    group(&mut part);
    part.msg("renamecommit");
    part
}

fn group(part: &mut WorkspaceHarness) {
    part.msg("row:3");
    part.msg("rowsto:4");
    part.msg("group");
}

/// Sketch 1 with a width that reads the parameter `wall` of 30 mm, and Extrude 1 of it.
fn parametric() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:wall=30 mm");
    draw_rectangle(&mut part, 0.0);
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:wall");
    part.msg("dimcommit");
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part
}

/// What the one undo step `act` makes writes to the part.
fn made(part: &mut WorkspaceHarness, act: impl FnOnce(&mut WorkspaceHarness)) -> Vec<T> {
    let before = part.project().log().len();
    act(part);
    let saved = part.project().log()[before..]
        .iter()
        .filter(|entry| matches!(entry.payload(), project::LogPayload::Changes(_)))
        .count();
    assert_eq!(saved, 1, "the edit is one undo step");
    let changes = part.project().history_changes_in(part.data(), false);
    let made = changes
        .iter()
        .filter_map(|change| change.transaction::<ModelingModule>())
        .map(|(_, transaction)| transaction.clone())
        .collect::<Vec<_>>();
    assert_eq!(made.len(), changes.len(), "it changes the part alone");
    made
}

/// What the command `edit` writes to the part as it is, a new row or folder with the id `new`.
fn planned(part: &WorkspaceHarness, edit: Value, new: Uuid) -> Result<Vec<T>, PlanError> {
    let edit: Edit = serde_json::from_value(edit).expect("the command is well formed");
    let view = part.view();
    let cache = ModelCache::new(modules::kinds());
    let keys = BTreeMap::new();
    let planned = part_edit::plan_in(view, &cache, part.data(), &edit, new, &keys);
    planned.map(|(writes, _, _)| writes)
}

/// Checks that `act` writes what the command `edit` does, and returns that.
fn same(
    part: &mut WorkspaceHarness,
    edit: Value,
    act: impl FnOnce(&mut WorkspaceHarness),
) -> Vec<T> {
    let command = planned(part, edit, NEW).expect("the command is planned");
    let workspace = made(part, act);
    assert_eq!(workspace, command);
    workspace
}

/// Checks that neither `act` nor the command `edit` changes the part.
fn refused(part: &mut WorkspaceHarness, edit: Value, act: impl FnOnce(&mut WorkspaceHarness)) {
    planned(part, edit, NEW).expect_err("the command is refused");
    let before = data(part);
    act(part);
    assert_eq!(data(part), before);
}

#[test]
fn renaming_a_step() {
    let mut part = part();
    let edit = json!({"action": "rename", "step": step(&part, 1), "name": "Base plate"});
    same(&mut part, edit, |part| {
        part.msg("rename:1");
        part.msg("renametext:Base_plate");
        part.msg("renamecommit");
    });
    // The name it has is no change.
    let edit = json!({"action": "rename", "step": step(&part, 1), "name": "Base plate"});
    refused(&mut part, edit, |part| {
        part.msg("rename:1");
        part.msg("renamecommit");
    });
}

#[test]
fn new_sketches_skip_taken_numbers_after_a_rename_to_the_largest_number() {
    let mut part = part();
    part.msg("rename:3");
    part.msg("renametext:Sketch_4294967295");
    part.msg("renamecommit");
    add_sketch(&mut part, 250.0);
    add_sketch(&mut part, 300.0);
    let data = data(&part);
    let names: Vec<_> = data.steps().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names[3], "Sketch 4294967295");
    assert_eq!(&names[6..], ["Sketch 3", "Sketch 6"]);
}

#[test]
fn naming_a_body() {
    let mut part = part();
    let rename = |name: &'static str| {
        move |part: &mut WorkspaceHarness| {
            part.msg("partrename:0");
            part.msg(&format!("renametext:{name}"));
            part.msg("renamecommit");
        }
    };
    let edit = json!({"action": "rename_body", "body_step": step(&part, 1), "name": "Lid"});
    same(&mut part, edit.clone(), rename("Lid"));
    refused(&mut part, edit, rename("Lid"));
}

#[test]
fn giving_bodies_a_material() {
    let mut part = part();
    // The first use of a material puts it into the library, which only the dialog does.
    part.msg("material");
    part.msg("part:0");
    part.msg("material:PLA");
    let pla = materials::built_in_named("PLA").expect("a built in").id;
    let edit = json!({"action": "set_material", "body_steps": [step(&part, 1)], "material": pla});
    planned(&part, edit.clone(), NEW).expect_err("the project has no material yet");
    part.msg("accept");
    let choose = |name: &str| {
        let name = name.to_owned();
        move |part: &mut WorkspaceHarness| {
            part.msg("material");
            part.msg("part:0");
            part.msg(&format!("material:{name}"));
            part.msg("accept");
        }
    };
    refused(&mut part, edit.clone(), choose("PLA"));
    let none = json!({"action": "remove_material", "body_steps": [step(&part, 1)]});
    same(&mut part, none, choose("none"));
    same(&mut part, edit, choose("PLA"));
}

/// Checks that what the Material dialog does in `act` writes what the command `edit` does, before
/// the dialog gives its bodies the material.
fn same_in_the_library(
    part: &mut WorkspaceHarness,
    edit: Value,
    act: impl FnOnce(&mut WorkspaceHarness),
) -> Uuid {
    let edit: Edit = serde_json::from_value(edit).expect("the command is well formed");
    let library = BranchLibrary::of(part.project());
    let (view, before) = (part.view().clone(), part.project().log().len());
    act(part);
    let entries = part.project().log()[before..].iter();
    let changes = entries.filter_map(|entry| match entry.payload() {
        project::LogPayload::Changes(changes) => Some(changes),
        _ => None,
    });
    let gives = |change: &Change| {
        let write = change.transaction::<ModelingModule>();
        write.is_some_and(|(_, tx)| matches!(tx, T::SetBodyMaterial(set) if set.material.is_some()))
    };
    let dialog: Vec<_> = changes.flatten().filter(|change| !gives(change)).collect();
    // The dialog makes up the ID of a new material.
    let new = dialog
        .iter()
        .find_map(|change| match library.write(change) {
            Some(LibraryWrite::Change(LibraryChange::Add(material))) => Some(material.id),
            _ => None,
        });
    let plan = part_edit::plan_library(&view, library, &edit, new.unwrap_or(NEW));
    let plan = plan.expect("the command is planned");
    let command: Vec<_> = plan.writes.iter().collect();
    assert_eq!(format!("{dialog:?}"), format!("{command:?}"));
    plan.id
}

#[test]
fn changing_the_materials_of_the_project() {
    let mut part = part();
    let open = |part: &mut WorkspaceHarness, messages: &[&str]| {
        part.msg("material");
        part.msg("part:0");
        for message in messages {
            part.msg(message);
        }
        part.msg("accept");
    };
    // The first one also makes the library.
    let add = json!({"action": "add_material", "name": "Frosted glass", "color": "#DDE8EA",
        "roughness": 0.6, "density_kg_m3": 2500});
    let glass = same_in_the_library(&mut part, add, |part| {
        open(
            part,
            &[
                "materialnew",
                "materialname:Frosted_glass",
                "materialcolor:#DDE8EA",
                "value:roughness=0.6",
                "value:density=2.5",
            ],
        );
    });
    let edit = json!({"action": "edit_material", "material": glass, "name": "Opal glass",
        "color": "#F0F0F0", "metalness": 0.1, "roughness": 0.3, "density_kg_m3": 2400});
    same_in_the_library(&mut part, edit, |part| {
        open(
            part,
            &[
                "materialedit",
                "materialname:Opal_glass",
                "materialcolor:#F0F0F0",
                "value:metalness=0.1",
                "value:roughness=0.3",
                "value:density=2.4",
            ],
        );
    });
    let delete = json!({"action": "delete_material", "material": glass});
    same_in_the_library(&mut part, delete, |part| {
        open(part, &["materialdelete:Opal_glass", "confirmdelete"]);
    });
    assert_eq!(data(&part).body_materials()[0].1, None, "the body lost it");
    let brass = materials::built_in_named("Brass").expect("a built in").id;
    let add = json!({"action": "use_material", "material": brass});
    same_in_the_library(&mut part, add, |part| open(part, &["material:Brass"]));
}

#[test]
fn the_workspace_trims_a_typed_name_and_a_command_keeps_it() {
    let mut part = part();
    let edit = json!({"action": "rename", "step": step(&part, 1), "name": " Plate "});
    let named = |writes: &[T]| match writes {
        [T::Rename(rename)] => rename.new_name.clone(),
        _ => panic!("a rename alone: {writes:?}"),
    };
    // The host lets a command through only when it writes the very name that was asked for.
    assert_eq!(named(&planned(&part, edit, NEW).unwrap()), " Plate ");
    let workspace = made(&mut part, |part| {
        part.msg("rename:1");
        part.msg("renametext: Plate ");
        part.msg("renamecommit");
    });
    assert_eq!(named(&workspace), "Plate");
}

#[test]
fn suppressing_a_step_and_building_it_again() {
    let mut part = part();
    for (suppressed, message) in [(true, "suppress:5"), (false, "unsuppress:5")] {
        let edit = json!({
            "action": "suppress", "step": step(&part, 5), "suppressed": suppressed,
        });
        same(&mut part, edit.clone(), |part| part.msg(message));
        refused(&mut part, edit, |part| part.msg(message));
    }
}

#[test]
fn deleting_a_step() {
    let mut part = part();
    let edit = json!({"action": "remove", "step": step(&part, 5)});
    same(&mut part, edit, |part| {
        part.msg("row:5");
        part.msg("treekey:delete");
    });
}

#[test]
fn moving_a_step() {
    let mut part = part();
    let edit = json!({"action": "reorder", "step": step(&part, 5), "before": step(&part, 2)});
    same(&mut part, edit, |part| part.msg("moverow:5:2"));
    let edit = json!({"action": "reorder", "step": step(&part, 2)});
    same(&mut part, edit, |part| part.msg("moverow:2:6"));
}

#[test]
fn moving_a_step_between_two_of_a_folder() {
    let mut part = grouped();
    let edit = json!({"action": "reorder", "step": step(&part, 5), "before": step(&part, 4)});
    let writes = same(&mut part, edit, |part| part.msg("moverow:5:4:f0"));
    let into = folder(&part);
    assert!(matches!(
        writes[..],
        [T::Reorder(Reorder { folder: Some(folder), .. })] if folder == into
    ));
}

#[test]
fn a_step_never_moves_above_one_it_uses() {
    let mut part = part();
    let edit = json!({"action": "reorder", "step": step(&part, 1), "before": step(&part, 0)});
    refused(&mut part, edit, |part| part.msg("moverow:1:0"));
}

#[test]
fn grouping_steps() {
    let mut part = part();
    let (before, built) = (data(&part), part.built());
    let edit = json!({
        "action": "group", "steps": [step(&part, 3), step(&part, 4)], "name": "Folder 1",
    });
    let workspace = made(&mut part, group);
    let new = folder(&part);
    let edit: Edit = serde_json::from_value(edit).unwrap();
    let command = part_edit::plan(&before, &built, &edit, new);
    assert_eq!(workspace, command.expect("the command is planned").0);
}

#[test]
fn the_workspace_fills_the_gaps_of_a_group_and_a_command_names_every_step() {
    let mut part = part();
    let steps = [step(&part, 2), step(&part, 4)];
    let edit = json!({"action": "group", "steps": steps, "name": "Folder 1"});
    planned(&part, edit, NEW).expect_err("a step between them is missing");
    let workspace = made(&mut part, |part| {
        part.msg("row:2");
        part.msg("selectmore:4");
        part.msg("group");
    });
    let held = [2, 3, 4].map(|n| step(&part, n));
    assert!(matches!(&workspace[..], [T::Group { steps, .. }] if *steps == held));
}

#[test]
fn renaming_a_folder_and_removing_it() {
    let mut part = grouped();
    let edit = json!({"action": "rename_folder", "folder": folder(&part), "name": "Feet"});
    same(&mut part, edit, |part| {
        part.msg("rename:f0");
        part.msg("renametext:Feet");
        part.msg("renamecommit");
    });
    let edit = json!({"action": "ungroup", "folder": folder(&part)});
    same(&mut part, edit, |part| part.msg("ungroup:f0"));
}

#[test]
fn a_step_joins_a_folder_and_leaves_it() {
    let mut part = grouped();
    let into = folder(&part);
    // Steps 3 and 4 are in the folder, step 5 comes from below and step 2 from above.
    for (from, message, place) in [(5, "moverow:5:5:f0", 5), (2, "moverow:2:3:f0", 2)] {
        let id = step(&part, from);
        let edit = json!({"action": "join_folder", "step": id, "folder": into});
        same(&mut part, edit.clone(), |part| part.msg(message));
        assert_eq!(data(&part).folder_of(id).map(|f| f.id), Some(into));
        assert_eq!(step(&part, place), id);
        planned(&part, edit, NEW).expect_err("it is in the folder already");
    }
    // The first and the last step stay where they are, one between goes below the folder.
    for (from, message, place) in [
        (3, "moverow:3:6", 5),
        (2, "moverow:2:2", 2),
        (4, "moverow:4:5", 4),
    ] {
        let id = step(&part, from);
        let edit = json!({"action": "leave_folder", "step": id});
        same(&mut part, edit.clone(), |part| part.msg(message));
        assert_eq!(data(&part).folder_of(id), None);
        assert_eq!(step(&part, place), id);
        planned(&part, edit, NEW).expect_err("it is in no folder");
    }
    // Extrude 1 uses Sketch 1, so the sketch goes into no folder below it.
    let edit = json!({"action": "join_folder", "step": step(&part, 0), "folder": into});
    refused(&mut part, edit, |part| part.msg("moverow:0:3:f0"));
}

#[test]
fn moving_a_folder() {
    let mut part = grouped();
    let moved = folder(&part);
    let edit = json!({"action": "move_folder", "folder": moved, "before": step(&part, 2)});
    same(&mut part, edit.clone(), |part| part.msg("moverow:f0:2"));
    // It stands before that step now.
    refused(&mut part, edit, |part| part.msg("moverow:f0:4"));
    let edit = json!({"action": "move_folder", "folder": moved});
    same(&mut part, edit, |part| part.msg("moverow:f0:6"));
    // The folder is Sketch 3 and Sketch 4 at the end, the new one Sketch 2 and Sketch 5 before it.
    part.msg("row:2");
    part.msg("rowsto:3");
    part.msg("group");
    part.msg("renamecommit");
    let edit = json!({"action": "move_folder", "folder": moved, "before": step(&part, 3)});
    let refusal = planned(&part, edit, NEW);
    assert!(
        matches!(&refusal, Err(PlanError::Design(why)) if why.contains("another folder")),
        "{refusal:?}"
    );
}

#[test]
fn adding_a_parameter() {
    let mut part = part();
    let edit = json!({"action": "add_parameter", "name": "wall", "expression": "3 mm"});
    let (before, built) = (data(&part), part.built());
    let workspace = made(&mut part, |part| part.msg("addparam:wall=3 mm"));
    let edit: Edit = serde_json::from_value(edit).unwrap();
    let new = parameter(&part, "wall");
    let command = part_edit::plan(&before, &built, &edit, new);
    assert_eq!(workspace, command.expect("the command is planned").0);
}

#[test]
fn changing_and_renaming_a_parameter() {
    let mut part = parametric();
    let wall = parameter(&part, "wall");
    let edit = json!({"action": "edit_parameter", "parameter": wall, "expression": "35 mm"});
    same(&mut part, edit, |part| {
        part.msg("editparamvalue:wall");
        part.msg("paramexpr:35 mm");
        part.msg("paramcommit");
    });
    let edit = json!({"action": "rename_parameter", "parameter": wall, "name": "width"});
    same(&mut part, edit, |part| {
        part.msg("editparam:wall");
        part.msg("paramname:width");
        part.msg("paramcommit");
    });
}

#[test]
fn deleting_a_parameter_puts_its_value_where_it_was_read() {
    let mut part = parametric();
    part.msg("editparamvalue:wall");
    part.msg("paramexpr:35 mm");
    part.msg("paramcommit");
    let edit = json!({"action": "remove_parameter", "parameter": parameter(&part, "wall")});
    let writes = same(&mut part, edit, |part| {
        part.msg("delparam:wall");
        part.msg("confirmdelparam");
    });
    assert!(
        matches!(
            &writes[..],
            [T::DeleteParameter {
                settled: Some(_),
                ..
            }]
        ),
        "the change stores what the sketch settled on: {writes:?}"
    );
}

#[test]
fn a_parameter_takes_no_name_of_another_one_or_of_a_unit() {
    let mut part = parametric();
    part.msg("addparam:height=5 mm");
    let wall = parameter(&part, "wall");
    for name in ["height", "mm", "2wall"] {
        let edit = json!({"action": "rename_parameter", "parameter": wall, "name": name});
        refused(&mut part, edit, |part| {
            part.msg("editparam:wall");
            part.msg(&format!("paramname:{name}"));
            part.msg("paramcommit");
        });
        part.msg("escape");
        let edit = json!({"action": "add_parameter", "name": name, "expression": "1 mm"});
        refused(&mut part, edit, |part| {
            part.msg(&format!("addparam:{name}=1 mm"));
        });
        part.msg("escape");
    }
}

#[test]
fn typing_a_size_of_a_step() {
    let mut part = parametric();
    let number = |part: &WorkspaceHarness, value: f64| {
        json!({
            "action": "number", "step": step(part, 1), "field": "depth", "unit": "mm",
            "value": value, "replace_expression": true,
        })
    };
    let typed = |text: &'static str| {
        move |part: &mut WorkspaceHarness| {
            part.msg("select:1");
            part.msg(&format!("value:{text}"));
            part.msg("accept");
        }
    };
    let edit = number(&part, 15.0);
    same(&mut part, edit, typed("15"));
    let edit = json!({
        "action": "expression", "step": step(&part, 1), "field": "depth", "unit": "mm",
        "expression": "wall / 2",
    });
    same(&mut part, edit, typed("wall / 2"));
    let edit = number(&part, 12.0);
    same(&mut part, edit, typed("12"));
}

#[test]
fn typing_a_dimension_of_a_sketch() {
    let mut part = parametric();
    let sketch = step(&part, 0);
    let wall = data(&part).steps()[0].expressions[0].0;
    let modeling_module::number::Input::Dimension(constraint) = wall else {
        panic!("the width reads the parameter: {wall:?}");
    };
    let edit = json!({
        "action": "expression", "sketch": sketch, "constraint": constraint,
        "expression": "wall + 5 mm", "unit": "mm",
    });
    let edit: sketch_edit::Edit = serde_json::from_value(edit).unwrap();
    let command = sketch_planner::plan(&data(&part), &part.built(), &edit, NEW)
        .expect("the command is planned")
        .0;
    let workspace = made(&mut part, |part| {
        part.msg("select:0");
        part.msg("dim:0");
        part.msg("dimval:wall + 5 mm");
        part.msg("dimcommit");
        part.msg("accept");
    });
    assert_eq!(workspace, command);
    let typed = Expression::new("wall + 5 mm", data(&part).units());
    assert_eq!(data(&part).steps()[0].expressions, [(wall, typed)]);
}

#[test]
fn creating_a_parameter_from_a_number_field() {
    let mut part = part();
    part.msg("select:1");
    part.msg("value:thick");
    let (before, built) = (data(&part), part.built());
    let workspace = made(&mut part, |part| part.msg("tabkey"));
    let edit = json!({"action": "add_parameter", "name": "thick", "expression": "10 mm"});
    let edit: Edit = serde_json::from_value(edit).unwrap();
    let command = part_edit::plan(&before, &built, &edit, parameter(&part, "thick"));
    assert_eq!(workspace, command.expect("the command is planned").0);
}

/// The width of Sketch 1 was typed in inches, so a plain number needs its unit to stay in mm.
#[test]
fn a_plain_number_gets_the_unit_older_steps_do_not_read() {
    let mut part = WorkspaceHarness::part();
    part.msg("units:in");
    part.msg("addparam:wall=2");
    draw_rectangle(&mut part, 0.0);
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:wall");
    part.msg("dimcommit");
    part.msg("finish");
    part.msg("units:mm");
    let wall = parameter(&part, "wall");
    let edit = json!({"action": "edit_parameter", "parameter": wall, "expression": "35"});
    let reply = |part: &WorkspaceHarness, edit: &Value| {
        let edit: Edit = serde_json::from_value(edit.clone()).unwrap();
        let planned = part_edit::plan(&data(part), &part.built(), &edit, NEW);
        planned.expect("the command is planned").2
    };
    let answer = reply(&part, &edit);
    assert_eq!(answer["stored_expression"], "35 mm");
    assert!(answer["note"].is_string(), "{answer}");
    let writes = same(&mut part, edit, |part| {
        part.msg("editparamvalue:wall");
        part.msg("paramexpr:35");
        part.msg("paramcommit");
    });
    assert!(matches!(&writes[..], [T::SetParameter(set)] if set.expression.text == "35 mm"));
    let edit = json!({"action": "edit_parameter", "parameter": wall, "expression": "36 mm"});
    assert_eq!(
        reply(&part, &edit),
        json!({"object": wall}),
        "nothing to say"
    );
}

#[test]
fn typing_what_is_stored_already_changes_nothing() {
    let mut part = parametric();
    part.msg("select:1");
    part.msg("value:wall / 2");
    part.msg("accept");
    part.msg("addparam:gap=wall * 2");
    let expression = |expression: &str| {
        json!({
            "action": "expression", "step": step(&part, 1), "field": "depth", "unit": "mm",
            "expression": expression,
        })
    };
    let edits = [
        expression("wall / 2"),
        json!({
            "action": "edit_parameter", "parameter": parameter(&part, "gap"),
            "expression": "wall * 2",
        }),
    ];
    let stored = |part: &WorkspaceHarness, edit: &Value| match planned(part, edit.clone(), NEW) {
        Err(PlanError::Unchanged(why)) => assert!(why.contains("stored already"), "{why}"),
        other => panic!("{edit}: {other:?}"),
    };
    for units in ["in", "mm"] {
        part.msg(&format!("units:{units}"));
        for edit in &edits {
            stored(&part, edit);
        }
        let before = data(&part);
        part.msg("select:1");
        part.msg("value:wall / 2");
        part.msg("accept");
        part.msg("editparamvalue:gap");
        part.msg("paramexpr:wall * 3");
        part.msg("paramexpr:wall * 2");
        part.msg("paramcommit");
        assert_eq!(data(&part), before);
    }
    let (sketch, input) = (step(&part, 0), data(&part).steps()[0].expressions[0].0);
    let modeling_module::number::Input::Dimension(constraint) = input else {
        panic!("the width reads the parameter: {input:?}");
    };
    let edit = json!({
        "action": "expression", "sketch": sketch, "constraint": constraint,
        "expression": "wall", "unit": "mm",
    });
    let edit: sketch_edit::Edit = serde_json::from_value(edit).unwrap();
    let planned = sketch_planner::plan(&data(&part), &part.built(), &edit, NEW);
    assert!(
        matches!(planned, Err(PlanError::Unchanged(_))),
        "{planned:?}"
    );
}

#[test]
fn changing_the_units() {
    let mut part = part();
    let edit = json!({"action": "set_units", "length": "in", "angle": "deg"});
    same(&mut part, edit, |part| part.msg("units:in"));
    let edit = json!({"action": "set_units", "length": "in", "angle": "rad"});
    same(&mut part, edit, |part| part.msg("units:rad"));
    let edit = json!({"action": "set_units", "length": "in", "angle": "rad"});
    let refusal = planned(&part, edit, NEW);
    assert!(
        matches!(refusal, Err(PlanError::Unchanged(_))),
        "{refusal:?}"
    );
}

/// Checks that the Datum dialog makes with `messages` what the command `edit` does.
fn same_datum(part: &mut WorkspaceHarness, mut edit: Value, messages: &[&str]) {
    let (before, built) = (data(part), part.built());
    let workspace = made(part, |part| {
        part.msg("add:datum");
        for message in messages {
            part.msg(message);
        }
        part.msg("accept");
    });
    let [T::Create(created)] = &workspace[..] else {
        panic!("one new step: {workspace:?}");
    };
    edit["action"] = json!("datum");
    edit["name"] = json!(created.name);
    let edit: Edit = serde_json::from_value(edit).expect("the command is well formed");
    let command = part_edit::plan(&before, &built, &edit, created.id);
    assert_eq!(workspace, command.expect("the command is planned").0);
}

#[test]
fn making_datum_planes_axes_and_points() {
    let mut part = part();
    let plane = |plane: &str| json!({"kind": "plane", "plane": plane});
    let axis = |axis: &str| json!({"kind": "axis", "axis": axis});
    let edit = json!({"kind": "offset_plane", "inputs": [plane("xz")], "offset_mm": 12});
    same_datum(&mut part, edit, &["plane:xz", "value:12"]);
    let offset = step(&part, 6);
    let edit = json!({
        "kind": "angle_plane", "inputs": [plane("xy"), axis("x")], "angle_deg": 30,
    });
    same_datum(
        &mut part,
        edit,
        &["dtype:angle", "plane:xy", "axis:x", "value:angle=30"],
    );
    let edit = json!({"kind": "midway_plane", "inputs": [plane("xy"), plane("yz")]});
    same_datum(&mut part, edit, &["dtype:midway", "plane:xy", "plane2:yz"]);
    let edit = json!({"kind": "planes_axis", "inputs": [plane("xy"), plane("xz")]});
    same_datum(
        &mut part,
        edit,
        &["dgroup:axis", "dtype:axisplanes", "plane:xy", "plane2:xz"],
    );
    let edit = json!({"kind": "line_axis", "inputs": [axis("y")]});
    same_datum(&mut part, edit, &["dgroup:axis", "dtype:axis", "axis:y"]);
    let edit = json!({"kind": "lines_point", "inputs": [axis("x"), axis("y")]});
    same_datum(
        &mut part,
        edit,
        &["dgroup:point", "dtype:pointlines", "axis:x", "axis2:y"],
    );
    let edit = json!({"kind": "line_and_plane_point", "inputs": [axis("z"), plane("xy")]});
    same_datum(
        &mut part,
        edit,
        &["dgroup:point", "dtype:pointplane", "axis:z", "plane:xy"],
    );

    // A plane is no point, and a step after the datum is none of its inputs.
    let edit = json!({
        "action": "datum", "name": "Corner", "kind": "point",
        "inputs": [{"kind": "datum", "step": offset}],
    });
    let refusal = planned(&part, edit, NEW);
    assert!(matches!(refusal, Err(PlanError::Design(_))), "{refusal:?}");
    let angled = step(&part, 7);
    let edit = json!({
        "action": "edit_datum", "step": offset, "kind": "offset_plane",
        "inputs": [{"kind": "datum", "step": angled}],
    });
    let refusal = planned(&part, edit, NEW);
    assert!(matches!(refusal, Err(PlanError::Design(_))), "{refusal:?}");
}

#[test]
fn changing_what_a_datum_is_made_from() {
    let mut part = part();
    for message in ["add:datum", "plane:xy", "value:12", "accept"] {
        part.msg(message);
    }
    let datum = step(&part, 6);
    let row = "edit:6";
    let edit = json!({
        "action": "edit_datum", "step": datum, "kind": "offset_plane",
        "inputs": [{"kind": "plane", "plane": "yz"}],
    });
    // The offset it has stays, which the command leaves out.
    same(&mut part, edit.clone(), |part| {
        part.msg(row);
        part.msg("plane:yz");
        part.msg("accept");
    });
    let refusal = planned(&part, edit, NEW);
    assert!(
        matches!(refusal, Err(PlanError::Unchanged(_))),
        "{refusal:?}"
    );

    let turned = json!({
        "action": "edit_datum", "step": datum, "kind": "angle_plane", "angle_deg": 20,
        "inputs": [{"kind": "plane", "plane": "xy"}, {"kind": "axis", "axis": "y"}],
    });
    same(&mut part, turned.clone(), |part| {
        part.msg(row);
        part.msg("dtype:angle");
        part.msg("plane:xy");
        part.msg("axis:y");
        part.msg("value:angle=20");
        part.msg("accept");
    });
    let mut without = turned;
    without["kind"] = json!("tangent_plane");
    without.as_object_mut().unwrap().remove("angle_deg");
    let edit: Edit = serde_json::from_value(without).expect("the command is well formed");
    assert!(!edit.valid(), "a plane is no cylinder");
}
