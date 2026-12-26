//! Switching the units of a Part keeps its formulas as typed (`docs/specs/design-panel.md`
//! section 9).
//!
//! `tests/data/unit-switch/build.txt` says how the project `Switched` was made, whose units an
//! app switched that rewrote every formula on the way.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use project::DataId;

/// The Part of `Switched` that went to inches, and the one that went back to millimeters.
const TO_INCHES: &str = "5ac78c5d-8b9f-419e-9f49-112b0454c74a";
const AND_BACK: &str = "65703043-8dcd-4fc9-bc2f-5433fd13a7db";

fn switched(data: &str) -> WorkspaceHarness {
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unit-switch/Switched");
    let data: uuid::Uuid = data.parse().unwrap();
    WorkspaceHarness::load(&folder, DataId::from_uuid(data))
}

/// A block of 20 x 10 mm extruded by the text `depth`, with the parameters `parameters`.
fn block(parameters: &[&str], depth: &str) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for parameter in parameters {
        part.msg(&format!("addparam:{parameter}"));
    }
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-10.0, -5.0);
    part.click_sketch(10.0, 5.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{depth}"));
    part.msg("accept");
    part.show_side_panels();
    part.msg("openparams");
    part
}

fn saved(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.clone()
}

/// The volumes of the bodies over the 20 x 10 mm their blocks stand on.
fn heights(part: &WorkspaceHarness) -> Vec<f64> {
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    model
        .bodies
        .iter()
        .map(|body| body.shape.volume() / 200.0)
        .collect()
}

#[track_caller]
fn assert_height(part: &WorkspaceHarness, height: f64) {
    let heights = heights(part);
    assert!(
        heights.iter().all(|h| (h - height).abs() < 1e-6),
        "{heights:?} instead of {height}"
    );
}

#[track_caller]
fn assert_shows(part: &mut WorkspaceHarness, shown: &[&str], not_shown: &[&str]) {
    for text in shown {
        assert!(part.ui_text(text).is_some(), "{text} is not shown");
    }
    for text in not_shown {
        assert!(part.ui_text(text).is_none(), "{text} is shown");
    }
}

/// What the fields of the `step`-th step hold when its dialog opens.
fn fields(part: &mut WorkspaceHarness, step: usize) -> Vec<String> {
    part.msg(&format!("edit:{step}"));
    let texts = part.ui_field_texts();
    part.msg("cancel");
    texts
}

#[test]
fn a_unit_switch_saves_the_unit_alone() {
    let mut part = block(&["width=30", "half=width / 2", "gap=20 mm"], "width + 5");
    let before = saved(&part);

    part.msg("units:in");
    let after = saved(&part);
    assert_ne!(after.units(), before.units());
    assert_eq!(after.parameters(), before.parameters());
    assert_eq!(after.steps(), before.steps());
    assert_height(&part, 35.0);

    part.msg("undo");
    assert_eq!(saved(&part), before);
    part.msg("redo");
    assert_eq!(saved(&part), after);
    part.msg("units:cm");
    part.msg("units:mm");
    assert_eq!(saved(&part), before);
    assert_height(&part, 35.0);
}

#[test]
fn rows_keep_the_unit_their_numbers_are_read_in() {
    let mut part = block(
        &["width=30", "half=width / 2", "gap=20 mm", "thick=2 + 3 mm"],
        "width + half + thick",
    );
    let millimeters = ["30 mm", "width / 2", "= 15 mm", "20 mm"];
    assert_shows(&mut part, &millimeters, &["30 in", "= 30 mm"]);

    for _ in 0..2 {
        part.msg("units:in");
        assert_shows(
            &mut part,
            &[
                "30 mm",
                "= 1.1811 in",
                "(width / 2) mm",
                "= 0.5906 in",
                "20 mm",
                "= 0.7874 in",
                "2 mm + 3 mm",
            ],
            &["30 in", "20 in", "30"],
        );
        part.msg("undo");
        assert_shows(&mut part, &millimeters, &["30 in", "= 1.1811 in"]);
        part.msg("redo");
        assert_shows(&mut part, &["30 mm", "= 1.1811 in"], &["30 in"]);
        part.msg("units:mm");
        assert_shows(&mut part, &millimeters, &["30 in", "= 1.1811 in"]);
    }
}

#[test]
fn a_count_shows_no_unit() {
    let mut part = block(&["n=4"], "n * 5 mm");
    part.msg("units:in");
    assert_shows(&mut part, &["4"], &["4 in", "4 mm"]);
    assert_height(&part, 20.0);
}

