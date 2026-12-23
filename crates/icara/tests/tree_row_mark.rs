//! The error mark of a list row tells its text to a finger.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const WINDOW: Size = Size::new(300.0, 200.0);
/// On the error mark, right of it on the trailing control, and on the name.
const MARK: Point = Point::new(256.0, 16.0);
const TRAILING: Point = Point::new(280.0, 16.0);
const NAME: Point = Point::new(50.0, 16.0);

/// The messages of a failed row after `events`, and whether a tip shows.
fn after(events: &[(Point, Event)]) -> (Vec<&'static str>, bool) {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, &'static str> = icara::tree_row(
        icara::RowIcon::Icon(icara::Icon::Part),
        "Fillet 1".to_owned(),
    )
    .trailing(Element::from(iced::widget::space().width(28)))
    .error(true)
    .mark_tip("The fillet is too large.".to_owned())
    .on_press("select")
    .into();
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, WINDOW),
    );
    let viewport = Rectangle::with_size(WINDOW);
    let mut messages = Vec::new();
    for (at, event) in events {
        element.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            mouse::Cursor::Available(*at),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &viewport,
        );
    }
    let tip = element
        .as_widget_mut()
        .overlay(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &viewport,
            Vector::ZERO,
        )
        .is_some();
    (messages, tip)
}

/// A finger that goes down at `from` and lifts at `to`.
fn finger(from: Point, to: Point) -> [(Point, Event); 3] {
    let id = touch::Finger(1);
    [
        (from, touch::Event::FingerPressed { id, position: from }),
        (to, touch::Event::FingerMoved { id, position: to }),
        (to, touch::Event::FingerLifted { id, position: to }),
    ]
    .map(|(at, event)| (at, Event::Touch(event)))
}

#[test]
fn a_tap_on_the_mark_opens_its_text_and_leaves_the_row_alone() {
    assert_eq!(after(&finger(MARK, MARK)), (vec![], true));
}

#[test]
fn a_tap_beside_the_mark_opens_no_text() {
    assert_eq!(after(&finger(NAME, NAME)), (vec!["select"], false));
    assert!(!after(&finger(TRAILING, TRAILING)).1);
}

#[test]
fn a_scroll_starting_on_the_mark_opens_no_text() {
    let below = Point::new(MARK.x, MARK.y + 40.0);
    assert_eq!(after(&finger(MARK, below)), (vec![], false));
}

#[test]
fn a_click_on_the_mark_selects_the_row() {
    let click = [
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ]
    .map(|event| (MARK, Event::Mouse(event)));
    assert_eq!(after(&click), (vec!["select"], false));
}
