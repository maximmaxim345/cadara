//! The Joint dialog's Offset field while the offset arrow drags, driven through the widgets
//! and the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// The free box of the recovery fixture jointed to the other part on both origins by a Slider,
/// the Joint dialog open with its Offset 0 mm.
fn slider() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.msg("jtype:slider");
    assembly
}

/// The `dump` line starting with `start`.
fn dump_line(assembly: &WorkspaceHarness, start: &str) -> String {
    assembly
        .dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {:#?}", assembly.dump()))
}

/// The numbers after `after` in `line`.
fn numbers_after(line: &str, after: &str) -> Vec<f64> {
    let rest = &line[line
        .find(after)
        .unwrap_or_else(|| panic!("no `{after}` in {line}"))
        + after.len()..];
    rest.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|word| !word.is_empty())
        .map(|word| word.parse().expect("a number"))
        .collect()
}

#[test]
fn the_offset_field_follows_the_offset_arrow_while_it_drags() {
    let mut assembly = slider();
    let grab = numbers_after(
        &dump_line(&assembly, "debug dump offset arrow:"),
        "grab=Some((",
    );
    #[allow(clippy::cast_possible_truncation)]
    let grab = Point::new(grab[0] as f32, grab[1] as f32);

    assembly.ui_press(grab);
    assembly.ui_move(Point::new(grab.x, grab.y - 20.0));
    assembly.ui_move(Point::new(grab.x, grab.y - 60.0));

    let boxed = numbers_after(&dump_line(&assembly, "debug dump offset box:"), "), ")[0];
    assert!(
        boxed.abs() > 1.0,
        "the drag moves the offset, the box reads {boxed}"
    );
    let field: f64 = assembly.ui_field_texts()[0]
        .parse()
        .expect("the Offset field reads a number");
    assert!(
        (field - boxed).abs() < 0.01,
        "the field reads {field}, the box {boxed}"
    );
    assembly.ui_release();
}

#[test]
fn a_drag_of_the_offset_arrow_replaces_refused_text_in_the_offset_field() {
    let mut assembly = slider();
    let grab = numbers_after(
        &dump_line(&assembly, "debug dump offset arrow:"),
        "grab=Some((",
    );
    #[allow(clippy::cast_possible_truncation)]
    let grab = Point::new(grab[0] as f32, grab[1] as f32);
    let offset = *assembly
        .ui_fields()
        .first()
        .expect("the dialog shows Offset");
    assembly.ui_click(offset.center());
    assembly.ui_type("4q");
    let refusal = "Offset: Enter a length, like 5 or 5 mm.";
    assert!(
        assembly.ui_text(refusal).is_some(),
        "the field refuses `4q`"
    );

    assembly.ui_press(grab);
    assembly.ui_move(Point::new(grab.x, grab.y - 60.0));

    assert!(
        assembly.ui_text(refusal).is_none(),
        "the drag replaces the refused text"
    );
    let boxed = numbers_after(&dump_line(&assembly, "debug dump offset box:"), "), ")[0];
    let field: f64 = assembly.ui_field_texts()[0]
        .parse()
        .expect("the Offset field reads a number");
    assert!(
        (field - boxed).abs() < 0.01,
        "the field reads {field}, the box {boxed}"
    );
    assembly.ui_release();
}

#[test]
fn the_offset_box_names_the_limit_the_arrow_is_held_at() {
    let mut assembly = slider();
    assembly.msg("jlimit:minimum_offset");
    assembly.msg("jlimit:maximum_offset");
    assembly.msg("value:maximum_offset=5");
    assembly.key("Tab");
    let grab = numbers_after(
        &dump_line(&assembly, "debug dump offset arrow:"),
        "grab=Some((",
    );
    #[allow(clippy::cast_possible_truncation)]
    let grab = Point::new(grab[0] as f32, grab[1] as f32);

    assembly.ui_press(grab);
    let mut shown = Vec::new();
    for to in [grab.y - 300.0, grab.y + 300.0] {
        assembly.ui_move(Point::new(grab.x, (grab.y + to) / 2.0));
        assembly.ui_move(Point::new(grab.x, to));
        let notes = ["mm (maximum)", "mm (minimum)"]
            .into_iter()
            .filter(|text| assembly.ui_text(text).is_some())
            .collect::<Vec<_>>();
        let boxed = numbers_after(&dump_line(&assembly, "debug dump offset box:"), "), ")[0];
        shown.push((notes, boxed));
    }
    assembly.ui_release();

    shown.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(
        shown,
        [(vec!["mm (minimum)"], 0.0), (vec!["mm (maximum)"], 5.0)]
    );
}

#[test]
fn a_minus_typed_first_is_no_error_until_the_field_is_left() {
    let mut assembly = slider();
    let offset = assembly
        .ui_field("assembly-number-Offset")
        .expect("the dialog shows Offset");
    let accept = assembly.ui_text("Accept");
    assert!(accept.is_some());
    let refusal = "Offset: Enter a length, like 5 or 5 mm.";
    assembly.ui_click(offset.center());
    for key in ["-", "3", "9"] {
        assembly.ui_type(key);
        assert!(assembly.ui_text(refusal).is_none(), "after {key}");
        assert_eq!(assembly.ui_text("Accept"), accept, "after {key}");
    }
    assert_eq!(assembly.ui_field_texts()[0], "-39");

    assembly.ui_key("Escape");
    assembly.ui_click(offset.center());
    assembly.ui_type("-");
    assembly.ui_key("Tab");
    assert!(assembly.ui_text(refusal).is_some(), "it was left at that");
}