#[test]
fn a_formula_typed_in_another_unit_shows_its_units() {
    let mut part = block(&["width=30"], "width + 5");
    assert_eq!(fields(&mut part, 1)[0], "width + 5");
    part.msg("units:in");
    assert_eq!(fields(&mut part, 1)[0], "(width + 5) mm");

    // Typing what the field shows changes nothing.
    let before = saved(&part);
    part.msg("edit:1");
    part.msg("value:(width + 5) mm");
    part.msg("accept");
    assert_eq!(saved(&part), before);

    part.msg("edit:1");
    part.msg("value:(width + 5) mm + 1");
    part.msg("accept");
    assert_height(&part, 60.4);
    part.msg("undo");
    assert_eq!(saved(&part), before);
    part.msg("units:mm");
    assert_eq!(fields(&mut part, 1)[0], "width + 5");
}

#[test]
fn a_text_typed_in_an_open_dialog_keeps_its_value() {
    let mut part = block(&["width=30"], "width");
    part.msg("edit:1");
    part.msg("value:width + 7");
    part.msg("units:in");
    assert_eq!(part.ui_field_texts()[0], "(width + 7) mm");
    part.msg("accept");
    assert_height(&part, 37.0);

    // The field shows the formula the draft holds, also once `width` carries a unit.
    part.msg("edit:1");
    part.msg("value:width + 9");
    part.msg("units:mm");
    assert_eq!(part.ui_field_texts()[0], "(width + 9) in");
    type_row(&mut part, "width", "2 mm", None);
    assert_eq!(part.ui_field_texts()[0], "width + 9 in");
    part.msg("accept");
    assert_height(&part, 230.6);
}

#[test]
fn a_row_opened_and_left_saves_nothing() {
    let mut part = block(&["width=30"], "width");
    part.msg("units:in");
    let before = saved(&part);
    let history = part.history_names();
    part.msg("editparamvalue:width");
    assert!(
        part.ui_field_texts().contains(&"30 mm".to_owned()),
        "{:?}",
        part.ui_field_texts()
    );
    part.msg("paramcommit");
    assert_eq!(saved(&part), before);
    assert_eq!(part.history_names(), history);
}

#[test]
fn a_number_typed_after_the_switch_is_in_the_new_unit() {
    let mut part = block(&["width=30"], "width");
    part.msg("units:in");
    part.msg("editparamvalue:width");
    part.msg("paramexpr:2");
    part.msg("paramcommit");
    assert_height(&part, 50.8);
    assert_shows(&mut part, &["2 in"], &["2 mm", "= 2 in"]);
    part.msg("units:mm");
    assert_shows(&mut part, &["2 in", "= 50.8 mm"], &["2 mm"]);
    assert_height(&part, 50.8);

    let mut part = block(&["angle=30"], "10");
    part.msg("units:in");
    part.msg("addparam:depth=2");
    part.msg("edit:1");
    part.msg("value:depth");
    part.msg("accept");
    assert_height(&part, 50.8);
    part.msg("units:mm");
    assert_shows(&mut part, &["2 in", "= 50.8 mm"], &["2 mm"]);
    assert_eq!(fields(&mut part, 1)[0], "depth in");
    assert_height(&part, 50.8);
}

/// Types `text` into the value of row `name`, which notes `note` meanwhile, and saves it.
#[track_caller]
fn type_row(part: &mut WorkspaceHarness, name: &str, text: &str, note: Option<&str>) {
    part.msg(&format!("editparamvalue:{name}"));
    part.msg(&format!("paramexpr:{text}"));
    match note {
        Some(note) => assert_shows(part, &[note], &[]),
        None => {
            let texts = part.ui_texts();
            assert!(
                texts.iter().all(|(t, _)| !t.contains("lder steps")),
                "{texts:?}"
            );
        }
    }
    part.msg("paramcommit");
}

#[test]
fn a_number_that_may_be_a_count_is_kept_with_a_note() {
    let note = "As a length, older steps read this as 5 mm. Type 5 in for inches.";
    for rewritten in [false, true] {
        let depth = if rewritten {
            "(width * n) mm"
        } else {
            "width * n"
        };
        let mut part = block(&["width=30", "n=4"], depth);
        assert_shows(&mut part, &["30", "4"], &["30 mm", "4 mm"]);
        part.msg("units:in");
        assert_shows(&mut part, &["30", "4"], &["30 mm", "4 mm", "30 in", "4 in"]);
        // Inches after a name fail where the formula writes its own unit.
        let converted = "As a length, older steps read this as 5 mm. Type 127 for 5 in.";
        let note = if rewritten { converted } else { note };
        type_row(&mut part, "n", "5", Some(note));
        assert_height(&part, 150.0);
        assert_shows(&mut part, &["30", "5"], &["5 mm", "5 in"]);
    }

    let mut part = block(&["width=30", "n=4"], "width * n");
    type_row(&mut part, "n", "5", None);
    part.msg("units:in");
    type_row(&mut part, "width", "2 in", None);
    assert_height(&part, 254.0);
    type_row(&mut part, "n", "4", None);
    assert_height(&part, 203.2);
}

