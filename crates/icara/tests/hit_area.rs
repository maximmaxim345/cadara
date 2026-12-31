use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{button, space};
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size};

#[test]
fn a_press_beside_a_control_squeezed_to_no_width_reaches_nothing() {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    icara::density::start(true);
    let squeezed = button(space()).padding(0).height(20).on_press(());
    let mut element: Element<'_, ()> = icara::hit_area(squeezed);
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
    );
    assert!(node.size().width < f32::EPSILON, "{:?}", node.size());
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
    assert_eq!(messages, Vec::<()>::new());
}

/// Which of two buttons 28 px high, `apart` px between them, a finger at the height `y` presses.
fn pressed(apart: f32, y: f32) -> Vec<&'static str> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    icara::density::start(true);
    let window = Size::new(200.0, 200.0);
    let tops = [50.0, 78.0 + apart];
    let boxed = |i: usize| {
        let other = Rectangle::new(Point::new(20.0, tops[1 - i]), Size::new(112.0, 28.0));
        let named = button(space()).padding(0).width(112).height(28);
        let named = named.on_press(["upper", "lower"][i]);
        iced::widget::container(icara::hit_area_unless(named, move |at, distance| {
            other.distance(at) < distance
        }))
        .padding(iced::Padding::ZERO.top(tops[i]).left(20.0))
        .into()
    };
    let mut element: Element<'_, &str> = iced::widget::stack([boxed(0), boxed(1)])
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .into();
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, window),
    );
    let at = Point::new(60.0, y);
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
            &Rectangle::with_size(window),
        );
    }
    messages
}

#[test]
fn a_press_between_two_controls_reaches_the_nearer_one() {
    // The upper one ends at 78 and the lower one starts at 88, so both reach over the gap.
    assert_eq!(pressed(10.0, 80.0), ["upper"]);
    assert_eq!(pressed(10.0, 86.0), ["lower"]);
    assert_eq!(pressed(10.0, 43.0), ["upper"]);
    assert_eq!(pressed(10.0, 41.0), Vec::<&str>::new(), "past its 44 px");
}
