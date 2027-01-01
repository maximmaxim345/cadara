//! The Flat pattern dialog of a Part: what it shows, saves and writes.
#![cfg(debug_driver)]

use cadara_lib::harness::{Kinds, WorkspaceHarness};
use design_tools::{commands::part_edit::Edit, inspection, part_edit, PlanError};
use modeling_module::{
    operation::sketch::Point2D, persistent_data::ModelingTransaction, topo::name::SubshapeKind,
    ModelingModule,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// What the dialog says of the bracket: legs of 40 and 60 mm outside make flat ones of 36 and
/// 56 mm, and the bend between them takes 90 degrees of 2 + 0.44 * 2 mm.
const SIZE: &str = "96.52 x 30 mm";

/// An angle of 2 mm sheet, 30 mm wide, still sharp.
fn sharp_angle(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(20.0, -30.0), 6.0);
    part.msg("tool:line");
    for [x, y] in [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, -2.0],
        [2.0, -2.0],
        [2.0, -60.0],
        [0.0, -60.0],
        [0.0, 0.0],
    ] {
        part.click_sketch(x, y);
    }
    // Finish and extrude.
    part.msg("suggest:1");
    part.msg("value:30");
    part.msg("accept");
    part.msg("escape");
}

fn round(part: &mut WorkspaceHarness, edge: [f64; 3], radius: &str) {
    part.msg("add:fillet");
    part.click_world(edge);
    part.msg(&format!("value:{radius}"));
    part.msg("accept");
    part.msg("escape");
}

/// The angle bent with 2 mm inside.
fn bracket() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    sharp_angle(&mut part);
    part.msg("fit");
    round(&mut part, [2.0, -2.0, 15.0], "2");
    part.msg("view:back");
    round(&mut part, [0.0, 0.0, 15.0], "4");
    part.msg("view:iso");
    part
}

/// The dumped line that starts with `start`, empty without one.
fn line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_default()
}

fn dump(part: &WorkspaceHarness) -> String {
    line(part, "debug dump flat pattern:")
}

/// Opens the dialog, sets its K factor to `k` and its base to the inner face of the long leg.
fn choose(part: &mut WorkspaceHarness, k: &str) {
    part.msg("flatpattern");
    part.msg(&format!("flatpattern:k:{k}"));
    part.msg("flatpattern:base");
    part.click_world([2.0, -40.0, 15.0]);
}

/// Exports the open dialog's DXF without asking, `None` when it made no file.
fn export(part: &mut WorkspaceHarness) -> Option<String> {
    let path = std::env::temp_dir().join(format!("cadara-{}.dxf", uuid::Uuid::new_v4()));
    part.msg(&format!("flatpattern:dxf:{}", path.display()));
    let text = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    text
}

/// The code and value pairs of the entities in the DXF `text`.
fn groups(text: &str) -> Vec<(String, String)> {
    let mut lines = text.lines();
    let mut groups = Vec::new();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        groups.push((code.trim().to_owned(), value.trim().to_owned()));
    }
    let start = (groups.iter())
        .position(|(code, value)| code == "2" && value == "ENTITIES")
        .unwrap();
    groups.drain(..=start);
    let end = (groups.iter())
        .position(|(code, value)| code == "0" && value == "ENDSEC")
        .unwrap();
    groups.truncate(end);
    groups
}

/// The kind and layer of each entity in the DXF `text`.
fn entities(text: &str) -> Vec<(String, String)> {
    let mut entities: Vec<(String, String)> = Vec::new();
    for (code, value) in &groups(text) {
        match (code.as_str(), value.as_str()) {
            ("0", kind) => entities.push((kind.into(), String::new())),
            ("8", layer) => entities.last_mut().unwrap().1 = layer.into(),
            _ => {}
        }
    }
    entities.sort();
    entities
}

/// The ends of the lines on `layer` of the DXF `text`.
fn corners(text: &str, layer: &str) -> Vec<[f64; 2]> {
    let mut corners = Vec::new();
    let mut on = false;
    let mut x = 0.0;
    for (code, value) in &groups(text) {
        match code.as_str() {
            "8" => on = value == layer,
            "10" | "11" => x = value.parse().unwrap(),
            "20" | "21" if on => corners.push([x, value.parse().unwrap()]),
            _ => {}
        }
    }
    corners
}

fn of(entities: &[(&str, &str)]) -> Vec<(String, String)> {
    (entities.iter())
        .map(|(kind, layer)| ((*kind).into(), (*layer).into()))
        .collect()
}