#[test]
fn a_length_dividing_another_says_how_it_is_read() {
    let mut part = block(&["width=30", "height=20"], "width / height * 10");
    assert_height(&part, 15.0);
    part.msg("units:in");
    let line = "As a length, older steps read this as 2 mm. Type 2 in for inches.";
    type_row(&mut part, "width", "2", Some(line));
    type_row(&mut part, "width", "2 in", None);
    assert_height(&part, 25.4);
    assert_shows(&mut part, &["20", "read as 20 mm"], &[]);

    let line = "As a length, older steps read this as 1 mm. Type 1 in for inches.";
    type_row(&mut part, "height", "1", Some(line));
    assert_height(&part, 508.0);
    assert_shows(&mut part, &["1", "read as 1 mm"], &["1 mm", "1 in"]);
    type_row(&mut part, "height", "1 in", None);
    assert_height(&part, 20.0);
    assert_shows(&mut part, &["1 in"], &["read as 1 mm"]);
}

#[test]
fn a_number_under_a_written_one_says_the_unit_it_gets() {
    let mut part = block(&["n=4"], "n * 5");
    type_row(&mut part, "n", "4.0", None);
    part.msg("units:in");
    let line = "Stored as 5 in, as older steps take a length here. For a count type 5 mm.";
    type_row(&mut part, "n", "5", Some(line));
    assert_height(&part, 635.0);
    type_row(&mut part, "n", "5 mm", None);
    assert_height(&part, 25.0);

    let mut part = block(&["width=20"], "600 / width");
    part.msg("units:in");
    let line = "As a length, older steps read this as 2 mm. Type 50.8 for 2 in.";
    type_row(&mut part, "width", "2", Some(line));
    assert_height(&part, 300.0);
}

#[test]
fn every_text_without_a_name_is_in_the_new_unit() {
    let mut part = block(&["width=30"], "width");
    part.msg("units:in");
    let line = "Stored as 1/2 in, as older steps take a length here.";
    type_row(&mut part, "width", "1/2", Some(line));
    assert_height(&part, 12.7);
    assert_shows(&mut part, &["1/2 in", "= 0.5 in"], &[]);
    let line = "Stored as (1 + 1) in, as older steps take a length here.";
    type_row(&mut part, "width", "1 + 1", Some(line));
    assert_height(&part, 50.8);
    let line = "Stored as 0.7 in, as older steps take a length here.";
    type_row(&mut part, "width", "0.7", Some(line));
    assert_shows(&mut part, &["0.7 in"], &["= 0.7 in"]);
}

#[test]
fn a_parameter_read_by_another_alone_keeps_its_unit() {
    let mut part = block(&["width=30", "total=width + 3 mm"], "10");
    part.msg("units:in");
    assert_shows(&mut part, &["30 mm", "= 1.1811 in"], &["30 in"]);
    let line = "Stored as 2 in, as older steps take a length here.";
    type_row(&mut part, "width", "2", Some(line));
    assert_shows(
        &mut part,
        &["2 in", "width + 3 mm", "= 2.1181 in"],
        &["2 mm"],
    );
}

#[test]
fn a_formula_typed_into_a_row_says_what_older_steps_read() {
    let mut part = block(&["width=30", "half=width / 2 + 1"], "half");
    part.msg("units:in");
    assert_shows(&mut part, &["(width / 2 + 1) mm", "= 0.6299 in"], &[]);
    let note = "Without a unit older steps read this as 17 mm.";
    type_row(&mut part, "half", "width / 2 + 2", Some(note));
    assert_height(&part, 17.0);
    type_row(&mut part, "half", "(width / 2) mm + 2", None);
    assert_height(&part, 65.8);
}

/// The parameters named `name` of `part`.
fn parameter(part: &WorkspaceHarness, name: &str) -> Parameter {
    let data = saved(part);
    let found = data.parameters().iter().find(|p| p.name == name);
    found.cloned().expect("the part has the parameter")
}

