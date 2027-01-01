//! The value boxes beside drag handles and the field typing a drawn size, driven through
//! their widgets: a click opens a box, keys type into it, Enter or a press outside sets the
//! number and Esc puts it back. A press outside the drawn size keeps it typed instead.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::operation::sketch::{Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

fn drafted_sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    match &data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open")
        .item
        .operation
    {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// The `dump` line starting with `start`.
fn dump_line(harness: &WorkspaceHarness, start: &str) -> String {
    harness
        .dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {:#?}", harness.dump()))
}

/// The two numbers after `after` in `line`, as in `at=(790, 494)` or `Vec2(812.7, 356.7)`.
fn point_after(line: &str, after: &str) -> Point {
    let rest = &line[line
        .find(after)
        .unwrap_or_else(|| panic!("no `{after}` in {line}"))
        + after.len()..];
    let numbers: Vec<f32> = rest
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|word| !word.is_empty())
        .take(2)
        .map(|word| word.parse().expect("a number"))
        .collect();
    Point::new(numbers[0], numbers[1])
}

/// A Part with a 40 x 25 mm rectangle extruded in an open Extrude dialog, its Depth 20 mm.
fn extrude() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("addparam:depth=7");
    part.msg("add:extrude");
    part
}

fn step_box(part: &WorkspaceHarness) -> (Point, bool) {
    let line = dump_line(part, "debug dump value box:");
    (point_after(&line, "at="), line.ends_with("editing=true"))
}

/// The Depth the Extrude's handle shows.
fn depth(part: &WorkspaceHarness) -> String {
    let line = dump_line(part, "debug dump value handle:");
    let rest = &line[line.find("Depth=").expect("the handle shows the Depth") + 6..];
    rest.split(' ').next().unwrap_or_default().to_owned()
}

fn undo_depth(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump draft:")
}

/// Clicks the step's value box open and types `text` into it.
fn type_into_step_box(part: &mut WorkspaceHarness, text: &str) {
    let (at, _) = step_box(part);
    part.ui_click(at);
    assert!(step_box(part).1, "a click opens the box for typing");
    part.ui_type(text);
}

#[test]
fn a_value_typed_into_the_step_box_sets_the_number_on_enter() {
    let mut part = extrude();
    type_into_step_box(&mut part, "12");

    part.ui_key("Enter");

    assert_eq!(depth(&part), "12");
    assert!(!step_box(&part).1, "Enter closes the box");
}

#[test]
fn a_refused_value_in_the_step_box_names_its_error_and_keeps_the_number() {
    let mut part = extrude();
    type_into_step_box(&mut part, "abc");

    assert_eq!(
        dump_line(&part, "debug dump status:"),
        "debug dump status: error: Depth: There is no parameter \u{201c}abc\u{201d}."
    );
    part.ui_key("Enter");

    assert_eq!(depth(&part), "20");
    assert!(!step_box(&part).1, "Enter closes the box");
}

#[test]
fn a_length_past_1_km_in_the_step_box_names_the_limit_and_keeps_the_number() {
    let mut part = extrude();
    type_into_step_box(&mut part, "1e308");

    assert_eq!(depth(&part), "20");
    assert_eq!(
        dump_line(&part, "debug dump status:"),
        "debug dump status: error: Depth: Enter a length of at most 1 km."
    );
}

/// `To face` and the others put something else in the place of Depth.
#[test]
fn the_error_of_a_depth_goes_with_its_field() {
    let refused = |part: &WorkspaceHarness| {
        let error = "Depth: Enter a length of at most 1 km.";
        part.dump().iter().any(|line| line.contains(error))
    };
    for extent in ["toface", "through", "tonext"] {
        let mut part = extrude();
        part.msg("value:5000000");
        assert!(refused(&part));
        part.msg(&format!("extent:{extent}"));
        assert!(!refused(&part), "{extent}");
        part.msg("extent:blind");
        assert!(!refused(&part), "{extent} and back");
        assert_eq!(depth(&part), "20");
    }
}

#[test]
fn a_refused_value_in_the_step_box_previews_the_number_from_before_typing() {
    let mut part = extrude();
    type_into_step_box(&mut part, "1x");

    assert_eq!(depth(&part), "20");
}