#[test]
fn a_bent_part_shows_its_size_and_its_bend() {
    let mut part = bracket();
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains(SIZE), "{shown}");
    assert!(shown.contains("thickness=2.000"), "{shown}");
    assert!(shown.contains("90\u{b0}"), "{shown}");
    assert!(shown.contains("radius 2.000"), "{shown}");
    assert!(shown.contains("lines=[]"), "{shown}");
    assert!(part.ui_text("Flat size of Part 1").is_some());
    assert!(part.ui_text(&format!("{SIZE}, 2 mm thick")).is_some());
    assert!(part.ui_text("Inside radius 2 mm").is_some());
    assert!(part.ui_text("Largest flat").is_some());

    part.msg("flatpattern");
    assert!(!part.has_dialog());
}

#[test]
fn the_file_has_the_outline_and_the_bend_lines() {
    let mut part = bracket();
    choose(&mut part, "0.44");
    let shown = dump(&part);
    assert!(shown.contains("base=picked picking=false"), "{shown}");
    assert!(shown.contains(SIZE), "{shown}");
    assert!(
        shown.contains("90\u{b0} up"),
        "seen from inside, the leg comes up: {shown}"
    );
    let cut = ("LINE", "CUT");
    let text = export(&mut part).unwrap();
    assert_eq!(
        entities(&text),
        of(&[("LINE", "BEND_UP"), cut, cut, cut, cut])
    );
    assert!(!part.has_dialog());

    part.msg("flatpattern");
    part.msg("flatpattern:bendlines:off");
    let text = export(&mut part).unwrap();
    assert_eq!(entities(&text), of(&[cut, cut, cut, cut]));
}

#[test]
fn a_hole_drilled_later_is_in_the_flat_sheet() {
    let mut part = bracket();
    part.msg("add:hole");
    part.click_world([20.0, -2.0, 15.0]);
    part.msg("hextent:all");
    part.msg("accept");
    part.msg("escape");
    part.msg("flatpattern");
    assert!(dump(&part).contains(SIZE), "{}", dump(&part));
    let text = export(&mut part).unwrap();
    assert!(entities(&text).contains(&("CIRCLE".into(), "CUT".into())));
}

#[test]
fn accept_saves_the_choices_and_undo_takes_them_back() {
    let mut part = bracket();
    let before = part.history_names().0;
    choose(&mut part, "0.3");
    // 36 + 56 mm and 90 degrees of 2 + 0.3 * 2 mm.
    assert!(dump(&part).contains("96.08 x 30 mm"), "{}", dump(&part));
    part.msg("accept");
    assert!(!part.has_dialog());
    assert_eq!(part.history_names().0.as_deref(), Some("set flat pattern"));

    part.reopen();
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("base=picked"), "{shown}");
    assert!(shown.contains("96.08 x 30 mm"), "{shown}");
    part.msg("accept");
    part.msg("undo");
    assert_eq!(
        part.history_names().0,
        before,
        "accepting what was saved already is no change"
    );
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("base=largest"), "{shown}");
    assert!(shown.contains(SIZE), "{shown}");
}

#[test]
fn export_saves_the_choices() {
    let mut part = bracket();
    choose(&mut part, "0.3");
    assert!(export(&mut part).is_some());
    assert_eq!(part.history_names().0.as_deref(), Some("set flat pattern"));
}

#[test]
fn cancel_and_escape_save_nothing() {
    let mut part = bracket();
    let before = part.history_names();
    choose(&mut part, "0.3");
    part.msg("cancel");
    assert!(!part.has_dialog());
    assert_eq!(part.history_names(), before);

    choose(&mut part, "0.3");
    part.msg("flatpattern:base");
    part.msg("escape");
    assert!(part.has_dialog(), "Esc stops picking first");
    assert!(dump(&part).contains("base=picked picking=false"));
    part.msg("escape");
    assert!(!part.has_dialog());
    assert_eq!(part.history_names(), before);
}

#[test]
fn a_wrong_k_factor_says_what_to_enter_and_makes_no_file() {
    let mut part = bracket();
    let before = part.history_names();
    part.msg("flatpattern");
    for k in ["", "2", "-0.1", "half", "NaN"] {
        part.msg(&format!("flatpattern:k:{k}"));
        let hint = "Enter a K factor from 0 to 1, like 0.44.";
        assert!(part.ui_text(hint).is_some(), "{k:?}");
        assert_eq!(export(&mut part), None, "{k:?}");
        part.msg("accept");
        assert!(part.has_dialog(), "{k:?}");
    }
    assert_eq!(part.history_names(), before);
    part.msg("flatpattern:k:0,44");
    assert!(export(&mut part).is_some());
}

