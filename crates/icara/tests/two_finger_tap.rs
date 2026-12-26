//! When two fingers tap, and what the widgets under them see of it.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::Duration;
use iced::widget::button;
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size};

#[derive(Debug, Clone, PartialEq)]
enum Message {
    Pressed,
    Tapped,
}

const FIRST: touch::Finger = touch::Finger(1);
const SECOND: touch::Finger = touch::Finger(2);
/// On the button.
const ON: Point = Point::new(5.0, 5.0);
/// Beside the button.
const BESIDE: Point = Point::new(150.0, 80.0);

const fn down(id: touch::Finger, position: Point) -> touch::Event {
    touch::Event::FingerPressed { id, position }
}

const fn moved(id: touch::Finger, position: Point) -> touch::Event {
    touch::Event::FingerMoved { id, position }
}

const fn up(id: touch::Finger, position: Point) -> touch::Event {
    touch::Event::FingerLifted { id, position }
}

/// What a page holding a button sends for `events`, `taps` telling whether it takes the tap.
fn sent(taps: bool, events: &[touch::Event]) -> Vec<Message> {
    sent_after(taps, events, Duration::ZERO)
}

/// Like [`sent`], with each finger held for `held` before it lifts.
fn sent_after(taps: bool, events: &[touch::Event], held: Duration) -> Vec<Message> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element: Element<'_, Message> = icara::two_finger_tap(
        button("Line").on_press(Message::Pressed),
        taps.then_some(Message::Tapped),
    );
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
    );
    let mut messages = Vec::new();
    for event in events {
        let (touch::Event::FingerPressed { position, .. }
        | touch::Event::FingerMoved { position, .. }
        | touch::Event::FingerLifted { position, .. }
        | touch::Event::FingerLost { position, .. }) = *event;
        if matches!(event, touch::Event::FingerLifted { .. }) {
            std::thread::sleep(held);
        }
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            &Event::Touch(*event),
            Layout::new(&node),
            mouse::Cursor::Available(position),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(Size::new(200.0, 100.0)),
        );
    }
    messages
}

#[test]
fn two_fingers_tap_once_and_press_nothing_under_them() {
    let taps = [
        [
            down(FIRST, ON),
            down(SECOND, BESIDE),
            up(FIRST, ON),
            up(SECOND, BESIDE),
        ],
        [
            down(FIRST, BESIDE),
            down(SECOND, ON),
            up(FIRST, BESIDE),
            up(SECOND, ON),
        ],
    ];
    for tap in taps {
        assert_eq!(sent(true, &tap), [Message::Tapped]);
    }
}

#[test]
fn one_finger_still_presses_also_after_a_tap_of_two() {
    let events = [
        down(FIRST, ON),
        down(SECOND, BESIDE),
        up(SECOND, BESIDE),
        up(FIRST, ON),
        down(FIRST, ON),
        up(FIRST, ON),
    ];
    assert_eq!(sent(true, &events), [Message::Tapped, Message::Pressed]);
}

#[test]
fn fingers_that_travel_or_a_third_one_never_tap() {
    let far = Point::new(150.0, 40.0);
    let third = touch::Finger(3);
    let travelled = [
        down(FIRST, BESIDE),
        down(SECOND, BESIDE),
        moved(SECOND, far),
        up(FIRST, BESIDE),
        up(SECOND, far),
    ];
    let three = [
        down(FIRST, BESIDE),
        down(SECOND, BESIDE),
        down(third, BESIDE),
        up(third, BESIDE),
        up(SECOND, BESIDE),
        up(FIRST, BESIDE),
    ];
    assert_eq!(sent(true, &travelled), []);
    assert_eq!(sent(true, &three), []);
}

#[test]
fn fingers_down_for_too_long_never_tap() {
    let events = [
        down(FIRST, BESIDE),
        down(SECOND, BESIDE),
        up(FIRST, BESIDE),
        up(SECOND, BESIDE),
    ];
    let held = icara::pointer::TAP_TIME + Duration::from_millis(20);
    assert_eq!(sent_after(true, &events, held), []);
}

#[test]
fn a_page_that_takes_no_tap_leaves_both_fingers_to_its_widgets() {
    let events = [
        down(FIRST, BESIDE),
        down(SECOND, ON),
        up(SECOND, ON),
        up(FIRST, BESIDE),
    ];
    assert_eq!(sent(false, &events), [Message::Pressed]);
}
