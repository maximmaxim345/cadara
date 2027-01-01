//! A parameter's name typed where a number waits for typing goes into that number, in a dialog
//! and while a shape is drawn, and the formula stays with what it sized.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

/// A Part with the parameters `width` and `thick`.
fn part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:width=80");
    part.msg("addparam:thick=8");
    part
}

/// [`part()`] with the dialog of a new Datum open, whose Offset takes typing.
fn datum() -> WorkspaceHarness {
    let mut part = part();
    part.msg("add:datum");
    part
}

/// [`part()`] with `tool` holding a first point at the origin of a new sketch.
fn drawing(tool: &str) -> WorkspaceHarness {
    let mut part = part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(&format!("tool:{tool}"));
    part.click_sketch(0.0, 0.0);
    let at = part.sketch_on_screen(30.0, 10.0);
    part.move_to(at);
    part
}

fn line(part: &WorkspaceHarness, start: &str) -> String {
    let dump = part.dump();
    dump.iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no {start} in {dump:#?}"))
        .clone()
}

fn steps(part: &WorkspaceHarness) -> Vec<Step> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().to_vec()
}

/// The formulas of the last step once its dialog accepted.
fn formulas(part: &WorkspaceHarness) -> Vec<String> {
    let steps = steps(part);
    let step = steps.last().expect("the step was accepted");
    step.expressions
        .iter()
        .map(|(_, expression)| expression.text.clone())
        .collect()
}

#[test]
fn a_name_types_into_the_outlined_number_of_a_dialog() {
    for (typed, formula) in [
        ("width-40", "width-40"),
        ("(width-40)/2", "(width-40)/2"),
        ("=width/2", "width/2"),
    ] {
        let mut part = datum();
        part.ui_type(typed);
        part.ui_key("Enter");
        part.ui_key("Enter");
        assert_eq!(formulas(&part), [formula], "typed {typed}");
    }
}

#[test]
fn letters_that_are_shortcuts_elsewhere_type_too() {
    for name in ["size", "height", "usable", "volume", "outer", "flange"] {
        let mut part = part();
        part.msg(&format!("addparam:{name}=12"));
        part.msg("add:datum");
        part.ui_type(name);
        part.ui_key("Enter");
        part.ui_key("Enter");
        assert_eq!(formulas(&part), [name]);
    }
}

#[test]
fn an_f_in_a_name_leaves_the_view_where_it_is() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1400.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.comes_to_rest();
    shell.workspace_msg("addparam:flange=12");
    shell.workspace_msg("add:datum");
    shell.wheel_view(iced::Point::new(700.0, 450.0), 5.0);
    shell.comes_to_rest();
    let before = shell.camera();
    for key in ["f", "l", "a", "n", "g", "e"] {
        shell.ui_key(key);
    }
    shell.comes_to_rest();
    assert_eq!(
        shell.camera(),
        before,
        "a letter of the name moved the view"
    );
    for _ in 0..6 {
        shell.ui_key("Escape");
    }
    shell.ui_key("f");
    shell.comes_to_rest();
    assert_ne!(shell.camera(), before, "F frames once no dialog is open");
}

#[test]
fn a_mirror_without_a_number_leaves_letters_to_the_shortcuts() {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("spattern:mirror");
    let fields = shell.field_count();
    shell.ui_key("s");
    assert_eq!(shell.field_count(), fields + 1, "S opens the tool search");
}

#[test]
fn shift_types_a_capital() {
    let mut part = part();
    part.msg("addparam:Rim=12");
    part.msg("add:datum");
    part.ui_key_with("r", &["shift"]);
    part.ui_type("im");
    part.ui_key("Enter");
    part.ui_key("Enter");
    assert_eq!(formulas(&part), ["Rim"]);
}

#[test]
fn a_name_typed_faster_than_the_field_opens_keeps_every_letter() {
    let mut part = datum();
    part.ui_keys_at_once(&["w", "i", "d", "t", "h", "*", "2"]);
    part.ui_key("Enter");
    part.ui_key("Enter");
    assert_eq!(formulas(&part), ["width*2"]);
}

#[test]
fn escape_puts_the_number_back_and_leaves_no_undo_step() {
    let mut part = datum();
    let before = line(&part, "debug dump numbers:");
    let draft = line(&part, "debug dump draft:");
    part.ui_type("width");
    assert_ne!(line(&part, "debug dump numbers:"), before);
    part.ui_key("Escape");
    assert_eq!(line(&part, "debug dump numbers:"), before);
    assert_eq!(line(&part, "debug dump draft:"), draft);
    let to_close = |part: &mut _| {
        let part: &mut WorkspaceHarness = part;
        (1..6).find(|_| {
            part.ui_key("Escape");
            !part.has_dialog()
        })
    };
    let untyped = to_close(&mut datum());
    assert!(untyped.is_some());
    assert_eq!(to_close(&mut part), untyped);
}

#[test]
fn a_name_types_into_the_number_with_the_ring() {
    let mut part = datum();
    for _ in 0..30 {
        part.ui_key("Tab");
        if part.ui_ring().as_deref() == Some("Offset") {
            break;
        }
    }
    assert_eq!(part.ui_ring().as_deref(), Some("Offset"));
    part.ui_type("thick");
    part.ui_key("Enter");
    part.ui_key("Enter");
    assert_eq!(formulas(&part), ["thick"]);
}

#[test]
fn a_name_types_into_a_number_of_an_assembly_dialog() {
    let mut assembly = common::inserting_a_part_with_a_parameter();
    assembly.msg("addparam:gap=7");
    let position = (assembly.ui_text("Position")).expect("the line that opens the numbers");
    assembly.ui_click(position.center());
    assembly.ui_type("gap*2");
    assembly.ui_key("Enter");
    let instance = line(&assembly, "debug dump instance:");
    assert!(instance.contains("gap*2"), "{instance}");
}

