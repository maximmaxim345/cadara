use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::widget::space;
use iced::{Element, Font, Pixels, Size};

const FOOTER: Size = Size::new(37.0, 23.0);

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

fn dialog(hint: bool, step: u32) -> Element<'static, ()> {
    icara::Dialog::new("Hole", space().height(40))
        .hint(hint.then(|| space().height(20)))
        .footer(space().width(FOOTER.width).height(FOOTER.height))
        .hold(&step)
        .floating(300.0)
}

fn footer_y(layout: Layout<'_>) -> Option<f32> {
    if layout.bounds().size() == FOOTER {
        return Some(layout.bounds().y);
    }
    layout.children().find_map(footer_y)
}

fn lay_out(element: &mut Element<'static, ()>, tree: &mut Tree) -> f32 {
    tree.diff(element.as_widget());
    let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 1000.0));
    let node = element.as_widget_mut().layout(tree, &renderer(), &limits);
    footer_y(Layout::new(&node)).expect("the footer is laid out")
}

#[test]
fn footer_keeps_its_place_when_the_hint_leaves_until_the_step_changes() {
    let mut first = dialog(true, 1);
    let mut tree = Tree::new(&first);
    let with_hint = lay_out(&mut first, &mut tree);
    let without_hint = lay_out(&mut dialog(false, 1), &mut tree);
    assert!(
        (with_hint - without_hint).abs() < f32::EPSILON,
        "{with_hint} {without_hint}"
    );
    let other_step = lay_out(&mut dialog(false, 2), &mut tree);
    assert!(other_step < with_hint - 10.0, "{other_step} {with_hint}");
}
