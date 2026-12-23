use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{button, column, text, text_input};
use iced::{keyboard, Element, Event, Font, Pixels, Point, Rectangle, Size};

const FIELD: &str = "name";

/// What a letter typed into the focused field, Enter and a click on the button under it send.
fn sent(covered: bool) -> Vec<&'static str> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, &str> = icara::covered(
        column![
            text_input("", "").id(FIELD).on_input(|_| "typed"),
            button(text("Delete")).height(40).on_press("pressed"),
        ],
        covered.then_some("answered"),
    );
    let mut tree = Tree::new(&element);
    let size = Size::new(300.0, 300.0);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    element.as_widget_mut().operate(
        &mut tree,
        Layout::new(&node),
        &renderer,
        &mut operation::focusable::focus(iced::widget::Id::new(FIELD)),
    );
    let at = Point::new(20.0, 50.0);
    let press = |key: keyboard::Key, code, text: Option<&str>| {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: text.map(Into::into),
            repeat: false,
        })
    };
    let letter = keyboard::Key::Character("a".into());
    let enter = keyboard::Key::Named(keyboard::key::Named::Enter);
    let mut messages = Vec::new();
    for event in [
        press(letter, keyboard::key::Code::KeyA, Some("a")),
        press(enter, keyboard::key::Code::Enter, None),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ] {
        element.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(at),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(size),
        );
    }
    messages
}

#[test]
fn a_covered_page_takes_no_key_and_no_press_and_enter_answers() {
    assert_eq!(sent(false), ["typed", "pressed"]);
    assert_eq!(sent(true), ["answered"]);
}