#[test]
fn a_refused_expression_previews_the_number_from_before_typing_with_one_error() {
    let mut part = extrude();
    type_into_step_box(&mut part, "depth/");
    assert_eq!(depth(&part), "20", "`depth/` takes no value");

    part.ui_type("0");

    assert_eq!(depth(&part), "20");
    let status: Vec<String> = part
        .dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump status:"))
        .collect();
    assert_eq!(
        status,
        ["debug dump status: error: Depth: This divides by zero."]
    );
}

#[test]
fn a_refused_value_in_the_dialog_field_previews_the_number_from_before_typing() {
    let mut part = extrude();
    let field = part
        .ui_field("step-number-Depth")
        .expect("the dialog shows the Depth field");
    part.ui_click(field.center());
    part.ui_key("Backspace");
    part.ui_key("Backspace");

    part.ui_type("1x");

    assert_eq!(depth(&part), "20");
}

#[test]
fn an_expression_with_a_parameter_in_the_step_box_sets_its_value() {
    let mut part = extrude();
    type_into_step_box(&mut part, "depth*2");

    part.ui_key("Enter");

    assert_eq!(depth(&part), "14");
}

#[test]
fn esc_in_the_step_box_puts_the_number_back_without_an_undo_step() {
    let mut part = extrude();
    let before = undo_depth(&part);
    type_into_step_box(&mut part, "30");
    assert_eq!(depth(&part), "30", "typing previews the number");

    part.ui_key("Escape");

    assert_eq!(depth(&part), "20");
    assert!(!step_box(&part).1, "Esc closes the box");
    assert_eq!(undo_depth(&part), before, "the draft has no undo step");
}

#[test]
fn a_press_outside_the_step_box_keeps_what_was_typed() {
    let mut part = extrude();
    type_into_step_box(&mut part, "15");

    part.ui_click(Point::new(400.0, 700.0));

    assert_eq!(depth(&part), "15");
    assert!(!step_box(&part).1, "the press closes the box");
}

#[test]
fn a_digit_typed_with_no_field_focused_opens_the_step_box_with_it() {
    let mut part = extrude();

    part.ui_type("8");
    assert!(step_box(&part).1, "the digit opens the box");
    part.ui_type("5");
    part.ui_key("Enter");

    assert_eq!(depth(&part), "85");
}

/// A Part with a 20 x 20 x 12 mm block whose top edges Fillet 1 rounds by 4 mm, open for editing.
fn fillet() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 20.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:12");
    part.msg("accept");
    part.msg("add:fillet");
    part.click_world([10.0, 10.0, 12.0]);
    part.msg("value:4");
    part.msg("accept");
    part.msg("edit:2");
    part
}

/// The Radius the Fillet's handle shows.
fn radius(part: &WorkspaceHarness) -> String {
    let line = dump_line(part, "debug dump value handle:");
    let rest = &line[line.find("Radius=").expect("the handle shows the Radius") + 7..];
    rest.split(' ').next().unwrap_or_default().to_owned()
}

#[test]
fn a_value_the_step_cannot_build_keeps_the_box_typing() {
    let mut part = fillet();
    part.lag_meshes();
    type_into_step_box(&mut part, "99");
    let status = dump_line(&part, "debug dump status:");
    // On a slow machine the error names no edge and no size.
    assert!(
        status.contains(" error: ") && status.contains("The fillet"),
        "a radius of 99 fails the fillet: {status}"
    );
    assert!(step_box(&part).1, "the box stays open for typing");

    part.ui_key("Backspace");
    part.ui_key("Backspace");
    part.ui_type("3");

    assert_eq!(radius(&part), "3");
    assert!(step_box(&part).1, "the box keeps typing");
}

#[test]
fn a_far_value_the_step_cannot_build_keeps_the_box_typing() {
    let mut part = fillet();
    type_into_step_box(&mut part, "999");
    assert!(step_box(&part).1, "the box stays open for typing");

    for _ in 0..3 {
        part.ui_key("Backspace");
    }
    part.ui_type("3");

    assert_eq!(radius(&part), "3");
    assert!(step_box(&part).1, "the box keeps typing");
}

#[test]
fn a_drag_released_on_a_size_that_fails_keeps_the_handle_and_its_box() {
    let mut part = fillet();
    let handle = dump_line(&part, "debug dump value handle:");
    let grab = point_after(&handle, "grab=");
    let edge = point_after(&handle, "anchor=");
    // The arrow points from the edge's middle into the top face, so three face widths out from the edge lie along it.
    let along = [
        3.0f64.mul_add(10.0 - f64::from(edge.x), f64::from(edge.x)),
        3.0f64.mul_add(10.0 - f64::from(edge.y), f64::from(edge.y)),
        12.0,
    ];

    part.ui_drag(grab, part.on_screen(along));

    assert!(
        dump_line(&part, "debug dump status:").starts_with("debug dump status: error:"),
        "the dragged radius fails the fillet"
    );
    assert!(radius(&part).parse::<f64>().expect("a radius") > 9.0);
    assert!(!step_box(&part).1, "the box reads the dragged radius");
}

