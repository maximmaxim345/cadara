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
fn a_tile_grid_widens_its_columns_to_fill_its_width() {
    let renderer = renderer();
    let tiles: Vec<Element<'_, ()>> = (0..4)
        .map(|_| space().width(104).height(64).into())
        .collect();
    let mut grid = icara::tile_grid::tile_grid(tiles, 104.0, 6.0);
    let mut tree = Tree::new(&grid);
    let limits = layout::Limits::new(Size::ZERO, Size::new(400.0, 1000.0));
    let node = grid.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let tiles: Vec<_> = node.children().iter().map(layout::Node::bounds).collect();
    assert!(
        (tiles[2].x + tiles[2].width - 400.0).abs() < 0.01,
        "{tiles:?}"
    );
    assert_eq!((tiles[3].x, tiles[3].y), (0.0, 70.0));
}
