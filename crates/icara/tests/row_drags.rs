//! What ends a drag of a timeline row before it is let go.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::keyboard::{key, Key};
use iced::touch::Finger;
use iced::widget::text;
use iced::{touch, window, Element, Event, Font, Pixels, Point, Rectangle, Size};
use std::time::Instant;

type Drop = (usize, usize);

/// A timeline of three rows that reports its drops, drawn anew for each event like the app does.
struct Rows {
    names: [u8; 3],
    tree: Tree,
    renderer: iced::Renderer,
}

fn rows(names: [u8; 3]) -> Element<'static, Drop> {
    let row = |name: u8| {
        let row = text(name.to_string()).width(200);
        (row.into(), icara::RailMark::Active)
    };
    icara::timeline(names.map(row).into())
        .on_reorder(
            |_, _| icara::DropLine {
                allowed: true,
                indent: 0.0,
            },
            |from, gap| (from, gap.rows_above),
        )
        .rows_named(&names)
        .into()
}

impl Rows {
    fn new() -> Self {
        let renderer = iced::Renderer::new(Font::DEFAULT, Pixels(16.0), Some("tiny-skia"));
        let names = [1, 2, 3];
        Self {
            names,
            tree: Tree::new(rows(names)),
            renderer: iced::futures::executor::block_on(renderer)
                .expect("tiny-skia renders headless"),
        }
    }

    fn send(&mut self, event: Event, at: Point) -> Vec<Drop> {
        let mut element = rows(self.names);
        self.tree.diff(&element);
        let room = layout::Limits::new(Size::ZERO, Size::new(200.0, 400.0));
        let widget = element.as_widget_mut();
        let node = widget.layout(&mut self.tree, &self.renderer, &room);
        let mut drops = Vec::new();
        widget.update(
            &mut self.tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut drops),
            &Rectangle::with_size(Size::new(200.0, 400.0)),
        );
        drops
    }

    fn mouse(&mut self, event: mouse::Event, at: Point) -> Vec<Drop> {
        self.send(Event::Mouse(event), at)
    }

    fn finger_to(&mut self, position: Point) -> Vec<Drop> {
        let id = Finger(1);
        self.send(
            Event::Touch(touch::Event::FingerMoved { id, position }),
            position,
        )
    }
}

const START: Point = Point::new(60.0, 20.0);
const LOW: Point = Point::new(60.0, 100.0);
const LEFT: mouse::Button = mouse::Button::Left;

#[test]
fn a_drag_ends_when_the_rows_change_places() {
    for swapped in [false, true] {
        let mut rows = Rows::new();
        rows.mouse(mouse::Event::ButtonPressed(LEFT), START);
        rows.mouse(mouse::Event::CursorMoved { position: LOW }, LOW);
        if swapped {
            rows.names = [2, 1, 3];
        }
        rows.mouse(mouse::Event::CursorMoved { position: LOW }, LOW);
        let drops = rows.mouse(mouse::Event::ButtonReleased(LEFT), LOW);
        let expected: &[Drop] = if swapped { &[] } else { &[(0, 3)] };
        assert_eq!(drops, expected);
    }
}

#[test]
fn a_finger_drops_nothing_after_esc() {
    for escaped in [false, true] {
        let mut rows = Rows::new();
        let id = Finger(1);
        let press = touch::Event::FingerPressed {
            id,
            position: START,
        };
        rows.send(Event::Touch(press), START);
        let held = Instant::now() + icara::pointer::LONG_PRESS;
        rows.send(Event::Window(window::Event::RedrawRequested(held)), START);
        rows.finger_to(LOW);
        if escaped {
            let key = Key::Named(key::Named::Escape);
            let pressed = iced::keyboard::Event::KeyPressed {
                modified_key: key.clone(),
                physical_key: key::Physical::Code(key::Code::Escape),
                location: iced::keyboard::Location::Standard,
                modifiers: iced::keyboard::Modifiers::empty(),
                text: None,
                repeat: false,
                key,
            };
            rows.send(Event::Keyboard(pressed), LOW);
        }
        rows.finger_to(Point::new(60.0, 50.0));
        rows.finger_to(LOW);
        let lift = touch::Event::FingerLifted { id, position: LOW };
        let drops = rows.send(Event::Touch(lift), LOW);
        let expected: &[Drop] = if escaped { &[] } else { &[(0, 3)] };
        assert_eq!(drops, expected);
    }
}
