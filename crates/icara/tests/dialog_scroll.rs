//! A floating dialog taller than its window scrolls its inputs and keeps its hint and footer.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Operation, Scrollable};
use iced::advanced::widget::{Id, Tree};
use iced::widget::space;
use iced::{Element, Font, Pixels, Rectangle, Size, Vector};

const HINT: Size = Size::new(37.0, 21.0);
const FOOTER: Size = Size::new(41.0, 23.0);

/// The height the inputs show in and the height of all of them.
#[derive(Default)]
struct Inputs(Option<(f32, f32)>);

impl Operation for Inputs {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        assert_eq!(id, Some(&icara::DIALOG_INPUTS));
        self.0 = Some((bounds.height, content.height));
    }
}

fn bottom_of(layout: Layout<'_>, size: Size) -> Option<f32> {
    let bounds = layout.bounds();
    if bounds.size() == size {
        return Some(bounds.y + bounds.height);
    }
    layout.children().find_map(|child| bottom_of(child, size))
}

/// A dialog with 400 px of inputs in a window `height` high: how much of its inputs shows, their
/// height, and the bottom edges of its hint and footer.
fn laid_out(height: f32) -> ((f32, f32), f32, f32) {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut dialog: Element<'static, ()> = icara::Dialog::new("Fillet", space().height(400))
        .hint(Some(space().width(HINT.width).height(HINT.height)))
        .footer(space().width(FOOTER.width).height(FOOTER.height))
        .hold(&1)
        .floating(300.0);
    let mut tree = Tree::new(&dialog);
    let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, height));
    let node = dialog.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let layout = Layout::new(&node);
    let mut inputs = Inputs::default();
    dialog
        .as_widget_mut()
        .operate(&mut tree, layout, &renderer, &mut inputs);
    (
        inputs.0.expect("the inputs scroll"),
        bottom_of(layout, HINT).expect("the hint keeps its size"),
        bottom_of(layout, FOOTER).expect("the footer keeps its size"),
    )
}

#[test]
fn a_dialog_that_fits_shows_all_its_inputs() {
    let ((shown, all), ..) = laid_out(1000.0);
    assert!((shown - all).abs() < 0.01, "{shown} of {all}");
}

#[test]
fn a_short_window_scrolls_the_inputs_above_the_hint_and_the_footer() {
    let ((shown, all), hint, footer) = laid_out(250.0);
    assert!(shown > 50.0 && shown < all, "{shown} of {all}");
    assert!(hint < footer, "{hint} {footer}");
    assert!(footer <= 250.0, "{footer}");
}

/// The widest thing of `height` in `layout`.
fn of_height(layout: Layout<'_>, height: f32) -> Option<Rectangle> {
    let bounds = layout.bounds();
    if (bounds.height - height).abs() < 0.01 {
        return Some(bounds);
    }
    layout.children().find_map(|child| of_height(child, height))
}

#[test]
fn inputs_that_scroll_keep_their_margin_beside_the_scrollbar() {
    const INPUTS: f32 = 400.0;
    const SCROLLBAR: f32 = 10.0;
    type Show = fn(icara::Dialog<'static, f32>, f32) -> Element<'static, f32>;
    let shown: [(&str, Show); 4] = [
        ("floating dialog", |dialog, _| dialog.floating(300.0)),
        ("bottom sheet", |dialog, height| {
            let height = icara::SheetHeight {
                inputs: height,
                full: true,
                more: true,
                collapsed: false,
                on_toggle: 0.0,
            };
            dialog.bottom_sheet(1, height, |full, _| full, |_| 0.0, |_| 0.0)
        }),
        ("full sheet", |dialog, height| dialog.full_sheet(height)),
        ("side sheet", |dialog, _| {
            dialog.side_sheet(300.0, false, 0.0)
        }),
    ];
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    for (name, show) in shown {
        let margins = |height: f32| {
            let inputs = space().width(iced::Fill).height(INPUTS);
            let mut dialog = show(icara::Dialog::new("Fillet", inputs), height);
            let mut tree = Tree::new(&dialog);
            let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, height));
            let node = dialog.as_widget_mut().layout(&mut tree, &renderer, &limits);
            let inputs = of_height(Layout::new(&node), INPUTS).expect("the inputs lie in it");
            (inputs.x, 300.0 - inputs.x - inputs.width)
        };
        let (left, right) = margins(1000.0);
        assert!((left - right).abs() < 0.01, "{name}: {left} and {right}");
        let (left, right) = margins(250.0);
        assert!(
            (left + SCROLLBAR - right).abs() < 0.01,
            "{name}: {left} px left of its inputs, {right} px right of them"
        );
    }
}
