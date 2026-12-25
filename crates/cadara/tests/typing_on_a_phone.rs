//! Typing into the values in the view with the system keyboard a phone opens: the keyboard, the
//! text and its caret stay while the value's box splits, moves or hands over to the next value.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use icara::system_keyboard::Edit;
use iced::{Point, Rectangle};
use modeling_module::operation::sketch::{Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// The hidden input of a phone's browser: what it was told and what the user types into it.
#[derive(Clone, Default)]
struct Phone(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    open: bool,
    expected: bool,
    log: Vec<&'static str>,
    text: String,
    selection: Range<usize>,
    edit: Option<Edit>,
}

impl icara::system_keyboard::Keyboard for Phone {
    fn expect(&self) {
        self.0.borrow_mut().expected = true;
    }

    fn show(&self, _bounds: Rectangle) {
        let mut state = self.0.borrow_mut();
        state.open = true;
        state.edit = None;
        state.log.push("show");
    }

    fn sync(&self, value: &str, selection: Range<usize>) {
        let mut state = self.0.borrow_mut();
        value.clone_into(&mut state.text);
        state.selection = selection;
    }

    fn hide(&self) {
        let mut state = self.0.borrow_mut();
        state.open = false;
        state.log.push("hide");
    }

    fn take(&self) -> Option<Edit> {
        self.0.borrow_mut().edit.take()
    }
}

impl Phone {
    fn install() -> Self {
        let phone = Self::default();
        icara::system_keyboard::install(phone.clone());
        phone
    }

    /// Types `text` key by key over the selection, as the browser's input does.
    fn type_text(&self, part: &mut WorkspaceHarness, text: &str) {
        for key in text.chars() {
            {
                let mut state = self.0.borrow_mut();
                assert!(state.open, "the keyboard is open for `{key}`");
                let selection = state.selection.clone();
                let mut value = state.text.clone();
                value.replace_range(selection.clone(), &key.to_string());
                let caret = selection.start + key.len_utf8();
                state.edit = Some(Edit::Text {
                    value: value.clone(),
                    selection: caret..caret,
                    typed: true,
                });
                state.text = value;
                state.selection = caret..caret;
            }
            frame(part);
        }
    }

    fn dismiss(&self, part: &mut WorkspaceHarness) {
        {
            let mut state = self.0.borrow_mut();
            state.open = false;
            state.edit = Some(Edit::Dismissed);
        }
        frame(part);
    }

    fn log(&self) -> Vec<&'static str> {
        self.0.borrow().log.clone()
    }

    fn held(&self) -> (String, Range<usize>) {
        let state = self.0.borrow();
        (state.text.clone(), state.selection.clone())
    }
}

/// A frame of the page, in which its fields read the keyboard and tell it what they hold.
fn frame(part: &mut WorkspaceHarness) {
    part.ui_frame();
    part.ui_frame();
}

/// A drawing tool after the tap on its first point at the origin.
fn started(tool: &str) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(&format!("tool:{tool}"));
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    part.click_sketch(0.0, 0.0);
    part
}

/// A drawing tool after a mouse's click on its first point, so its values sit beside the shape.
fn started_with_a_mouse(tool: &str) -> WorkspaceHarness {
    let mut part = started(tool);
    icara::pointer::note_kind(icara::pointer::Kind::Mouse);
    part.ui_frame();
    part
}

fn tap_text(part: &mut WorkspaceHarness, text: &str) {
    let at = part
        .ui_text(text)
        .unwrap_or_else(|| panic!("a value reads `{text}`"));
    part.ui_tap(at.center());
    frame(part);
}

fn field(part: &mut WorkspaceHarness, id: &str) -> Rectangle {
    part.ui_field(id)
        .unwrap_or_else(|| panic!("the field {id} shows"))
}

fn draw_size(part: &WorkspaceHarness) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump drawsize:"))
        .expect("the dump names the drawn sizes")
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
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

/// The lengths of the lines of the open sketch in micrometers, in order.
fn line_lengths(part: &WorkspaceHarness) -> Vec<i64> {
    let sketch = sketch(part);
    let point = |id: &uuid::Uuid| {
        sketch
            .point_position(*id)
            .expect("the line ends in points of the sketch")
    };
    let mut lengths: Vec<i64> = sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| match entity {
            SketchEntity::Line { start, end } => {
                let (a, b) = (point(start), point(end));
                #[allow(clippy::cast_possible_truncation)]
                Some(((a.x - b.x).hypot(a.y - b.y) * 1e3).round() as i64)
            }
            _ => None,
        })
        .collect();
    lengths.sort_unstable();
    lengths
}

#[test]
fn a_rectangle_takes_its_width_and_height_with_the_keyboard_open_throughout() {
    let phone = Phone::install();
    let mut part = started("rect");
    assert!(
        draw_size(&part).contains("joined=true"),
        "{}",
        draw_size(&part)
    );

    tap_text(&mut part, "Width 0 mm");
    phone.type_text(&mut part, "60");

    assert!(
        draw_size(&part).contains("joined=false"),
        "the pill split: {}",
        draw_size(&part)
    );
    assert_eq!(phone.held(), ("60".to_owned(), 2..2));

    part.ui_key("Enter");
    frame(&mut part);
    assert!(
        draw_size(&part).starts_with("debug dump drawsize: target=1 text=Some(\"\")"),
        "Enter moves on to the height: {}",
        draw_size(&part)
    );
    phone.type_text(&mut part, "30");
    assert_eq!(phone.log(), ["show"], "the keyboard never closed");
    part.ui_key("Enter");
    frame(&mut part);

    assert_eq!(line_lengths(&part), [30_000, 30_000, 60_000, 60_000]);
    assert_eq!(phone.log(), ["show", "hide"], "placing the shape closes it");
}

