//! The text of a guide with the controls it names.

use icara::GuidePiece::{Control, Words};
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Tree;
use iced::advanced::{layout, mouse, Layout};
use iced::{Color, Element, Font, Pixels, Rectangle, Size};

#[test]
fn a_label_in_brackets_names_a_control() {
    assert_eq!(
        icara::guide_pieces("Click [Rect], then [Sketch on it]."),
        [
            Words("Click "),
            Control("Rect"),
            Words(", then "),
            Control("Sketch on it"),
            Words("."),
        ]
    );
    assert_eq!(icara::guide_pieces("[Skip]"), [Control("Skip")]);
    assert_eq!(
        icara::guide_pieces("An open [ stays"),
        [Words("An open [ stays")]
    );
    assert_eq!(icara::guide_pieces(""), []);
}

/// The heights of the bands without any ink between the first and the last row drawn for `text`,
/// `width` px wide.
fn gaps(text: &str, width: u32) -> Vec<usize> {
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, ()> = icara::guide_text(text);
    let mut tree = Tree::new(&element);
    #[allow(clippy::cast_precision_loss)]
    let size = Size::new(width as f32, 200.0);
    let limits = layout::Limits::new(Size::ZERO, size);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let page = Rectangle::with_size(size);
    iced::advanced::Renderer::reset(&mut renderer, page);
    element.as_widget().draw(
        &tree,
        &mut renderer,
        &iced::Theme::Light,
        &Style::default(),
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &page,
    );
    let pixels = renderer.screenshot(Size::new(width, 200), 1.0, Color::WHITE);
    let empty: Vec<bool> = pixels
        .chunks(width as usize * 4)
        .map(|row| row.iter().all(|value| *value == 255))
        .collect();
    let first = empty.iter().position(|empty| !empty).expect("it draws");
    let last = empty.iter().rposition(|empty| !empty).expect("it draws");
    let bands = empty[first..=last].chunk_by(|a, b| a == b);
    bands.filter(|band| band[0]).map(<[bool]>::len).collect()
}

#[test]
fn the_boxes_around_labels_on_two_lines_stay_apart() {
    icara::fonts::load();
    let gaps = gaps("[Pattern] [Pattern] [Pattern]", 80);
    assert_eq!(gaps.len(), 2, "three lines with a box each: {gaps:?}");
    assert!(gaps.iter().all(|gap| *gap >= 1), "{gaps:?}");
}
