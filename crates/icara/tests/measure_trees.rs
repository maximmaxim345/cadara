use iced::advanced::layout;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::widget::{row, text};
use iced::{Element, Font, Pixels, Size};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// The size of `element` laid out on `tree` after diffing it, and laid out on a fresh tree.
fn kept_and_fresh(
    tree: &mut Tree,
    mut element: Element<'_, ()>,
    renderer: &iced::Renderer,
    limits: &layout::Limits,
) -> (layout::Node, layout::Node) {
    tree.diff(&element);
    let kept = element.as_widget_mut().layout(tree, renderer, limits);
    let mut fresh_tree = Tree::new(&element);
    let fresh = element
        .as_widget_mut()
        .layout(&mut fresh_tree, renderer, limits);
    (kept, fresh)
}

#[test]
fn a_share_row_measures_a_cell_that_changed_its_widget_like_a_new_one() {
    let renderer = renderer();
    let limits = layout::Limits::new(Size::ZERO, Size::new(1000.0, 100.0));
    let cell = |content: Element<'static, ()>| icara::share_row::Cell {
        content,
        minimum: Some(text("S").into()),
        last: false,
    };
    let mut first = icara::share_row::share_row(vec![cell(text("Sketch").into())], 4.0);
    let mut tree = Tree::new(&first);
    first.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let changed = icara::share_row::share_row(
        vec![cell(row![text("Sketch"), text("Extrude")].into())],
        4.0,
    );
    let (kept, fresh) = kept_and_fresh(&mut tree, changed, &renderer, &limits);
    assert_eq!(kept.size(), fresh.size());
}

#[test]
fn an_overflow_measures_a_wide_form_that_changed_its_widget_like_a_new_one() {
    let renderer = renderer();
    let limits = layout::Limits::new(Size::ZERO, Size::new(120.0, 100.0));
    let mut first: Element<'_, ()> = icara::overflow::overflow(text("Short"), text("S"));
    let mut tree = Tree::new(&first);
    first.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let changed = icara::overflow::overflow(
        row![text("A much longer label"), text("and more")],
        text("S"),
    );
    let (kept, fresh) = kept_and_fresh(&mut tree, changed, &renderer, &limits);
    assert_eq!(kept.size(), fresh.size());
}