#[test]
fn a_value_keeps_the_keyboard_while_the_pills_join_again() {
    let phone = Phone::install();
    let mut part = started_with_a_mouse("rect");
    part.ui_type("60");
    let at = field(&mut part, "draw-size").center();
    part.ui_tap(at);
    frame(&mut part);
    assert_eq!(phone.held().0, "60");

    phone.0.borrow_mut().selection = 0..2;
    phone.type_text(&mut part, "1");

    assert!(
        draw_size(&part).contains("joined=true"),
        "{}",
        draw_size(&part)
    );
    assert_eq!(phone.held(), ("1".to_owned(), 1..1));
    assert_eq!(phone.log(), ["show"]);
}

#[test]
fn the_other_number_of_the_joined_pill_takes_the_typing_with_a_tap() {
    let phone = Phone::install();
    let mut part = started_with_a_mouse("rect");
    part.ui_type("2");

    tap_text(&mut part, "0");

    assert!(
        draw_size(&part).starts_with("debug dump drawsize: target=1 text=Some(\"0\")"),
        "{}",
        draw_size(&part)
    );
    phone.type_text(&mut part, "3");
    assert_eq!(phone.held(), ("3".to_owned(), 1..1));
    assert!(phone.0.borrow().open);
}

#[test]
fn the_other_pill_takes_the_typing_with_one_tap_after_the_pill_split() {
    let phone = Phone::install();
    let mut part = started_with_a_mouse("rect");
    part.ui_type("60");

    tap_text(&mut part, "0 mm");

    assert!(
        draw_size(&part).starts_with("debug dump drawsize: target=1 text=Some(\"0\")"),
        "{}",
        draw_size(&part)
    );
    phone.type_text(&mut part, "30");
    assert_eq!(phone.held(), ("30".to_owned(), 2..2));

    tap_text(&mut part, "60 mm");
    phone.type_text(&mut part, "45");
    assert_eq!(phone.held(), ("45".to_owned(), 2..2));
    let sizes = draw_size(&part);
    assert!(sizes.contains("Width=45.000"), "{sizes}");
    assert!(sizes.contains("Height=30.000"), "{sizes}");
}

#[test]
fn the_other_size_waiting_on_the_bar_takes_the_typing_with_one_tap() {
    let phone = Phone::install();
    let mut part = started("rect");
    tap_text(&mut part, "Width 0 mm");

    tap_text(&mut part, "Height 0 mm");
    phone.type_text(&mut part, "30");

    assert_eq!(phone.held(), ("30".to_owned(), 2..2));
    assert!(
        draw_size(&part).contains("Height=30.000"),
        "{}",
        draw_size(&part)
    );
}

#[test]
fn a_tap_on_a_pill_asks_the_phone_for_its_keyboard() {
    let phone = Phone::install();
    let mut part = started("rect");

    tap_text(&mut part, "Width 0 mm");

    assert!(
        phone.0.borrow().expected,
        "browsers open the keyboard only for a focus the tap asked for"
    );
}

#[test]
fn a_field_tapped_again_takes_a_new_number_in_place_of_the_old_one() {
    let phone = Phone::install();
    let mut part = started("rect");
    tap_text(&mut part, "Width 0 mm");
    phone.type_text(&mut part, "60");
    phone.dismiss(&mut part);

    let at = field(&mut part, "draw-size").center();
    part.ui_tap(at);
    frame(&mut part);

    assert_eq!(
        phone.held(),
        ("60".to_owned(), 0..2),
        "the text is selected"
    );
    phone.type_text(&mut part, "45");
    assert_eq!(phone.held(), ("45".to_owned(), 2..2));
    assert!(
        draw_size(&part).contains("Width=45.000"),
        "{}",
        draw_size(&part)
    );
}

#[test]
fn a_finger_beside_the_number_in_its_box_keeps_the_keyboard() {
    let phone = Phone::install();
    let mut part = started("circle");
    tap_text(&mut part, "\u{2300} 0 mm");
    phone.type_text(&mut part, "12");

    let at = field(&mut part, "draw-size");
    part.ui_tap(Point::new(at.x - 4.0, at.center_y()));
    frame(&mut part);
    phone.type_text(&mut part, "5");

    assert_eq!(phone.held(), ("125".to_owned(), 3..3));
    assert_eq!(phone.log(), ["show"]);
    assert!(
        draw_size(&part).contains("Diameter="),
        "{}",
        draw_size(&part)
    );
}

#[test]
fn a_polygon_takes_its_side_count_after_its_diameter_with_the_keyboard_open() {
    let phone = Phone::install();
    let mut part = started("polygon");
    let sides = draw_size(&part);
    assert!(sides.contains("Sides="), "{sides}");
    tap_text(&mut part, "\u{2300} 0 mm");
    phone.type_text(&mut part, "40");

    assert_eq!(phone.held(), ("40".to_owned(), 2..2));
    assert_eq!(phone.log(), ["show"]);
}

#[test]
fn a_pattern_box_keeps_the_keyboard_when_its_handle_leaves_the_view() {
    let phone = Phone::install();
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
    let count = part
        .dump()
        .into_iter()
        .find_map(|line| {
            let at = line
                .strip_prefix("debug dump pattern handle: Pattern(Count)")?
                .split_once("box=Some(\"(")?
                .1
                .split_once(')')?
                .0
                .split_once(", ")?;
            Some(Point::new(at.0.parse().ok()?, at.1.parse().ok()?))
        })
        .expect("the Count box shows beside its handle");
    part.ui_tap(count);
    frame(&mut part);

    phone.type_text(&mut part, "40");

    field(&mut part, "pattern-box");
    assert_eq!(phone.held(), ("40".to_owned(), 2..2));
    assert_eq!(phone.log(), ["show"]);
}