/// A Part sketch with a 40 x 25 mm rectangle and the Offset dialog open on it, its Distance 5 mm.
fn offset() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("addparam:gap=2");
    part.msg("tool:select");
    part.msg("spattern:offset");
    part.click_sketch(20.0, 0.0);
    part
}

fn patterns(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump patterns:")
}

fn type_into_offset_box(part: &mut WorkspaceHarness, text: &str) {
    let (at, _) = step_box(part);
    part.ui_click(at);
    assert!(step_box(part).1, "a click opens the box for typing");
    part.ui_type(text);
}

#[test]
fn a_value_typed_into_the_offset_box_sets_the_distance_on_enter() {
    let mut part = offset();
    type_into_offset_box(&mut part, "3");

    part.ui_key("Enter");

    assert!(
        patterns(&part).contains("distance=3]"),
        "{}",
        patterns(&part)
    );
    assert!(!step_box(&part).1, "Enter closes the box");
}

#[test]
fn a_refused_value_in_the_offset_box_keeps_the_distance() {
    let mut part = offset();
    type_into_offset_box(&mut part, "abc");

    part.ui_key("Enter");

    assert!(
        patterns(&part).contains("distance=5]"),
        "{}",
        patterns(&part)
    );
    assert!(!step_box(&part).1, "Enter closes the box");
}

#[test]
fn an_expression_with_a_parameter_in_the_offset_box_sets_its_value() {
    let mut part = offset();
    type_into_offset_box(&mut part, "gap*2");

    part.ui_click(Point::new(400.0, 700.0));

    assert!(
        patterns(&part).contains("distance=4]"),
        "{}",
        patterns(&part)
    );
    assert!(!step_box(&part).1, "the press closes the box");
}

#[test]
fn esc_in_the_offset_box_puts_the_distance_back() {
    let mut part = offset();
    type_into_offset_box(&mut part, "9");
    assert!(
        patterns(&part).contains("distance=9]"),
        "typing previews the distance"
    );

    part.ui_key("Escape");

    assert!(
        patterns(&part).contains("distance=5]"),
        "{}",
        patterns(&part)
    );
    assert!(!step_box(&part).1, "Esc closes the box");
}

/// The rectangle's bottom edge in an open Linear pattern dialog along its right edge, 3 copies.
fn linear_pattern() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("tool:select");
    part.msg("spattern:linear");
    part.click_sketch(20.0, 0.0);
    part.msg("spfield:direction");
    part.click_sketch(40.0, 12.0);
    part
}

/// Where the box of the pattern's `target` handle sits and whether it is typed into.
fn pattern_box(part: &WorkspaceHarness, target: &str) -> (Point, bool) {
    let line = part
        .dump()
        .into_iter()
        .find(|line| line.starts_with(&format!("debug dump pattern handle: Pattern({target})")))
        .unwrap_or_else(|| panic!("no {target} handle"));
    (
        point_after(&line, "box=Some(\"("),
        line.contains("typing=true"),
    )
}

#[test]
fn a_count_typed_into_its_pattern_box_sets_the_copies_on_enter() {
    let mut part = linear_pattern();
    let (at, _) = pattern_box(&part, "Count");
    part.ui_click(at);
    assert!(pattern_box(&part, "Count").1, "a click opens the box");
    part.ui_type("5");

    part.ui_key("Enter");

    assert!(patterns(&part).contains("copies=4]"), "{}", patterns(&part));
    assert!(!pattern_box(&part, "Count").1, "Enter closes the box");
}

#[test]
fn esc_in_a_pattern_box_puts_the_count_back() {
    let mut part = linear_pattern();
    let (at, _) = pattern_box(&part, "Count");
    part.ui_click(at);
    part.ui_type("6");
    assert!(
        patterns(&part).contains("copies=5]"),
        "typing previews the count"
    );

    part.ui_key("Escape");

    assert!(patterns(&part).contains("copies=2]"), "{}", patterns(&part));
    assert!(!pattern_box(&part, "Count").1, "Esc closes the box");
}

