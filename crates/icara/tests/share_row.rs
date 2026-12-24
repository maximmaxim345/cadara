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

fn cell(natural: f32, minimum: Option<f32>) -> icara::share_row::Cell<'static, ()> {
    icara::share_row::Cell {
        content: space().width(natural).height(10).into(),
        minimum: minimum.map(|width| space().width(width).height(10).into()),
        last: false,
    }
}

/// The widths of a row `room` wide whose first cell narrows last.
fn widths_with_a_last_cell(room: f32) -> Vec<f32> {
    let renderer = renderer();
    let mut row: Element<'_, ()> = icara::share_row::share_row(
        vec![
            icara::share_row::Cell {
                last: true,
                ..cell(200.0, Some(60.0))
            },
            cell(100.0, Some(40.0)),
            cell(100.0, Some(40.0)),
        ],
        0.0,
    );
    let mut tree = Tree::new(&row);
    let limits = layout::Limits::new(Size::ZERO, Size::new(room, 100.0));
    let node = row.as_widget_mut().layout(&mut tree, &renderer, &limits);
    node.children().iter().map(|c| c.size().width).collect()
}

#[test]
fn a_cell_that_narrows_last_keeps_its_width_until_the_others_are_at_their_minimum() {
    assert_eq!(widths_with_a_last_cell(340.0), [200.0, 70.0, 70.0]);
    assert_eq!(widths_with_a_last_cell(220.0), [140.0, 40.0, 40.0]);
    assert_eq!(widths_with_a_last_cell(100.0), [60.0, 40.0, 40.0]);
}

#[test]
fn a_share_row_keeps_every_cell_at_its_minimum_and_grows_past_its_room() {
    let renderer = renderer();
    let mut row: Element<'_, ()> = icara::share_row::share_row(
        vec![
            cell(100.0, None),
            cell(100.0, Some(40.0)),
            cell(100.0, Some(40.0)),
        ],
        0.0,
    );
    let mut tree = Tree::new(&row);
    let limits = layout::Limits::new(Size::ZERO, Size::new(150.0, 100.0));
    let node = row.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let widths: Vec<f32> = node.children().iter().map(|c| c.size().width).collect();
    assert_eq!(widths, [100.0, 40.0, 40.0]);
    assert_eq!(node.size().width, 180.0);
}
