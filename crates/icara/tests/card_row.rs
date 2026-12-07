use iced::advanced::layout;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::widget::space;
use iced::{Element, Font, Pixels, Size};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

#[test]
fn cards_in_a_row_take_the_height_of_the_tallest() {
    let renderer = renderer();
    let tall: Element<'_, ()> = icara::card(
        "Personal",
        "Body",
        space(),
        space().width(64).height(64),
        None,
    )
    .into();
    let short: Element<'_, ()> = icara::card("New", "Body", space(), space(), None).into();
    let mut row = icara::card_row(vec![tall, short], 3);
    let mut tree = Tree::new(&row);
    let limits = layout::Limits::new(Size::ZERO, Size::new(900.0, 1000.0));
    let node = row.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let heights: Vec<f32> = node.children().iter().map(|c| c.size().height).collect();
    assert!(heights[0] > 64.0, "{heights:?}");
    assert_eq!(heights[0], heights[1]);
}
