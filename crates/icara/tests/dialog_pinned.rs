use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, mouse, Shell};
use iced::widget::space;
use iced::{window, Element, Event, Font, Pixels, Rectangle, Size};
use std::time::Instant;

const PINNED: Size = Size::new(41.0, 60.0);

fn sheet(inputs: f32, pinned: bool) -> Element<'static, (f32, f32)> {
    let dialog = icara::Dialog::new("Material", space().height(500));
    let dialog = if pinned {
        dialog.pinned(space().width(PINNED.width).height(PINNED.height))
    } else {
        dialog
    };
    let height = icara::SheetHeight {
        inputs,
        full: false,
        more: false,
        collapsed: false,
        on_toggle: (0.0, 0.0),
    };
    dialog.bottom_sheet(
        1,
        height,
        |full, short| (full, short),
        |_| (0.0, 0.0),
        |_| (0.0, 0.0),
    )
}

/// The height of the laid out sheet and the heights its inputs measure.
fn measured(mut sheet: Element<'static, (f32, f32)>) -> (f32, (f32, f32)) {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut tree = Tree::new(&sheet);
    let limits = layout::Limits::new(Size::ZERO, Size::new(390.0, 844.0));
    let node = sheet.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    sheet.as_widget_mut().update(
        &mut tree,
        &Event::Window(window::Event::RedrawRequested(Instant::now())),
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut messages),
        &Rectangle::with_size(Size::new(390.0, 844.0)),
    );
    (node.size().height, messages[0])
}

#[test]
fn a_sheet_counts_its_pinned_inputs_and_has_one_height() {
    let (short, plain) = measured(sheet(300.0, false));
    let (tall, pinned) = measured(sheet(300.0, true));
    assert!(
        (short - tall).abs() < 0.01,
        "{short} px without, {tall} px with"
    );
    // The pinned inputs keep 8 px over them.
    let added = PINNED.height + 8.0;
    assert!(
        (pinned.0 - plain.0 - added).abs() < 0.01,
        "{plain:?} {pinned:?}"
    );
    assert!((pinned.0 - pinned.1).abs() < 0.01, "{pinned:?}");
}