#[test]
fn a_k_factor_above_the_middle_names_the_other_convention() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("flatpattern:k:0.5");
    assert!(dump(&part).contains("lines=[]"), "{}", dump(&part));
    part.msg("flatpattern:k:0.88");
    assert!(dump(&part).contains("DIN 6935"), "{}", dump(&part));
}

#[test]
fn a_sharp_angle_is_refused_with_the_edge_it_is_about() {
    let mut part = WorkspaceHarness::part();
    sharp_angle(&mut part);
    let before = part.history_names();
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("ready=false"), "{shown}");
    assert!(shown.contains("refused lines=[\"error: "), "{shown}");
    assert_eq!(export(&mut part), None);
    part.msg("accept");
    assert!(part.has_dialog());
    assert_eq!(part.history_names(), before);
}

/// A cylinder of 20 mm beside the part.
fn add_cylinder(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(80.0, -30.0), 6.0);
    part.msg("tool:circle");
    part.click_sketch(80.0, -30.0);
    part.click_sketch(90.0, -30.0);
    part.msg("finish");
    part.msg("fit");
    part.click_region([80.0, -30.0, 0.0], Point2D::new(80.0, -30.0));
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("accept");
    part.msg("escape");
    part.msg("fit");
}

#[test]
fn of_several_parts_the_picked_face_names_the_one() {
    let mut part = bracket();
    add_cylinder(&mut part);
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("part=\"none\""), "{shown}");
    assert!(shown.contains("picking=true"), "{shown}");
    let prompt = "Pick a flat face of the part to lay flat.";
    assert!(part.ui_text(prompt).is_some());

    part.take_notices();
    let side = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    part.click_world([80.0 + side, -30.0 - side, 15.0]);
    assert_eq!(
        part.take_notices(),
        ["The base face has to be flat. Pick a flat face."]
    );
    assert!(dump(&part).contains("picking=true"));

    part.click_world([20.0, -2.0, 15.0]);
    let shown = dump(&part);
    assert!(shown.contains("part=\"Part 1\" base=picked"), "{shown}");
    assert!(shown.contains(SIZE), "{shown}");

    // The other part has its own choices.
    part.msg("part:1");
    let shown = dump(&part);
    assert!(shown.contains("part=\"Part 2\" base=largest"), "{shown}");
}

#[test]
fn a_selected_flat_face_is_the_base() {
    let mut part = bracket();
    part.click_world([2.0, -40.0, 15.0]);
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("base=picked picking=false"), "{shown}");
    assert!(shown.contains("90\u{b0} up"), "{shown}");
}

#[test]
fn sizes_are_in_the_unit_of_the_document() {
    let mut part = bracket();
    part.msg("units:in");
    part.msg("flatpattern");
    assert!(
        dump(&part).contains("3.8002 x 1.1811 in"),
        "{}",
        dump(&part)
    );

    let mut sharp = WorkspaceHarness::part();
    sharp_angle(&mut sharp);
    sharp.msg("units:in");
    sharp.msg("flatpattern");
    let shown = dump(&sharp);
    assert!(
        shown.contains("Round it inside by 0.07874 in and outside by 0.15748 in with Fillet."),
        "{shown}"
    );
}

#[test]
fn a_sketch_opened_from_the_dialog_takes_the_clicked_face() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("add:sketch");
    assert_eq!(dump(&part), "");
    assert!(line(&part, "debug dump draft:").contains("sketch=None"));
    part.click_world([2.0, -40.0, 15.0]);
    let draft = line(&part, "debug dump draft:");
    assert!(draft.contains("sketch=Some"), "{draft}");
}

#[test]
fn a_fillet_opened_from_the_dialog_takes_the_clicked_edge() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("add:fillet");
    assert_eq!(dump(&part), "");
    part.click_world([40.0, 0.0, 15.0]);
    let fields = line(&part, "debug dump fields:");
    assert!(fields.contains("1 edge"), "{fields}");
}

#[test]
fn a_step_edited_from_the_dialog_takes_the_clicked_edge() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("edit:3");
    assert_eq!(dump(&part), "");
    let fields = line(&part, "debug dump fields:");
    assert!(fields.contains("1 edge"), "{fields}");
    part.click_world([40.0, 0.0, 15.0]);
    let fields = line(&part, "debug dump fields:");
    assert!(fields.contains("2 edges"), "{fields}");
}

#[test]
fn export_measure_and_section_close_the_dialog() {
    let mut part = bracket();
    for open in ["export", "measure", "section"] {
        part.msg("flatpattern");
        assert!(!dump(&part).is_empty(), "{open}");
        part.msg(open);
        assert_eq!(dump(&part), "", "{open}");
        for _ in 0..3 {
            part.msg("escape");
        }
    }
    part.msg("measure");
    part.msg("flatpattern");
    assert!(!dump(&part).is_empty());
    assert_eq!(line(&part, "debug dump measure"), "");
}

