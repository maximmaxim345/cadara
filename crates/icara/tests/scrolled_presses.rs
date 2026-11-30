use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{button, row, text};
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

fn send<Message>(
    element: &mut Element<'_, Message>,
    size: Size,
    events: &[(Event, mouse::Cursor)],
) -> Vec<Message> {
    let renderer = renderer();
    let mut tree = Tree::new(&*element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let mut messages = Vec::new();
    for (event, cursor) in events {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            *cursor,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(Size::new(1000.0, 1000.0)),
        );
    }
    messages
}

fn click(at: Point) -> [(Event, mouse::Cursor); 2] {
    let cursor = mouse::Cursor::Available(at);
    [
        (
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            cursor,
        ),
        (
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            cursor,
        ),
    ]
}

#[test]
fn a_button_scrolled_out_of_a_side_scroll_takes_no_click_beside_it() {
    let tools = || -> Element<'_, &str> {
        icara::side_scroll::side_scroll(row![
            button(text("Trim")).width(100).on_press("Trim"),
            button(text("Project")).width(100).on_press("Project"),
        ])
    };
    let room = Size::new(120.0, 40.0);
    assert!(send(&mut tools(), room, &click(Point::new(150.0, 10.0))).is_empty());
    assert_eq!(
        send(&mut tools(), room, &click(Point::new(110.0, 10.0))),
        vec!["Project"]
    );
}
