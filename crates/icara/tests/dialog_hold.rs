use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::widget::space;
use iced::{Element, Font, Length, Pixels, Size};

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

/// A dialog `width` wide whose hint, like a status line, takes the dialog's whole width.
fn dialog_with_wide_hint(hint: bool, width: f32) -> Element<'static, ()> {
    icara::Dialog::new("Extrude", space().height(40))
        .hint(hint.then(|| space().width(Length::Fill).height(20)))
        .footer(space().width(FOOTER.width).height(FOOTER.height))
        .hold(&1)
        .floating(width)
}

fn footer_y(layout: Layout<'_>) -> Option<f32> {
    if layout.bounds().size() == FOOTER {
        return Some(layout.bounds().y);
    }
    layout.children().find_map(footer_y)
}

fn lay_out(element: &mut Element<'static, ()>, tree: &mut Tree) -> f32 {
    lay_out_in(element, tree, 300.0)
}

fn lay_out_in(element: &mut Element<'static, ()>, tree: &mut Tree, width: f32) -> f32 {
    tree.diff(element.as_widget());
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, 1000.0));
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

#[test]
fn footer_keeps_its_place_when_a_hint_as_wide_as_the_dialog_leaves() {
    let mut first = dialog_with_wide_hint(true, 300.0);
    let mut tree = Tree::new(&first);
    let with_hint = lay_out(&mut first, &mut tree);
    let without_hint = lay_out(&mut dialog_with_wide_hint(false, 300.0), &mut tree);
    assert!(
        (with_hint - without_hint).abs() < f32::EPSILON,
        "{with_hint} {without_hint}"
    );
}

#[test]
fn footer_gives_up_the_place_of_a_hint_that_left_when_the_dialog_width_changes() {
    let mut first = dialog_with_wide_hint(true, 300.0);
    let mut tree = Tree::new(&first);
    let with_hint = lay_out(&mut first, &mut tree);
    let narrower = lay_out_in(&mut dialog_with_wide_hint(false, 250.0), &mut tree, 250.0);
    assert!(narrower < with_hint - 10.0, "{narrower} {with_hint}");
}

/// A list `items` high between what is pinned above it and the hint below, in a window with room
/// for `room`.
fn list_footer_y(items: f32, room: f32) -> f32 {
    let mut dialog: Element<'static, ()> =
        icara::Dialog::new("Merge", space().width(Length::Fill).height(items))
            .list()
            .pinned(space().height(30))
            .hint(Some(space().height(20)))
            .footer(space().width(FOOTER.width).height(FOOTER.height))
            .floating(300.0);
    let mut tree = Tree::new(&dialog);
    tree.diff(dialog.as_widget());
    let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, room));
    let node = dialog
        .as_widget_mut()
        .layout(&mut tree, &renderer(), &limits);
    footer_y(Layout::new(&node)).expect("the footer is laid out")
}

#[test]
fn a_long_list_scrolls_so_the_footer_stays_in_the_window() {
    let short = list_footer_y(40.0, 600.0);
    assert!((list_footer_y(80.0, 600.0) - short - 40.0).abs() < 1.0);
    let long = list_footer_y(5000.0, 600.0);
    assert!(long > short + 200.0, "the list takes the room there is");
    assert!(long + FOOTER.height <= 600.0, "{long}");
}