#[test]
fn a_refused_count_in_a_pattern_box_previews_the_count_from_before_typing() {
    let mut part = linear_pattern();
    let (at, _) = pattern_box(&part, "Count");
    part.ui_click(at);

    part.ui_type("6");
    assert!(
        patterns(&part).contains("copies=5]"),
        "typing previews the count"
    );

    part.ui_type("x");

    assert!(patterns(&part).contains("copies=2]"), "{}", patterns(&part));
}

#[test]
fn a_parameter_typed_into_a_pattern_box_keeps_the_box_until_enter() {
    let mut part = linear_pattern();
    part.msg("addparam:p=2");
    part.msg("addparam:pitch=3");
    let (at, _) = pattern_box(&part, "Count");
    part.ui_click(at);

    part.ui_type("pitch*2");

    assert!(pattern_box(&part, "Count").1, "the box takes every letter");
    assert!(patterns(&part).contains("copies=5]"), "{}", patterns(&part));
    part.ui_key("Enter");
    assert!(patterns(&part).contains("copies=5]"), "{}", patterns(&part));
    assert!(!pattern_box(&part, "Count").1, "Enter closes the box");
}

/// A circle following the cursor after its center was placed at the origin.
fn drawn_circle() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.ui_move(Point::new(700.0, 300.0));
    part
}

fn draw_size(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump drawsize:")
}

#[test]
fn a_digit_types_into_the_drawn_size_and_enter_places_the_shape() {
    let mut part = drawn_circle();

    part.ui_type("4");
    assert_eq!(
        draw_size(&part),
        "debug dump drawsize: target=0 text=Some(\"4\") sizes=[Diameter=4.000 typed] joined=false"
    );
    assert!(
        part.ui_field("draw-size").is_some(),
        "the size shows its field"
    );
    part.ui_type("2");
    part.ui_key("Enter");

    assert!(
        draw_size(&part).contains("text=None"),
        "{}",
        draw_size(&part)
    );
    let sketch = drafted_sketch(&part);
    let radii: Vec<i64> = sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| match entity {
            SketchEntity::Circle { radius, .. } => Some((radius * 1e6).round() as i64),
            _ => None,
        })
        .collect();
    assert_eq!(radii, [21_000_000], "radius in nanometers");
}

#[test]
fn esc_in_the_drawn_size_lets_the_cursor_set_it_again() {
    let mut part = drawn_circle();
    part.ui_type("4");

    part.ui_key("Escape");

    let size = draw_size(&part);
    assert!(size.contains("text=None"), "{size}");
    assert!(!size.contains("typed"), "{size}");
}

#[test]
fn a_press_on_a_dialog_field_closes_the_drawn_size_and_keeps_it_without_placing_the_shape() {
    let mut part = drawn_circle();
    part.ui_type("4");
    let size_field = part
        .ui_field("draw-size")
        .expect("the size shows its field");
    let offset = part
        .ui_fields()
        .into_iter()
        .find(|field| *field != size_field)
        .expect("the sketch dialog shows its Offset field");

    part.ui_click(offset.center());

    assert_eq!(
        draw_size(&part),
        "debug dump drawsize: target=0 text=None sizes=[Diameter=4.000 typed] joined=false"
    );
    assert!(
        drafted_sketch(&part).entities.is_empty(),
        "the circle still follows the cursor"
    );
}

/// The bounds the system keyboard was last shown for.
#[derive(Clone, Default)]
struct Keyboard(std::rc::Rc<std::cell::Cell<Option<iced::Rectangle>>>);

impl icara::system_keyboard::Keyboard for Keyboard {
    fn show(&self, bounds: iced::Rectangle) {
        self.0.set(Some(bounds));
    }

    fn sync(&self, _value: &str, _selection: std::ops::Range<usize>) {}

    fn hide(&self) {}

    fn take(&self) -> Option<icara::system_keyboard::Edit> {
        None
    }
}

#[test]
fn a_finger_on_the_drawn_size_opens_the_system_keyboard_over_the_whole_box() {
    let keyboard = Keyboard::default();
    icara::system_keyboard::install(keyboard.clone());
    let mut part = drawn_circle();
    part.ui_type("4");
    let field = part
        .ui_field("draw-size")
        .expect("the size shows its field");

    part.ui_tap(field.center());

    let shown = keyboard.0.get().expect("the keyboard opens");
    assert!(
        shown.x < field.x && shown.width > field.width,
        "the keyboard covers the label beside the field: {shown:?} around {field:?}"
    );
    assert!(
        (shown.height - icara::VALUE_BOX_HEIGHT).abs() < 0.5,
        "the keyboard covers the box's height: {shown:?}"
    );
}

