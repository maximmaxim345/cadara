use icara::{ValueBox, VALUE_BOX_HEIGHT, VALUE_BOX_WIDTH};
use iced::advanced::widget::Tree;
use iced::advanced::{layout, renderer::Headless};
use iced::{Element, Font, Pixels, Size};

#[test]
fn a_degree_sign_joins_the_number_it_reads() {
    let apart = ValueBox::reading("Angle", "123456789.25".to_owned(), "\u{b0}", ()).width();
    let joined = ValueBox::reading("Angle", "123456789.25\u{b0}".to_owned(), "", ()).width();
    let millimeters = ValueBox::reading("Angle", "123456789.25".to_owned(), "mm", ()).width();

    assert!(apart > VALUE_BOX_WIDTH, "wide enough to measure: {apart}");
    assert!((apart - joined).abs() < 0.01, "{apart} reads as {joined}");
    assert!(millimeters > joined, "a unit stands apart: {millimeters}");
}

/// The size `value_box` lays itself out in.
fn laid_out<'a>(value_box: ValueBox<'a, ()>) -> Size {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'a, ()> = value_box.into();
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 100.0));
    element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits)
        .size()
}

#[test]
fn a_box_is_as_tall_as_the_other_value_beside_its_field() {
    let typing = || ValueBox::typing("Width", "width", "12", "mm", |_| (), (), ());
    let other = iced::widget::Space::new().width(20.0).height(44.0);

    let joined = laid_out(typing().around(iced::widget::Row::new(), other, 130.0));

    assert!((joined.width - 130.0).abs() < 0.01, "{joined:?}");
    assert!(joined.height >= 44.0, "the other value fits: {joined:?}");
    assert!(
        (laid_out(typing()).height - VALUE_BOX_HEIGHT).abs() < 0.01,
        "a box of its own keeps its height"
    );
}
