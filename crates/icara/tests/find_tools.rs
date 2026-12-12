use icara::icon::Icon;
use icara::toolbar::{Tool, ToolGroup};

#[test]
fn a_name_starting_with_the_text_comes_before_a_later_word_then_the_inside_of_a_word() {
    let tool = |label: &str| Tool::new(Icon::Check, label, false, Some(()));
    let groups = [
        ToolGroup::new("Draw", vec![tool("Spline"), tool("Center line")]),
        ToolGroup::new("Modify", vec![tool("Offset"), tool("Line")]),
    ];
    let found: Vec<_> = icara::find_tools(&groups, "LIN")
        .into_iter()
        .map(|tool| tool.label)
        .collect();
    assert_eq!(found, ["Line", "Center line", "Spline"]);
}

#[test]
fn a_tool_with_variants_is_found_by_each_variant_and_its_armed_variant_disarms_it() {
    let variants = vec![
        icara::menu_item("Corner rectangle", Some("corner")).checked(true),
        icara::menu_item("Center rectangle", Some("center")).checked(false),
    ];
    let rect = Tool::new(Icon::Check, "Rect", true, Some("disarm")).variants(variants);
    let groups = [ToolGroup::new("Draw", vec![rect])];
    let found: Vec<_> = icara::find_tools(&groups, "rect")
        .into_iter()
        .map(|tool| (tool.label, tool.on_press))
        .collect();
    assert_eq!(
        found,
        [
            ("Corner rectangle".to_owned(), Some("disarm")),
            ("Center rectangle".to_owned(), Some("center")),
        ]
    );
}
