//! The text of the number typed into a value box, drawn at mouse and at touch density.

use icara::ValueBox;
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Tree;
use iced::advanced::{layout, mouse, Layout};
use iced::{Color, Element, Font, Pixels, Rectangle, Size};

/// The box typing `text`, drawn at the current density.
fn drawn(text: &str) -> Vec<u8> {
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, ()> =
        ValueBox::typing("Depth", "depth", text, "mm", |_| (), (), ()).into();
    let mut tree = Tree::new(&element);
    let size = Size::new(200.0, 60.0);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let theme = iced::Theme::Light;
    iced::advanced::Renderer::reset(&mut renderer, Rectangle::with_size(size));
    element.as_widget().draw(
        &tree,
        &mut renderer,
        &theme,
        &Style::default(),
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &Rectangle::with_size(size),
    );
    renderer.screenshot(Size::new(200, 60), 1.0, Color::WHITE)
}

#[test]
fn the_box_draws_the_number_typed_into_it_at_either_density() {
    for touch in [false, true] {
        icara::density::set_forced(touch);
        let (eights, ones) = (drawn("88"), drawn("11"));
        assert!(
            eights != ones,
            "the field shows no text with touch density {touch}"
        );
    }
    icara::density::set_forced(false);
}