#[test]
fn enter_answers_an_open_question_before_it_accepts() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("flatpattern:k:0.3");
    part.msg("row:0");
    part.ui_key("Delete");
    let question = "Delete Sketch 1? Extrude 1, Fillet 1 and Fillet 2 use it and will show errors.";
    assert!(part.ui_text(question).is_some());
    part.ui_key("Enter");
    assert!(part.ui_text(question).is_none());
    assert!(!dump(&part).is_empty(), "the dialog stays open");
    assert_ne!(part.history_names().0.as_deref(), Some("set flat pattern"));
}

#[test]
fn enter_answers_the_question_about_a_parameter() {
    let mut part = bracket();
    part.ui_msg("addparam:w=2");
    part.msg("edit:2");
    part.msg("value:w");
    part.msg("accept");
    part.msg("escape");
    part.msg("flatpattern");
    part.msg("flatpattern:k:0.3");
    part.msg("delparam:w");
    part.ui_key("Enter");
    assert!(!dump(&part).is_empty(), "the dialog stays open");
    assert_eq!(part.history_names().0.as_deref(), Some("deleting w"));
}

#[test]
fn enter_edits_the_step_of_the_pressed_row_and_accepts_without_one() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("flatpattern:k:0.3");
    part.msg("row:2");
    part.ui_key("Enter");
    let draft = line(&part, "debug dump draft:");
    assert!(draft.contains("Fillet 1"), "{draft}");
    part.msg("cancel");

    part.msg("flatpattern");
    part.msg("flatpattern:k:0.3");
    part.ui_key("Enter");
    assert!(!part.has_dialog());
    assert_eq!(part.history_names().0.as_deref(), Some("set flat pattern"));
}

#[test]
fn the_part_menu_lays_the_part_flat_unless_a_step_is_open() {
    let mut part = bracket();
    add_cylinder(&mut part);
    part.msg("partmenu:0");
    let at = part.ui_text("Flat pattern").unwrap().center();
    part.ui_click(at);
    let shown = dump(&part);
    assert!(shown.contains("part=\"Part 1\""), "{shown}");
    assert!(shown.contains(SIZE), "{shown}");

    part.msg("add:fillet");
    part.msg("partmenu:0");
    assert!(part.ui_text("Close the open dialog first").is_some());
    let at = part.ui_text("Flat pattern").unwrap().center();
    part.ui_click(at);
    assert_eq!(dump(&part), "");
    assert!(line(&part, "debug dump draft:").contains("Fillet"));
}

#[test]
fn a_rolled_back_part_says_that_steps_are_missing() {
    let missing = "Shows the part as rolled back, later steps are missing.";
    let mut part = bracket();
    part.msg("add:hole");
    part.click_world([20.0, -2.0, 15.0]);
    part.msg("hextent:all");
    part.msg("accept");
    part.msg("escape");
    part.msg("rollback:3");
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains(missing), "{shown}");
    assert!(part.ui_text(missing).is_some());
    let text = export(&mut part).unwrap();
    assert!(!entities(&text).contains(&("CIRCLE".into(), "CUT".into())));

    part.msg("rollback:end");
    part.msg("flatpattern");
    assert!(!dump(&part).contains(missing), "{}", dump(&part));
    let text = export(&mut part).unwrap();
    assert!(entities(&text).contains(&("CIRCLE".into(), "CUT".into())));
}

/// Types `text` into the K factor field, over what it holds.
fn type_k(part: &mut WorkspaceHarness, text: &str) {
    // Entering the field selects all of it, a click in it only sets the caret.
    let title = part.ui_text("Flat pattern").unwrap().center();
    part.ui_click(title);
    let at = part.ui_fields()[0].center();
    part.ui_click(at);
    part.ui_type(text);
}

const LAYING: &str = "info: Laying the part flat.";

#[test]
fn a_typed_k_factor_waits_for_a_pause_and_shows_no_older_size() {
    let mut part = bracket();
    part.msg("flatpattern");
    let export = part.ui_text("Export DXF").unwrap();
    type_k(&mut part, "0.3");
    let shown = dump(&part);
    assert!(shown.contains("k=\"0.3\""), "{shown}");
    assert!(shown.contains("ready=false"), "{shown}");
    assert!(shown.contains(LAYING), "{shown}");
    assert!(!shown.contains("size="), "{shown}");
    assert!(part.ui_text("Part").is_some());
    assert!(part.ui_text("Inside radius 2 mm").is_none());
    assert_eq!(part.ui_text("Export DXF"), Some(export), "nothing moves");
    let accept = part.ui_text("Accept");
    assert!(part.view_state().inbox.flat_pattern.is_none());

    std::thread::sleep(std::time::Duration::from_millis(320));
    part.msg("flatpattern:bendlines");
    let shown = dump(&part);
    assert!(shown.contains("96.08 x 30 mm"), "{shown}");
    assert!(shown.contains("lines=[]"), "{shown}");
    assert!(part.ui_text("Inside radius 2 mm").is_some());
    assert_eq!(part.ui_text("Accept"), accept, "the footer stays");
}

