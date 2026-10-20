use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::button;
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size};

#[test]
fn a_tap_presses_a_wrapped_button() {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, ()> = icara::finger_tap(button("Line").on_press(()));
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
    );
    let at = Point::new(5.0, 5.0);
    let id = touch::Finger(1);
    let mut messages = Vec::new();
    for event in [
        touch::Event::FingerPressed { id, position: at },
        touch::Event::FingerLifted { id, position: at },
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
            &Rectangle::with_size(Size::new(200.0, 100.0)),
        );
    }
    assert_eq!(messages, vec![()]);
}