/// The free box of the recovery fixture jointed to the other part on both origins, the Joint
/// dialog open with its Offset 0 mm.
fn joint() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("addparam:gap=4");
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly
}

fn offset_box(assembly: &WorkspaceHarness) -> (Point, bool) {
    let line = dump_line(assembly, "debug dump offset box:");
    (point_after(&line, "Vec2("), line.ends_with("editing=true"))
}

fn joint_offset(assembly: &WorkspaceHarness) -> String {
    let line = dump_line(assembly, "debug dump joint:");
    let rest = &line[line.find("offset=").expect("the joint has an offset")..];
    rest[..=rest.find(']').expect("the offset ends")].to_owned()
}

fn type_into_offset_arrow_box(assembly: &mut WorkspaceHarness, text: &str) {
    let (at, _) = offset_box(assembly);
    assembly.ui_click(at);
    assert!(offset_box(assembly).1, "a click opens the box for typing");
    assembly.ui_type(text);
}

#[test]
fn a_value_typed_into_the_joint_offset_box_sets_the_offset_on_enter() {
    let mut assembly = joint();
    type_into_offset_arrow_box(&mut assembly, "7");

    assembly.ui_key("Enter");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 7.0]");
    assert!(!offset_box(&assembly).1, "Enter closes the box");
}

#[test]
fn a_refused_value_in_the_joint_offset_box_keeps_the_offset() {
    let mut assembly = joint();
    type_into_offset_arrow_box(&mut assembly, "abc");

    assembly.ui_key("Enter");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
    assert!(!offset_box(&assembly).1, "Enter closes the box");
}

#[test]
fn an_expression_with_a_parameter_in_the_joint_offset_box_sets_its_value() {
    let mut assembly = joint();
    type_into_offset_arrow_box(&mut assembly, "gap*2");

    assembly.ui_click(Point::new(400.0, 150.0));

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 8.0]");
    assert!(!offset_box(&assembly).1, "the press closes the box");
}

#[test]
fn esc_in_the_joint_offset_box_puts_the_offset_back_and_keeps_its_undo_step() {
    let mut assembly = joint();
    type_into_offset_arrow_box(&mut assembly, "7");
    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 7.0]");

    assembly.ui_key("Escape");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
    assert!(!offset_box(&assembly).1, "Esc closes the box");
    assert!(
        dump_line(&assembly, "debug dump assembly:").ends_with(", true, 1)) picker=None hidden={}"),
        "{}",
        dump_line(&assembly, "debug dump assembly:")
    );
}

#[test]
fn a_refused_value_in_the_joint_offset_box_previews_the_offset_from_before_typing() {
    let mut assembly = joint();
    type_into_offset_arrow_box(&mut assembly, "5q");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
}

/// Clicks the Joint dialog's Offset field, empties it and types `text`.
fn type_into_offset_field(assembly: &mut WorkspaceHarness, text: &str) {
    let field = assembly
        .ui_field("assembly-number-Offset")
        .expect("the Joint dialog shows its Offset field");
    assembly.ui_click(field.center());
    assembly.ui_key("Backspace");
    assembly.ui_type(text);
}

#[test]
fn a_refused_value_in_the_joint_offset_field_previews_the_offset_from_before_typing() {
    let mut assembly = joint();
    type_into_offset_field(&mut assembly, "5q");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
    let reading = dump_line(&assembly, "debug dump offset box:");
    assert!(
        reading.contains(", 0.0))"),
        "the box reads the kept offset: {reading}"
    );
}

#[test]
fn a_refused_value_typed_again_into_the_joint_offset_field_previews_the_kept_offset() {
    let mut assembly = joint();
    type_into_offset_field(&mut assembly, "5q");
    assembly.ui_key("Tab");

    type_into_offset_field(&mut assembly, "8x");
    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
    assembly.ui_key("Escape");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
}

#[test]
fn esc_in_the_joint_offset_field_puts_the_offset_back() {
    let mut assembly = joint();
    type_into_offset_field(&mut assembly, "7");
    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 7.0]");

    assembly.ui_key("Escape");

    assert_eq!(joint_offset(&assembly), "offset=[0.0, 0.0, 0.0]");
}
