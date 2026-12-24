use icara::color_picker::{color_picker, Hsv};
use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, Shell};
use iced::mouse::{self, Button};
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size};

const WINDOW: Size = Size::new(200.0, 200.0);

const BLUE: Hsv = Hsv {
    hue: 220.0,
    saturation: 0.5,
    value: 0.5,
};

/// The colors a picker showing `color` sends while the pointer is pressed at the first of
/// `points`, moves over the others and lets go.
fn dragged(color: Hsv, points: &[Point]) -> Vec<Hsv> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let moved = |position| Event::Mouse(mouse::Event::CursorMoved { position });
    let mut events: Vec<(Event, Point)> = Vec::new();
    for at in points {
        events.push((moved(*at), *at));
        if events.len() == 1 {
            let pressed = mouse::Event::ButtonPressed(Button::Left);
            events.push((Event::Mouse(pressed), *at));
        }
    }
    let last = *points.last().expect("a drag has points");
    let released = mouse::Event::ButtonReleased(Button::Left);
    events.push((Event::Mouse(released), last));
    events.push((moved(Point::ORIGIN), Point::ORIGIN));

    let mut sent = Vec::new();
    let mut tree = Tree::empty();
    for (event, at) in events {
        let shown = sent.last().copied().unwrap_or(color);
        let mut picker: Element<'_, Hsv> = color_picker(shown, |c| c);
        tree.diff(&picker);
        let limits = Limits::new(Size::ZERO, WINDOW);
        let node = picker.as_widget_mut().layout(&mut tree, &renderer, &limits);
        picker.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(at),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut sent),
            &Rectangle::with_size(WINDOW),
        );
    }
    sent
}

#[test]
fn every_code_survives_the_way_through_hue_saturation_and_value() {
    for r in (0..=255).step_by(15) {
        for g in (0..=255).step_by(15) {
            for b in (0..=255).step_by(15) {
                let codes = [r, g, b].map(|c| u8::try_from(c).expect("a byte"));
                assert_eq!(Hsv::from_rgb8(codes, Hsv::default()).rgb8(), codes);
            }
        }
    }
}

#[test]
fn a_gray_keeps_the_hue_picked_before_it() {
    let gray = Hsv::from_rgb8([128; 3], BLUE);
    assert!((gray.hue - BLUE.hue).abs() < f32::EPSILON);
    assert!(gray.saturation.abs() < f32::EPSILON);
}

#[test]
fn a_drag_in_the_field_follows_past_its_edge_and_ends_with_the_release() {
    let sent = dragged(BLUE, &[Point::new(100.0, 56.0), Point::new(400.0, -50.0)]);
    let at_the_corner = Hsv {
        saturation: 1.0,
        value: 1.0,
        ..BLUE
    };
    assert_eq!(sent, [BLUE, at_the_corner]);
}

#[test]
fn the_strip_changes_the_hue_alone() {
    let sent = dragged(BLUE, &[Point::new(100.0, 128.0), Point::new(200.0, 10.0)]);
    let hues: Vec<f32> = sent.iter().map(|c| c.hue).collect();
    assert_eq!(hues, [180.0, 359.9], "the drag stays with the strip");
    assert!(sent.iter().all(|c| Hsv {
        hue: BLUE.hue,
        ..*c
    } == BLUE));
}
