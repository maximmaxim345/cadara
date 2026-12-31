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

#[test]
fn a_search_name_comes_after_a_word_of_a_tool_name_and_before_the_inside_of_a_word() {
    let tool = |label: &str| Tool::new(Icon::Check, label, false, Some(()));
    let groups = [ToolGroup::new(
        "Create",
        vec![
            tool("Surround"),
            tool("Fillet").search_names(&["round"]),
            tool("Round over"),
        ],
    )];
    let found: Vec<_> = icara::find_tools(&groups, "round")
        .into_iter()
        .map(|tool| tool.label)
        .collect();
    assert_eq!(found, ["Round over", "Fillet", "Surround"]);
}

#[test]
fn a_text_names_a_tool_whose_name_it_starts_or_whose_search_name_it_reaches_the_end_of() {
    let tool = |label: &str| Tool::new(Icon::Check, label, false, Some(()));
    let groups = [ToolGroup::new(
        "All",
        vec![
            tool("App settings").search_names(&["text size", "display name"]),
            tool("Emboss").search_names(&["texture"]),
            tool("Context"),
            tool("Text"),
        ],
    )];
    let found = |query| {
        icara::find_tools(&groups, query)
            .into_iter()
            .map(|tool| (tool.label, tool.named))
            .collect::<Vec<_>>()
    };
    let row = |label: &str, named| (label.to_owned(), named);
    for query in ["tex", "text"] {
        assert_eq!(
            found(query),
            [
                row("Text", true),
                row("Emboss", true),
                row("App settings", false),
                row("Context", false),
            ],
            "{query}"
        );
    }
    assert_eq!(found("text s"), [row("App settings", true)]);
    assert_eq!(found("name"), [row("App settings", false)]);
}

#[test]
fn a_search_entry_is_found_by_its_own_names_which_find_no_other_entry() {
    let entries = vec![
        icara::SearchEntry::new("Offset datum", &["plane"], Some("offset")),
        icara::SearchEntry::new("Tangent datum", &["plane"], Some("tangent"))
            .search_names(&["tangent plane"]),
    ];
    let datum = Tool::new(Icon::Check, "Datum", false, Some("datum"))
        .search_names(&["plane"])
        .search_entries(entries);
    let groups = [ToolGroup::new("Create", vec![datum])];
    let found = |query| -> Vec<_> {
        icara::find_tools(&groups, query)
            .into_iter()
            .map(|tool| tool.label)
            .collect()
    };
    assert_eq!(found("tangent pl"), ["Tangent datum"]);
    assert_eq!(found("plane"), ["Datum", "Offset datum", "Tangent datum"]);
}

#[test]
fn a_search_entry_runs_its_own_message_only_while_its_tool_can_run() {
    let entries = || {
        vec![icara::SearchEntry::new(
            "Angle datum",
            &["plane"],
            Some("angle"),
        )]
    };
    let datum = |on_press| {
        Tool::new(Icon::Check, "Datum", false, on_press)
            .tip(Some("Close the dialog first"))
            .search_names(&["plane"])
            .search_entries(entries())
    };
    let found = |tool| {
        icara::find_tools(&[ToolGroup::new("Create", vec![tool])], "plane")
            .into_iter()
            .map(|tool| (tool.label, tool.on_press, tool.reason))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        found(datum(Some("datum")))[1],
        ("Angle datum".to_owned(), Some("angle"), None)
    );
    assert_eq!(
        found(datum(None))[1],
        (
            "Angle datum".to_owned(),
            None,
            Some("Close the dialog first".to_owned())
        )
    );
}

#[test]
fn a_search_entry_is_found_by_its_own_names_and_says_why_it_can_not_run() {
    let found = |query, on_press: Option<&'static str>| {
        let entry = icara::SearchEntry::new("Material", &["color"], on_press)
            .icon(Icon::Part)
            .tip(Some("Make a body first"));
        let tool = Tool::new(Icon::Check, "Measure", false, Some("measure"))
            .search_names(&["ruler"])
            .search_entries(vec![entry]);
        icara::find_tools(&[ToolGroup::new("Inspect", vec![tool])], query)
            .into_iter()
            .map(|tool| (tool.icon, tool.label, tool.on_press, tool.reason))
            .collect::<Vec<_>>()
    };
    let material = |on_press, reason: Option<&str>| {
        let reason = reason.map(str::to_owned);
        (Icon::Part, "Material".to_owned(), on_press, reason)
    };
    let run = Some("material");
    assert_eq!(found("color", run), [material(run, None)]);
    assert_eq!(
        found("mat", None),
        [material(None, Some("Make a body first"))]
    );
    let rulers = found("ruler", run);
    assert_eq!(rulers.len(), 1, "the names of the tool are not the row's");
    assert_eq!(rulers[0].1, "Measure");
}

#[test]
fn a_tool_is_found_with_its_key_while_it_can_run() {
    let tool = |label: &str, on_press| Tool::new(Icon::Check, label, false, on_press).key("E");
    let rect = tool("Rect", Some(())).variants(vec![
        icara::menu_item("Corner rectangle", Some(())).checked(true),
        icara::menu_item("Center rectangle", Some(())).checked(false),
    ]);
    let groups = [ToolGroup::new(
        "Create",
        vec![tool("Extrude", Some(())), tool("Extend", None), rect],
    )];
    let keys = |query| {
        icara::find_tools(&groups, query)
            .into_iter()
            .map(|tool| (tool.label, tool.key))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys("ext"),
        [
            ("Extrude".to_owned(), Some("E")),
            ("Extend".to_owned(), None)
        ]
    );
    assert_eq!(
        keys("rectangle"),
        [
            ("Corner rectangle".to_owned(), Some("E")),
            ("Center rectangle".to_owned(), None),
        ],
        "the key runs the checked variant"
    );
}
