//! A list in a page drawn larger still follows the fingers on a touchpad.

use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::widget::{scrollable, space};
use iced::{mouse, Element, Event, Font, Length, Pixels, Rectangle, Size};
use iced_runtime::user_interface::{Cache, UserInterface};

/// How far a list in a page drawn `scale` times as large goes for 40 pixels of the screen.
fn scrolled(scale: f32) -> f32 {
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let list =
        scrollable(space().width(Length::Fill).height(1000)).on_scroll(|at| at.absolute_offset().y);
    let page: Element<'_, f32> = icara::interface_size(list, scale).into();
    let mut ui = UserInterface::build(
        page,
        Size::new(100.0, 100.0),
        Cache::default(),
        &mut renderer,
    );
    let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -40.0 };
    let mut messages = Vec::new();
    let _ = ui.update(
        &[Event::Mouse(mouse::Event::WheelScrolled { delta })],
        mouse::Cursor::Available(Rectangle::with_size(Size::new(100.0, 100.0)).center()),
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    messages.pop().expect("the list scrolls")
}

#[test]
fn a_list_scrolls_by_what_the_fingers_moved_on_the_screen() {
    assert!((scrolled(1.0) - 40.0).abs() < 0.01);
    assert!((scrolled(2.0) * 2.0 - 40.0).abs() < 0.01);
}

#[test]
fn a_zoom_gets_the_pixels_of_the_screen_back() {
    for scale in [1.0, 2.0] {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let area = space().width(Length::Fill).height(Length::Fill);
        let area = iced::widget::mouse_area(area).on_scroll(icara::zoom_pixels);
        let page: Element<'_, f32> = icara::interface_size(area, scale).into();
        let mut ui = UserInterface::build(
            page,
            Size::new(100.0, 100.0),
            Cache::default(),
            &mut renderer,
        );
        let wheel = |delta| Event::Mouse(mouse::Event::WheelScrolled { delta });
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                wheel(mouse::ScrollDelta::Pixels { x: 0.0, y: 30.0 }),
                wheel(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 }),
            ],
            mouse::Cursor::Available(Rectangle::with_size(Size::new(100.0, 100.0)).center()),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        assert_eq!(messages, [30.0, 40.0], "at {scale}");
    }
}