#[test]
fn enter_and_leaving_the_field_lay_out_at_once() {
    let mut part = bracket();
    part.msg("flatpattern");
    type_k(&mut part, "0.3");
    part.ui_key("Enter");
    let shown = dump(&part);
    assert!(shown.contains("96.08 x 30 mm"), "{shown}");
    assert!(part.has_dialog(), "the first Enter takes the value");

    type_k(&mut part, "0.4");
    assert!(dump(&part).contains(LAYING), "{}", dump(&part));
    let title = part.ui_text("Flat pattern").unwrap().center();
    part.ui_click(title);
    let shown = dump(&part);
    assert!(shown.contains("96.4 x 30 mm"), "{shown}");
    part.ui_key("Enter");
    assert!(!part.has_dialog());
}

#[test]
fn a_base_face_found_by_its_place_asks_for_a_check() {
    let mut part = bracket();
    choose(&mut part, "0.44");
    part.msg("accept");
    part.msg("escape");
    // Draws the line the face came from anew.
    part.msg("edit:0");
    part.frame_sketch(Point2D::new(20.0, -30.0), 6.0);
    part.click_sketch(2.0, -30.0);
    part.ui_key("Delete");
    part.msg("tool:line");
    part.click_sketch(2.0, -2.0);
    part.click_sketch(2.0, -60.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("escape");
    part.msg("flatpattern");
    let shown = dump(&part);
    let repaired = "warning: The base face was repaired from its ";
    assert!(shown.contains(repaired), "{shown}");
    assert!(shown.contains(SIZE), "{shown}");
    // The command says so too, also when it changes only the K factor.
    let (_, answer) = commanded(&part, json!({"k_factor":0.3}), None).unwrap();
    assert_eq!(answer["warnings"], json!({"base_face_repaired":1}));

    let again = part.ui_text("Pick again").unwrap().center();
    part.ui_click(again);
    assert!(dump(&part).contains("picking=true"), "{}", dump(&part));
    part.click_world([2.0, -40.0, 15.0]);
    // The steps that lost the line as well still warn.
    let picked = r#"lines=["warning: Extrude 1 and Fillet 1 may not be as meant in the file. See the marked steps in Design."]"#;
    assert!(dump(&part).contains(picked), "{}", dump(&part));
}

/// A repair may take the closest face of any part, so the plate beside the bracket has one that
/// lies almost where the base face was.
#[test]
fn a_base_face_found_in_another_part_counts_as_gone() {
    let mut part = bracket();
    choose(&mut part, "0.44");
    part.msg("accept");
    part.msg("escape");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(6.0, -30.0), 6.0);
    part.msg("tool:rect");
    part.click_sketch(5.0, -60.0);
    part.click_sketch(7.0, -2.0);
    // Finish and extrude.
    part.msg("suggest:1");
    part.msg("emode:newbody");
    part.msg("value:30");
    part.msg("accept");
    part.msg("escape");

    part.msg("edit:0");
    part.frame_sketch(Point2D::new(20.0, -30.0), 6.0);
    part.click_sketch(2.0, -30.0);
    part.ui_key("Delete");
    part.msg("tool:line");
    part.click_sketch(2.0, -2.0);
    part.click_sketch(20.0, -30.0);
    part.click_sketch(2.0, -60.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("escape");
    part.msg("part:0");
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("part=\"Part 1\""), "{shown}");
    assert!(
        shown.contains("The base face is no longer in the part."),
        "{shown}"
    );
}

/// Drills a hole of `size` mm through the bracket at `x`, `z` of its short leg.
fn drill(part: &mut WorkspaceHarness, [x, z]: [f64; 2], size: &str) {
    part.msg("add:hole");
    part.click_world([x, -2.0, z]);
    part.msg(&format!("value:diameter={size}"));
    part.msg("hextent:all");
    part.msg("accept");
    part.msg("escape");
}

