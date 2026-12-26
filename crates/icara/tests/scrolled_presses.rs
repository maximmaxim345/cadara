use icara::icon::Icon;
use icara::toolbar::{scrolling_toolbar, Tool, ToolGroup};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::text;
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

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
    translation: Vector,
    events: &[(Event, mouse::Cursor)],
) -> Vec<Message> {
    let renderer = renderer();
    let mut tree = Tree::new(&*element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let viewport = Rectangle::with_size(Size::new(1000.0, 1000.0));
    let mut messages = Vec::new();
    for (event, cursor) in events {
        drop(element.as_widget_mut().overlay(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &viewport,
            translation,
        ));
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            *cursor,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &viewport,
        );
    }
    messages
}

#[test]
fn a_press_outside_a_scrolled_timeline_reports_its_window_position() {
    let mut timeline: Element<'_, Point> =
        icara::timeline(vec![(text("Extrude 1").into(), icara::RailMark::Active)])
            .on_press_outside(|at| at)
            .into();
    let window = Point::new(300.0, 84.0);
    let scroll = Vector::new(0.0, 147.0);
    let messages = send(
        &mut timeline,
        Size::new(200.0, 40.0),
        -scroll,
        &[(
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            mouse::Cursor::Available(window + scroll),
        )],
    );
    assert_eq!(messages, vec![window]);
}
