use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::space;
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size};

fn presses(button: mouse::Button) -> Vec<Point> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, Point> = icara::backdrop(space().width(200).height(100), |at| at);
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
    );
    let mut messages = Vec::new();
    element.as_widget_mut().update(
        &mut tree,
        &Event::Mouse(mouse::Event::ButtonPressed(button)),
        Layout::new(&node),
        mouse::Cursor::Available(Point::new(50.0, 40.0)),
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut messages),
        &Rectangle::with_size(Size::new(200.0, 100.0)),
    );
    messages
}

#[test]
fn only_a_left_press_on_a_backdrop_sends_where_it_landed() {
    assert_eq!(presses(mouse::Button::Left), [Point::new(50.0, 40.0)]);
    assert!(presses(mouse::Button::Right).is_empty());
    assert!(presses(mouse::Button::Middle).is_empty());
}
