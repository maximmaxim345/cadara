//! What counts as a tap outside a widget.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::touch::Event::{FingerLifted, FingerLost, FingerMoved, FingerPressed};
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size};

const INSIDE: Point = Point::new(5.0, 5.0);
const OUTSIDE: Point = Point::new(150.0, 80.0);
const FAR: Point = Point::new(150.0, 40.0);
const ONE: touch::Finger = touch::Finger(1);
const TWO: touch::Finger = touch::Finger(2);

/// How many taps a 20 px square reports for `events`, each with the pointer at its position.
fn taps(events: &[(Event, Point)]) -> usize {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let square = iced::widget::space().width(20).height(20);
    let mut element: Element<'_, ()> = icara::tap_outside(square, Some(()));
    let mut tree = Tree::new(&element);
    let room = Size::new(200.0, 100.0);
    let limits = layout::Limits::new(Size::ZERO, room);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    for (event, at) in events {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            mouse::Cursor::Available(*at),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(room),
        );
    }
    messages.len()
}

fn finger(event: impl Fn(touch::Finger, Point) -> touch::Event, at: Point) -> (Event, Point) {
    (Event::Touch(event(ONE, at)), at)
}

fn press(id: touch::Finger, position: Point) -> touch::Event {
    FingerPressed { id, position }
}

fn travel(id: touch::Finger, position: Point) -> touch::Event {
    FingerMoved { id, position }
}

fn lift(id: touch::Finger, position: Point) -> touch::Event {
    FingerLifted { id, position }
}

fn lose(id: touch::Finger, position: Point) -> touch::Event {
    FingerLost { id, position }
}

#[test]
fn a_tap_outside_counts_once_it_lifts() {
    assert_eq!(taps(&[finger(press, OUTSIDE)]), 0);
    assert_eq!(taps(&[finger(press, OUTSIDE), finger(lift, OUTSIDE)]), 1);
}

#[test]
fn a_tap_inside_does_not_count() {
    assert_eq!(taps(&[finger(press, INSIDE), finger(lift, INSIDE)]), 0);
}

#[test]
fn a_scroll_that_starts_outside_does_not_count() {
    assert_eq!(taps(&[finger(press, OUTSIDE), finger(lift, FAR)]), 0);
    let there_and_back = [
        finger(press, OUTSIDE),
        finger(travel, FAR),
        finger(travel, OUTSIDE),
        finger(lift, OUTSIDE),
    ];
    assert_eq!(taps(&there_and_back), 0);
}

#[test]
fn a_pinch_or_a_finger_the_platform_takes_does_not_count() {
    let second = |event: touch::Event| (Event::Touch(event), FAR);
    let pinch = [
        finger(press, OUTSIDE),
        second(press(TWO, FAR)),
        second(lift(TWO, FAR)),
        finger(lift, OUTSIDE),
    ];
    assert_eq!(taps(&pinch), 0);
    assert_eq!(
        taps(&[
            finger(press, OUTSIDE),
            finger(lose, OUTSIDE),
            finger(lift, OUTSIDE)
        ]),
        0
    );
}

#[test]
fn a_click_outside_counts_and_a_mouse_drag_does_not() {
    use iced::mouse::{Button::Left, Event as Mouse};
    let press = (Event::Mouse(Mouse::ButtonPressed(Left)), OUTSIDE);
    let release = Event::Mouse(Mouse::ButtonReleased(Left));
    assert_eq!(taps(&[press.clone(), (release.clone(), OUTSIDE)]), 1);
    let moved = Event::Mouse(Mouse::CursorMoved { position: FAR });
    assert_eq!(taps(&[press, (moved, FAR), (release, FAR)]), 0);
}

#[test]
fn a_second_finger_is_not_a_tap_even_if_the_first_is_inside_or_has_moved() {
    for start in [INSIDE, OUTSIDE] {
        let second = |event: touch::Event| (Event::Touch(event), OUTSIDE);
        let pinch = [
            finger(press, start),
            finger(travel, FAR),
            second(press(TWO, OUTSIDE)),
            finger(lift, FAR),
            second(lift(TWO, OUTSIDE)),
        ];
        assert_eq!(taps(&pinch), 0);
        let mut then_tap = pinch.to_vec();
        then_tap.extend([finger(press, OUTSIDE), finger(lift, OUTSIDE)]);
        assert_eq!(taps(&then_tap), 1);
    }
}