#[test]
fn doubts_of_a_kind_share_a_line_that_marks_all_of_them() {
    let mut part = bracket();
    drill(&mut part, [5.0, 8.0], "4");
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(
        shown.contains("warning: 1 opening across a bend is up to "),
        "{shown}"
    );
    assert!(
        shown.contains("ready=true"),
        "a doubt stops nothing: {shown}"
    );
    let marks = |part: &WorkspaceHarness| {
        let state = part.view_state();
        state.inbox.flat_pattern.as_ref().unwrap().doubted.len()
    };
    let one = marks(&part);
    assert!(one > 0);
    part.msg("flatpattern");

    drill(&mut part, [5.0, 22.0], "5");
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(
        shown.contains("warning: 2 openings across a bend are up to "),
        "{shown}"
    );
    assert!(!shown.contains("1 opening "), "{shown}");
    assert_eq!(marks(&part), 2 * one);

    part.msg("units:in");
    let shown = dump(&part);
    assert!(shown.contains(" in wider on one side"), "{shown}");
}

#[test]
fn a_pin_past_the_edge_is_said_to_be_left_out() {
    let mut part = bracket();
    // A pin of 1 mm inside the short leg, from its lower rim to 5 mm past the upper one.
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(20.0, -1.0), 40.0);
    part.msg("tool:circle");
    part.click_sketch(20.0, -1.0);
    part.click_sketch(20.5, -1.0);
    part.msg("suggest:1");
    part.msg("value:35");
    part.msg("emode:add");
    part.msg("accept");
    part.msg("escape");
    part.msg("flatpattern");
    let shown = dump(&part);
    let left_out = "lines=[\"warning: Material past the edge is left out.\"]";
    assert!(shown.contains(left_out), "{shown}");
    assert!(shown.contains(SIZE), "{shown}");
}

/// Sinks a flat hole of 8 mm, 1 mm deep, into the short leg.
fn pocket(part: &mut WorkspaceHarness) {
    part.msg("add:hole");
    part.click_world([20.0, -2.0, 15.0]);
    part.msg("value:diameter=8");
    part.msg("hextent:distance");
    part.msg("htip:flat");
    part.msg("value:depth=1");
    part.msg("accept");
    part.msg("escape");
}

#[test]
fn a_share_the_notes_explain_is_told_with_them() {
    let mut part = bracket();
    pocket(&mut part);
    choose(&mut part, "0.44");
    let shown = dump(&part);
    // 50 mm3 of a part of 5752.
    let share = "warning: The flat sheet has 0.87 % more material than the part. The other notes \
                 say why.";
    assert!(shown.contains(share), "{shown}");
}

#[test]
fn material_beyond_what_the_notes_explain_is_still_told() {
    let mut part = bracket();
    // Takes 1.5 mm off the outer edge of the long leg, 34 of 5780 cubic millimeters.
    part.msg("add:chamfer");
    part.click_world([0.0, -60.0, 15.0]);
    part.msg("value:1.5");
    part.msg("accept");
    part.msg("escape");
    choose(&mut part, "0.44");
    let shown = dump(&part);
    let alone =
        "warning: The flat sheet has 0.59 % more material than the part. Check the outline.";
    assert!(shown.contains(alone), "{shown}");
    part.msg("escape");
    part.msg("escape");

    pocket(&mut part);
    choose(&mut part, "0.44");
    let shown = dump(&part);
    let rest = "than the part. The other notes don't explain all of it, check the outline.";
    assert!(shown.contains(rest), "{shown}");
}

#[test]
fn a_line_under_the_pointer_lights_its_place() {
    let mut part = bracket();
    drill(&mut part, [5.0, 8.0], "4");
    part.msg("flatpattern");
    let lit = |part: &WorkspaceHarness| {
        let state = part.view_state();
        state.inbox.flat_pattern.as_ref().unwrap().lit.clone()
    };
    assert_eq!(lit(&part), Vec::<Vec<glam::Vec3>>::new());
    part.msg("flatpattern:hover:0");
    // The middle of the bend lies flat in the plane of the short leg, its edges on the part.
    let bend = lit(&part);
    assert!(bend.len() > 4, "{bend:?}");
    part.msg("flatpattern:unhover");
    assert!(lit(&part).is_empty());
    part.msg("flatpattern:select:0");
    assert_eq!(lit(&part), bend);
    part.msg("flatpattern:hoverline:0");
    let state = part.view_state();
    let lines = state.inbox.flat_pattern.as_ref().unwrap();
    assert_eq!(lines.lit, lines.doubted);
}

#[test]
fn of_several_parts_the_file_holds_the_picked_one() {
    let mut part = bracket();
    add_cylinder(&mut part);
    part.msg("part:0");
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("file=\"Part 1 flat pattern\""), "{shown}");
    let text = export(&mut part).unwrap();
    let mut corners = corners(&text, "CUT");
    corners.sort_by(|a, b| a.partial_cmp(b).unwrap());
    corners.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
    let [low, high] = [corners[0], corners[corners.len() - 1]];
    assert!((high[0] - low[0] - 96.52).abs() < 0.01, "{corners:?}");
    assert!((high[1] - low[1] - 30.0).abs() < 1e-6, "{corners:?}");
    assert_eq!(corners.len(), 4, "{corners:?}");
}

