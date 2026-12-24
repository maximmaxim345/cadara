//! Dragging in a timeline near the edge of its visible part scrolls it.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::{Duration, Instant};
use iced::widget::{container, text};
use iced::{window, Element, Event, Font, Pixels, Point, Rectangle, Size};

const ROW: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    Drag(usize),
    Scroll(f32),
}

/// What a drag of the cursor row sends, which starts at the bottom of a timeline of `steps` steps
/// and holds `at` pixels under the top of its visible part, 100 pixels high. Each of `frames` has
/// its time and how far the timeline is scrolled.
fn held(steps: u8, at: f32, frames: &[(Instant, f32)]) -> Vec<Sent> {
    let row = |label: String, mark| (container(text(label)).width(150).height(ROW).into(), mark);
    let rows = (1..=steps)
        .map(|n| row(format!("Step {n}"), icara::RailMark::Active))
        .chain([row("End".to_owned(), icara::RailMark::Cursor)])
        .collect();
    let mut timeline: Element<'_, Sent> = icara::timeline(rows)
        .on_cursor_drag(Sent::Drag)
        .on_edge_scroll(Sent::Scroll)
        .into();
    let renderer: iced::Renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut tree = Tree::new(&timeline);
    let node = timeline.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, f32::INFINITY)),
    );
    let cursor_row = f32::from(steps).mul_add(ROW, ROW / 2.0);
    let whole = Rectangle::with_size(node.size());
    let mut messages = Vec::new();
    let mut send = |event: Event, y: f32, viewport: &Rectangle| {
        timeline.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(60.0, y)),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            viewport,
        );
    };
    let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    send(press, cursor_row, &whole);
    for (frame, scrolled) in frames {
        let frame = Event::Window(window::Event::RedrawRequested(*frame));
        let visible = Rectangle {
            y: *scrolled,
            ..Rectangle::with_size(Size::new(200.0, 100.0))
        };
        send(frame, scrolled + at, &visible);
    }
    messages
}

/// How a drag held 2 pixels inside the bottom of the visible part scrolls in `frames`.
fn held_at_the_bottom(steps: u8, frames: &[Instant]) -> Vec<Sent> {
    let frames: Vec<_> = frames.iter().map(|frame| (*frame, 0.0)).collect();
    let mut sent = held(steps, 98.0, &frames);
    sent.retain(|sent| matches!(sent, Sent::Scroll(_)));
    sent
}

#[test]
fn a_drag_held_at_the_edge_scrolls_once_a_frame() {
    let first = Instant::now();
    let second = first + Duration::from_millis(8);
    let once = held_at_the_bottom(20, &[first]);
    assert!(matches!(once[..], [Sent::Scroll(dy)] if dy > 0.0));
    assert_eq!(held_at_the_bottom(20, &[first; 3]), once);
    assert_eq!(
        held_at_the_bottom(20, &[first, first, second, second]),
        [once[0], once[0]]
    );
}

#[test]
fn a_drag_at_the_edge_of_a_list_that_shows_whole_scrolls_nothing() {
    assert_eq!(held_at_the_bottom(1, &[Instant::now()]), []);
}

#[test]
fn a_drag_goes_to_the_gap_at_the_pointer_once_the_list_reaches_its_end() {
    let frame = Instant::now();

    let sent = held(20, 20.0, &[(frame, 10.0), (frame, 0.0)]);

    assert!(
        matches!(sent[..], [Sent::Drag(1), Sent::Scroll(_), Sent::Drag(0)]),
        "{sent:?}"
    );
}