#[test]
fn a_part_whose_formulas_an_older_app_rewrote_builds_and_reads_as_before() {
    for (data, depth, spacing) in [
        (TO_INCHES, "(width + 5) mm", "half mm + gap + 5 mm"),
        (AND_BACK, "(width + 5) mm", "half mm + gap + 5 mm"),
    ] {
        let mut part = switched(data);
        part.show_side_panels();
        part.msg("openparams");
        assert_eq!(heights(&part).len(), 2);
        assert_height(&part, 35.0);
        assert_eq!(fields(&mut part, 1)[0], depth);
        let pattern = fields(&mut part, 2);
        assert!(pattern.contains(&spacing.to_owned()), "{pattern:?}");
        assert!(pattern.contains(&"copies".to_owned()), "{pattern:?}");
        assert_eq!(parameter(&part, "width").expression.text, "30");
    }
}

#[test]
fn a_part_whose_formulas_an_older_app_rewrote_names_the_unit_it_reads() {
    let mut part = switched(TO_INCHES);
    part.show_side_panels();
    part.msg("openparams");
    assert_shows(
        &mut part,
        &["30 mm", "= 1.1811 in", "(width / 2) mm", "= 0.5906 in", "2"],
        &["30 in", "2 in"],
    );

    // `width mm` takes no other unit, so the row stores the millimeters of the typed inches.
    part.msg("editparamvalue:width");
    part.msg("paramexpr:2");
    part.msg("paramcommit");
    assert_height(&part, 55.8);
    assert_shows(&mut part, &["50.8 mm", "= 2 in"], &["2 mm"]);
    part.msg("undo");
    assert_height(&part, 35.0);

    part.msg("units:mm");
    assert_shows(&mut part, &["30 mm", "width / 2", "= 15 mm"], &["30 in"]);
    assert_height(&part, 35.0);
}

#[test]
fn a_placed_part_reads_an_override_in_the_units_of_the_assembly() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unit-switch");
    let mut shell = ShellHarness::with_projects(&folder);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("newassembly");
    shell.settle();
    // The part shows inches, the assembly millimeters.
    shell.workspace_msg("insertsrc:0");
    shell.settle();
    shell.workspace_msg("override:width=40");
    shell.workspace_msg("accept");
    shell.settle_drawn();
    let height = shell.drawn_height().expect("the assembly draws a part");
    assert!((height - 45.0).abs() < 1e-3, "{height}");

    let note = |shell: &mut ShellHarness, note: &str| {
        shell.workspace_msg("partparams:0");
        shell.settle();
        let texts = shell.texts();
        assert!(texts.iter().any(|text| text == note), "{texts:?}");
        shell.workspace_msg("cancel");
        shell.settle();
    };
    note(&mut shell, "In Untitled 1: 30 mm");

    shell.workspace_msg("units:in");
    shell.settle_drawn();
    let height = shell.drawn_height().expect("the assembly draws a part");
    assert!((height - 45.0).abs() < 1e-3, "{height}");
    note(&mut shell, "= 1.5748 in, in Untitled 1: 1.1811 in");

    shell.workspace_msg("partparams:0");
    shell.settle();
    shell.workspace_msg("override:width=2");
    shell.settle();
    let line = "Stored as 50.8, as older steps read this number in mm.";
    let texts = shell.texts();
    assert!(texts.iter().any(|text| text.contains(line)), "{texts:?}");
    shell.workspace_msg("accept");
    shell.settle_drawn();
    let height = shell.drawn_height().expect("the assembly draws a part");
    assert!((height - 55.8).abs() < 1e-3, "{height}");
}

#[test]
fn a_value_box_open_during_a_switch_keeps_its_size() {
    let mut part = block(&[], "10");
    part.msg("units:in");
    part.msg("edit:1");
    part.ui_msg("valuebox");
    assert!(part.ui_field("value-box").is_some(), "the box is open");
    part.msg("units:mm");
    part.ui_key("Enter");
    part.msg("accept");
    let depth = saved(&part).steps()[1].expressions.clone();
    assert!(depth.is_empty(), "{depth:?}");
    let [height] = heights(&part)[..] else {
        panic!("one block");
    };
    assert!((height - 10.0).abs() < 1e-6, "{height}");
}

#[test]
fn fractions_read_in_fields_and_rows() {
    let mut part = block(&["width=1/2 in"], "width + 1 1/2 in");
    assert_height(&part, 50.8);
    assert_shows(&mut part, &["1/2 in", "= 12.7 mm"], &[]);
    part.msg("units:in");
    assert_shows(&mut part, &["1/2 in", "= 0.5 in"], &[]);
    assert_eq!(fields(&mut part, 1)[0], "width + 1 1/2 in");

    // A fraction typed into a step field stores its size alone.
    part.msg("edit:1");
    part.msg("value:1/16\"");
    part.msg("accept");
    assert_height(&part, 1.5875);
    assert_eq!(fields(&mut part, 1)[0], "0.0625");
}