#[test]
fn a_formula_types_into_the_size_of_a_new_part_while_its_position_is_folded() {
    let mut assembly = common::inserting_a_part_with_a_parameter();
    assembly.ui_type("(10+5)*3");
    assembly.ui_key("Enter");
    let instance = line(&assembly, "debug dump instance:");
    assert!(instance.contains("overrides=[\"(10+5)*3\"]"), "{instance}");
}

#[test]
fn a_name_types_into_the_size_of_the_shape_being_drawn() {
    let mut part = drawing("line");
    part.ui_type("thick");
    assert!(line(&part, "debug dump draft:").contains("tool=Line"));
    part.ui_key("Enter");
    part.msg("finish");
    assert_eq!(formulas(&part), ["thick"]);
}

#[test]
fn a_formula_typed_while_drawing_stays_with_each_dimension() {
    let mut part = drawing("rect");
    part.ui_type("0+thick");
    part.ui_key("Tab");
    part.ui_type("width/2");
    part.ui_key("Enter");
    part.msg("finish");
    assert_eq!(formulas(&part), ["0+thick", "width/2"]);
    part.msg("undo");
    part.msg("redo");
    assert_eq!(formulas(&part), ["0+thick", "width/2"]);
}

#[test]
fn a_click_keeps_the_formula_as_enter_does() {
    let mut part = drawing("circle");
    part.ui_type("width");
    part.click_sketch(30.0, 10.0);
    part.msg("finish");
    assert_eq!(formulas(&part), ["width"]);
}

#[test]
fn an_ellipse_keeps_the_formula_of_a_size_typed_before_the_last_click() {
    let mut part = drawing("ellipse");
    part.ui_type("width");
    part.ui_key("Tab");
    part.ui_type("thick*2");
    part.click_sketch(30.0, 0.0);
    part.click_sketch(0.0, 10.0);
    part.msg("finish");
    assert_eq!(formulas(&part), ["width", "thick*2"]);
}

#[test]
fn a_size_given_back_to_the_cursor_or_typed_anew_drops_its_formula() {
    let mut part = drawing("line");
    part.ui_type("thick");
    part.ui_key("Escape");
    part.ui_type("12");
    part.ui_key("Enter");
    part.msg("finish");
    assert_eq!(formulas(&part), Vec::<String>::new());
}

#[test]
fn a_letter_that_begins_no_parameter_arms_its_tool_while_drawing() {
    let mut part = drawing("line");
    part.ui_key("r");
    assert!(
        line(&part, "debug dump draft:").contains("Rectangle"),
        "{}",
        line(&part, "debug dump draft:")
    );
}

#[test]
fn a_letter_arms_its_tool_before_the_first_point() {
    let mut part = part();
    part.msg("addparam:rim=5");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.ui_key("r");
    assert!(line(&part, "debug dump draft:").contains("Rectangle"));
}

#[test]
fn tab_completes_a_name_begun_in_the_size_being_drawn() {
    let mut part = drawing("line");
    part.ui_type("wid");
    part.ui_key("Tab");
    part.ui_key("Enter");
    part.msg("finish");
    assert_eq!(formulas(&part), ["width"]);
}

#[test]
fn a_letter_types_nothing_under_an_open_menu() {
    let mut part = datum();
    let before = line(&part, "debug dump numbers:");
    part.msg("parammenu:width");
    part.ui_key("w");
    assert_eq!(line(&part, "debug dump numbers:"), before);
}

#[test]
fn a_letter_with_the_primary_modifier_stays_a_shortcut() {
    let mut part = datum();
    let before = line(&part, "debug dump numbers:");
    // Cmd is the primary modifier on macOS alone, where Ctrl keeps a letter from typing too.
    let primary: &[&str] = if cfg!(target_os = "macos") {
        &["ctrl", "cmd"]
    } else {
        &["ctrl"]
    };
    for modifier in primary {
        part.ui_key_with("w", &[*modifier]);
        assert_eq!(line(&part, "debug dump numbers:"), before, "{modifier}");
    }
}

/// Keys that come within one frame, as from a macro, still go where they would one by one.
#[test]
fn a_number_typed_with_the_tab_before_it_goes_into_the_next_size() {
    let mut part = drawing("rect");
    part.ui_type("60");
    part.ui_keys_at_once(&["Tab", "3", "0"]);

    let sizes = line(&part, "debug dump drawsize:");
    assert!(sizes.contains("target=1 text=Some(\"30\")"), "{sizes}");
    part.ui_keys_at_once(&["Tab", "7", "5"]);
    let sizes = line(&part, "debug dump drawsize:");
    assert!(sizes.contains("target=0 text=Some(\"75\")"), "{sizes}");
    part.ui_key_with("Tab", &["shift"]);
    part.ui_type("0");
    let sizes = line(&part, "debug dump drawsize:");
    assert!(sizes.contains("target=0"), "it stays on the first: {sizes}");
}

#[test]
fn shift_tab_in_the_first_size_leaves_the_caret_and_the_selection() {
    let primary = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    for (key, modifiers, text) in [("ArrowLeft", vec![], "705"), ("a", vec![primary], "0")] {
        let mut part = drawing("rect");
        part.ui_type("75");
        part.ui_key_with(key, &modifiers);
        part.ui_key_with("Tab", &["shift"]);
        part.ui_type("0");

        let sizes = line(&part, "debug dump drawsize:");
        let typed = format!("target=0 text=Some(\"{text}\")");
        assert!(sizes.contains(&typed), "after {key}: {sizes}");
    }
}
