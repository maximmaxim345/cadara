use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{button, column, scrollable, space, text, text_input};
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size};

const FIELD: &str = "search";

fn finger_tap_beside_the_field(focused: bool, wrapped: bool) -> Vec<&'static str> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let input = text_input("", "re").id(FIELD).on_input(|_| "typed");
    let field = if wrapped {
        icara::system_keyboard(input, "re")
    } else {
        input.into()
    };
    let mut element: Element<'_, &str> = icara::keep_focus(
        column![
            field,
            scrollable(column![button(text("Redo")), space().height(400)]).height(200),
        ],
        FIELD,
        "lost",
    );
    let mut tree = Tree::new(&element);
    let size = Size::new(300.0, 300.0);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    if focused {
        element.as_widget_mut().operate(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &mut operation::focusable::focus(iced::widget::Id::new(FIELD)),
        );
    }
    let at = Point::new(40.0, 120.0);
    let mut messages = Vec::new();
    for event in [
        touch::Event::FingerPressed {
            id: touch::Finger(1),
            position: at,
        },
        touch::Event::FingerLifted {
            id: touch::Finger(1),
            position: at,
        },
    ] {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            &Event::Touch(event),
            Layout::new(&node),
            mouse::Cursor::Available(at),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(size),
        );
    }
    messages
}

#[test]
fn a_tap_in_a_scrolled_list_beside_the_focused_field_asks_for_the_focus_back() {
    for wrapped in [false, true] {
        assert_eq!(finger_tap_beside_the_field(true, wrapped), vec!["lost"]);
    }
}

#[test]
fn a_tap_beside_a_field_without_the_focus_asks_for_nothing() {
    for wrapped in [false, true] {
        assert!(finger_tap_beside_the_field(false, wrapped).is_empty());
    }
}
