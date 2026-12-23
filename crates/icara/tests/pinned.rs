//! Controls pinned close together, where the nearest one takes a press.
//!
//! Touch density is process wide, so one test covers both densities.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{button, space};
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size};

/// Three round dots of 20 px in a row, 8 px apart, the last one drawn on top.
fn dots() -> Element<'static, usize> {
    let dot = |i: usize| {
        let button = button(space()).width(20).height(20).on_press(i);
        (
            Point::new(8.0f32.mul_add(i as f32, 4.0), 50.0),
            button.into(),
        )
    };
    icara::pinned::pinned((0..3).map(dot).collect())
}

fn click(at: Point) -> Vec<usize> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element = dots();
    let mut tree = Tree::new(&element);
    let window = Size::new(100.0, 100.0);
    let limits = layout::Limits::new(Size::ZERO, window);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    for event in [
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ] {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(event),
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
fn the_nearest_of_overlapping_controls_takes_a_press() {
    // The first dot lies over the left edge, at x = 4.
    let hits = |y: f32| [3.0, 9.0, 13.0, 21.0].map(|x| click(Point::new(x, y)));
    assert_eq!(hits(50.0), [[0], [1], [1], [2]]);
    assert_eq!(click(Point::new(12.0, 65.0)), [0; 0]);
    icara::density::set_forced(true);
    assert_eq!(hits(50.0), [[0], [1], [1], [2]]);
    assert_eq!(hits(65.0), [[0], [1], [1], [2]]);
    assert_eq!(click(Point::new(12.0, 80.0)), [0; 0]);
}
