//! Typing a new row of the Parameters panel through its fields, in both workspaces.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::expression::Parameter;
use modeling_module::ModelingModule;

const NO_VALUE: &str = "Enter a value, like 10 mm.";

/// A Part and an Assembly, each with its Parameters panel on the page and a new row open.
fn new_rows() -> [WorkspaceHarness; 2] {
    [WorkspaceHarness::part(), WorkspaceHarness::assembly()].map(|mut workspace| {
        workspace.show_side_panels();
        let add = workspace
            .ui_text("+ Parameter")
            .expect("the panel offers a new row");
        workspace.ui_click(add.center());
        workspace
    })
}

fn parameters(workspace: &WorkspaceHarness) -> Vec<(String, String)> {
    let view = workspace.view();
    let rows = |own: &[Parameter]| {
        own.iter()
            .map(|p| (p.name.clone(), p.expression.text.clone()))
            .collect()
    };
    view.open_data_by_id::<ModelingModule>(workspace.data())
        .map(|part| rows(part.persistent.parameters()))
        .or_else(|| {
            view.open_data_by_id::<AssemblyModule>(workspace.data())
                .map(|assembly| rows(assembly.persistent.parameters()))
        })
        .expect("the document is open")
}

#[test]
fn enter_in_the_name_moves_on_to_the_value() {
    for mut workspace in new_rows() {
        workspace.ui_type("thickness");
        assert_eq!(
            workspace.ui_text(NO_VALUE),
            None,
            "nothing is wrong while the name is typed"
        );
        workspace.ui_key("Enter");
        assert_eq!(workspace.ui_text(NO_VALUE), None);
        workspace.ui_type("4");
        assert_eq!(workspace.ui_field_texts(), ["thickness", "4"]);
        workspace.ui_key("Enter");
        assert_eq!(
            parameters(&workspace),
            [("thickness".to_owned(), "4".to_owned())]
        );
    }
}

#[test]
fn a_row_without_a_value_says_so_once_saving_is_refused() {
    for mut workspace in new_rows() {
        workspace.ui_type("wall");
        workspace.ui_key("Enter");
        workspace.ui_key("Enter");
        assert!(workspace.ui_text(NO_VALUE).is_some());
        workspace.ui_type("2");
        assert_eq!(workspace.ui_text(NO_VALUE), None);
        workspace.ui_key("Backspace");
        assert_eq!(workspace.ui_text(NO_VALUE), None, "it is being typed again");
    }
}

#[test]
fn a_taken_name_is_refused_on_enter_and_not_while_it_grows() {
    for mut workspace in new_rows() {
        workspace.ui_type("wall");
        workspace.ui_key("Enter");
        workspace.ui_type("2");
        workspace.ui_key("Enter");
        let add = workspace.ui_text("+ Parameter").expect("a new row");
        workspace.ui_click(add.center());
        let taken = "There already is a parameter \u{201c}wall\u{201d}.";
        workspace.ui_type("wall");
        assert_eq!(workspace.ui_text(taken), None);
        workspace.ui_key("Enter");
        assert!(workspace.ui_text(taken).is_some());
        workspace.ui_type("2");
        assert_eq!(
            workspace.ui_field_texts(),
            ["wall2", "Value"],
            "the name keeps the focus"
        );
        assert_eq!(workspace.ui_text(taken), None);
    }
}

#[test]
fn enter_in_the_name_of_an_old_row_saves_its_new_name() {
    for mut workspace in new_rows() {
        workspace.ui_key("Escape");
        workspace.msg("addparam:wall=2");
        workspace.ui_msg("editparam:wall");
        workspace.ui_type("thickness");
        workspace.ui_key("Enter");
        assert_eq!(
            parameters(&workspace),
            [("thickness".to_owned(), "2".to_owned())]
        );
    }
}

#[test]
fn tapping_add_saves_the_previous_row_before_opening_the_next() {
    for mut workspace in new_rows() {
        workspace.ui_type("wall");
        workspace.ui_key("Enter");
        workspace.ui_type("4");
        let add = workspace.ui_text("+ Parameter").expect("a new row");
        workspace.ui_tap(add.center());
        assert_eq!(
            parameters(&workspace),
            [("wall".to_owned(), "4".to_owned())]
        );
        assert_eq!(workspace.ui_field_texts(), ["Name", "Value"]);
    }
}

#[test]
fn tapping_add_leaves_an_unfinished_parameter_in_place_with_its_error() {
    for mut workspace in new_rows() {
        workspace.ui_type("wall");
        let add = workspace.ui_text("+ Parameter").expect("a new row");
        workspace.ui_tap(add.center());
        assert_eq!(workspace.ui_field_texts(), ["wall", "Value"]);
        assert!(workspace.ui_text(NO_VALUE).is_some());
        assert!(parameters(&workspace).is_empty());
    }
}