#[test]
fn a_name_with_a_slash_makes_a_file_name_without_one() {
    let mut part = bracket();
    add_cylinder(&mut part);
    part.msg("partrename:0");
    part.msg("renametext:Bracket L/R");
    part.msg("renamecommit");
    part.msg("part:0");
    part.msg("flatpattern");
    let shown = dump(&part);
    assert!(shown.contains("part=\"Bracket L/R\""), "{shown}");
    assert!(
        shown.contains("file=\"Bracket L-R flat pattern\""),
        "{shown}"
    );
}

#[test]
fn bend_lines_stay_off_for_the_session() {
    let mut part = bracket();
    part.msg("flatpattern");
    part.msg("flatpattern:bendlines:off");
    part.msg("cancel");
    part.msg("flatpattern");
    assert!(dump(&part).contains("bendlines=false"), "{}", dump(&part));
}

/// Holds the builds it is given until the test runs them.
#[derive(Default)]
struct Held(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl model_cache::Background for Held {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(build);
    }

    fn landed(&self) {}
}

impl Held {
    fn run(&self) {
        loop {
            let next = self.0.lock().unwrap().pop();
            let Some(build) = next else { break };
            build();
        }
    }
}

#[test]
fn while_the_part_builds_no_older_sheet_is_written() {
    let made = bracket();
    let held = Arc::new(Held::default());
    let kinds = Kinds {
        background: Some(held.clone()),
        ..Kinds::default()
    };
    let folder = std::env::temp_dir().join(format!("cadara-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    made.save(&folder);
    let mut part = WorkspaceHarness::load_with(kinds, &folder, made.data());
    std::fs::remove_dir_all(&folder).unwrap();
    part.msg("suppress:3");
    part.msg("undo");
    part.msg("flatpattern");
    assert!(dump(&part).contains("ready=true"), "{}", dump(&part));

    part.msg("redo");
    let shown = dump(&part);
    assert!(shown.contains("ready=false"), "{shown}");
    assert!(shown.contains("The model is still building."), "{shown}");
    assert!(!shown.contains("size="), "{shown}");
    assert_eq!(export(&mut part), None);
    held.run();
    part.msg("flatpattern:bendlines");
    let shown = dump(&part);
    assert!(
        shown.contains("refused"),
        "without its outer round: {shown}"
    );
    assert_eq!(export(&mut part), None);
}

#[test]
fn an_earlier_state_in_history_opens_no_dialog() {
    let mut part = bracket();
    part.read_only();
    part.take_notices();
    part.msg("flatpattern");
    assert!(!part.has_dialog());
    let refused = "Leave History to edit this document.";
    assert_eq!(part.take_notices(), [refused]);
}

#[test]
fn a_viewer_opens_and_exports_the_flat_pattern_and_writes_nothing() {
    let mut part = bracket();
    part.set_access(project::Access::View);
    let entries = part.project().log_len();
    part.take_notices();
    choose(&mut part, "0.4");
    assert!(dump(&part).contains("base=picked"), "{}", dump(&part));
    assert_eq!(part.take_notices(), [""; 0]);
    let says = "You have view only access to this project. The choices here are not saved.";
    assert!(part.ui_text(says).is_some(), "{:?}", part.ui_texts());

    // Accept has nothing to store them in.
    let accept = part.ui_text("Accept").unwrap().center();
    part.ui_click(accept);
    assert!(part.has_dialog());
    part.ui_key("Enter");
    assert!(part.has_dialog());

    let text = export(&mut part).expect("the file is written");
    assert!(!corners(&text, "CUT").is_empty());
    assert!(!part.has_dialog());
    assert_eq!(part.project().log_len(), entries);

    part.msg("flatpattern");
    assert!(dump(&part).contains("k=\"0.44\""), "{}", dump(&part));
    let cancel = part.ui_text("Cancel").unwrap().center();
    part.ui_click(cancel);
    assert!(!part.has_dialog());
}

#[test]
fn history_opens_no_flat_pattern() {
    let mut part = bracket();
    part.read_only();
    assert!(part.tools().iter().all(|(tool, _)| tool != "Flat pattern"));
    part.msg("flatpattern");
    assert!(!part.has_dialog());
}

/// What the assistant's command writes and answers for the only body, its base face the flat one
/// through `at` when it names one.
fn commanded(
    part: &WorkspaceHarness,
    mut edit: Value,
    at: Option<[f64; 3]>,
) -> Result<(Vec<ModelingTransaction>, Value), PlanError> {
    let view = part.view();
    let document = view.owner_of(part.data()).unwrap();
    edit["action"] = json!("set_flat_pattern");
    edit["body_step"] = json!(part.built().bodies[0].id.step);
    let cache = model_cache::ModelCache::new(modules::kinds());
    let mut keys = BTreeMap::new();
    let planned = if let Some(at) = at {
        let source = inspection::Source::Definition(part.data());
        let opened = inspection::Inspection::open(view, &cache, document, source).unwrap();
        let faces = opened.page(inspection::Kind::Topology(SubshapeKind::Face), 0);
        let key = (faces.unwrap().0.into_iter())
            .find(|key| {
                let middle = opened.geometry(key).unwrap().centroid;
                (0..3).all(|i| (middle[i] - at[i]).abs() < 1e-6)
            })
            .expect("a face has its middle there");
        let id = Uuid::new_v4();
        edit["base"] = json!({"kind":"face","face":{"snapshot":Uuid::new_v4(),
            "document":document,"kind":"face","id":id,"path":[]}});
        keys.insert(id, key);
        let edit: Edit = serde_json::from_value(edit).unwrap();
        part_edit::plan_selected(view, &cache, part.data(), &edit, Uuid::new_v4(), &keys)
    } else {
        let edit: Edit = serde_json::from_value(edit).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        part_edit::plan(data.persistent, &part.built(), &edit, Uuid::new_v4())
    };
    planned.map(|(writes, _, answer)| (writes, answer))
}

/// What the dialog wrote last.
fn saved(part: &WorkspaceHarness) -> Vec<ModelingTransaction> {
    let changes = part.project().history_changes_in(part.data(), false);
    let written = (changes.iter()).filter_map(|change| change.transaction::<ModelingModule>());
    written.map(|(_, written)| written.clone()).collect()
}

#[test]
fn a_command_saves_what_the_dialog_saves_and_tells_the_flat_size() {
    let mut part = bracket();
    let (command, answer) = commanded(&part, json!({"k_factor":0.4}), None).unwrap();
    // 36 and 56 mm and a quarter turn of 2 + 0.4 * 2 mm.
    let length = 92.0 + 2.8 * std::f64::consts::FRAC_PI_2;
    let mut size: Vec<f64> = serde_json::from_value(answer["size_mm"].clone()).unwrap();
    size.sort_by(f64::total_cmp);
    assert!(
        (size[0] - 30.0).abs() < 1e-6 && (size[1] - length).abs() < 1e-6,
        "{size:?}"
    );
    assert_eq!(answer["bend_count"], 1);
    assert_eq!(answer["base"], "largest");
    assert_eq!(answer["warnings"], json!({}));
    assert!((answer["bends"][0]["angle_deg"].as_f64().unwrap() - 90.0).abs() < 1e-6);
    part.msg("flatpattern");
    part.msg("flatpattern:k:0.4");
    part.msg("accept");
    assert_eq!(saved(&part), command);

    // The same choice again changes nothing.
    for same in [json!({"k_factor":0.4}), json!({"base":{"kind":"largest"}})] {
        let refusal = commanded(&part, same, None);
        assert!(
            matches!(refusal, Err(PlanError::Unchanged(_))),
            "{refusal:?}"
        );
    }

    // The inner face of the long leg, which keeps the K factor.
    let (command, answer) = commanded(&part, json!({}), Some([2.0, -32.0, 15.0])).unwrap();
    assert_eq!(answer["base"], "face");
    assert_eq!(answer["warnings"], json!({}));
    assert_eq!(answer["k_factor"], 0.4);
    assert_eq!(answer["bends"][0]["direction"], "up");
    choose(&mut part, "0.4");
    part.msg("accept");
    assert_eq!(saved(&part), command);
}

#[test]
fn a_command_is_refused_with_the_reason_the_dialog_shows() {
    let mut part = WorkspaceHarness::part();
    sharp_angle(&mut part);
    // The last two are what a body without choices has, which still does not lie flat.
    for edit in [
        json!({"k_factor":0.4}),
        json!({"k_factor":0.44}),
        json!({"base":{"kind":"largest"}}),
    ] {
        let refusal = commanded(&part, edit, None);
        assert!(
            matches!(&refusal, Err(PlanError::Design(why)) if why.contains("no bend")),
            "{refusal:?}"
        );
    }
    let part = bracket();
    let refusal = commanded(&part, json!({"k_factor":0.44}), None);
    assert!(refusal.is_err(), "it is laid flat so already: {refusal:?}");
}
