//! Text fields take text up to a bound, so the app writes none another peer refuses.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::keyboard::{key, Key, Location, Modifiers};
use iced::{Element, Event, Font, Pixels, Rectangle, Size};

const FIELD: &str = "field";

/// What `field` sends when `typed` is typed at the end of its text.
fn type_into(mut field: Element<'_, String>, typed: &str) -> String {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut tree = Tree::new(&field);
    let size = Size::new(300.0, 100.0);
    let limits = layout::Limits::new(Size::ZERO, size);
    let node = field.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let layout = Layout::new(&node);
    let id = iced::widget::Id::new(FIELD);
    field.as_widget_mut().operate(
        &mut tree,
        layout,
        &renderer,
        &mut operation::focusable::focus(id),
    );
    let mut messages = Vec::new();
    let mut shell = Shell::new(&mut messages);
    let press = iced::keyboard::Event::KeyPressed {
        key: Key::Character(typed.into()),
        modified_key: Key::Character(typed.into()),
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: Some(typed.into()),
        repeat: false,
    };
    field.as_widget_mut().update(
        &mut tree,
        &Event::Keyboard(press),
        layout,
        mouse::Cursor::Unavailable,
        &renderer,
        &mut clipboard::Null,
        &mut shell,
        &Rectangle::with_size(size),
    );
    messages.pop().expect("the field sends what it holds")
}

fn name_field(value: &str) -> Element<'_, String> {
    icara::inline_text(FIELD, value, |text| text, String::new()).into()
}

fn value_field(value: &str) -> Element<'_, String> {
    icara::value_field("Depth", value, "mm")
        .id(iced::widget::Id::new(FIELD))
        .on_input(|text| text)
        .into()
}

#[test]
fn a_field_stops_at_its_bound() {
    assert_eq!(type_into(name_field("ab"), "c").len(), 3);
    let full = "x".repeat(icara::MAX_NAME);
    assert_eq!(type_into(name_field(&full), "y").len(), icara::MAX_NAME);
    let full = "1".repeat(icara::MAX_INPUT);
    assert_eq!(type_into(value_field(&full), "2").len(), icara::MAX_INPUT);
}

fn value_box(value: &str) -> Element<'_, String> {
    let (on_submit, on_escape) = (String::new(), String::new());
    icara::ValueBox::typing(
        "Depth",
        FIELD,
        value,
        "mm",
        |text| text,
        on_submit,
        on_escape,
    )
    .into()
}

#[test]
fn a_value_box_takes_as_much_as_a_value_field() {
    let expression = "1".repeat(icara::MAX_NAME + 500);
    let typed = expression.clone() + "2";
    assert_eq!(type_into(value_box(&expression), "2"), typed);
    assert_eq!(type_into(value_field(&expression), "2"), typed);
}

/// A file from before the bounds, or a rename, may leave more in a field than it takes.
#[test]
fn a_field_holding_more_than_its_bound_takes_nothing_in_and_loses_nothing() {
    let long = "1".repeat(icara::MAX_INPUT + 500);
    assert!(type_into(value_field(&long), "2") == long);
    assert!(type_into(value_box(&long), "2") == long);
}

#[test]
fn a_letter_that_does_not_fit_whole_is_left_out() {
    let almost = "x".repeat(icara::MAX_NAME - 1);
    let typed = type_into(name_field(&almost), "\u{e9}");
    assert_eq!(typed.len(), icara::MAX_NAME - 1);
    assert!(typed.chars().all(|c| c == 'x'));
}
